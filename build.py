#!/usr/bin/env python3
"""LBO Rust 后端构建器（只负责编译，不启动游戏）。

它会辨认当前系统、CPU 架构、Linux 显示会话（Wayland/X11）和本机 Rust 工具链，
选出合适的 cargo 特性与构建方式，最终产出 `lbo`（Windows 为 `lbo.exe`）。

用法：
  python3 build.py                     # release 构建（Linux 默认同时含 Wayland + X11）
  python3 build.py --debug             # dev 构建（开发调试）
  python3 build.py --backend x11       # 不编译 Wayland 支持，只留 X11
  python3 build.py --backend both      # Linux 同时编译 Wayland + X11
  python3 build.py --out /path/lbo     # 构建后把二进制复制到指定路径
  python3 build.py --target aarch64-unknown-linux-gnu   # 交叉构建
  python3 build.py --json              # 最后一行输出机器可读结果
  python3 build.py --dry-run           # 只打印构建命令

编译产物默认在 `<本仓库>/target/<profile>/lbo`。发行时用 --out 把它放到
内容仓库根目录（例如 `--out ../spearhead-regiments/lbo`）；`lbo` 自己会定位内容。
"""
from __future__ import annotations

import argparse
import json
import os
import platform
import shutil
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent
BIN_NAME = "lbo.exe" if os.name == "nt" else "lbo"
PROFILE_DIR = {"release": "release", "debug": "debug"}


def log(msg: str = "") -> None:
    print(msg, file=sys.stderr)


def run_capture(cmd: list[str], cwd: Path | None = None) -> str | None:
    try:
        proc = subprocess.run(
            cmd, cwd=cwd or ROOT, capture_output=True, text=True, timeout=60
        )
    except (OSError, subprocess.SubprocessError):
        return None
    if proc.returncode != 0:
        return None
    return proc.stdout.strip()


def find_cargo() -> str | None:
    """PATH 里没有 cargo 时回退 ~/.cargo/bin（桌面会话的 PATH 常常不含它）。"""
    found = shutil.which("cargo")
    if found:
        return found
    home = Path(os.environ.get("CARGO_HOME") or (Path.home() / ".cargo"))
    fallback = home / "bin" / ("cargo.exe" if os.name == "nt" else "cargo")
    return str(fallback) if fallback.exists() else None


def find_rustc() -> str | None:
    found = shutil.which("rustc")
    if found:
        return found
    home = Path(os.environ.get("CARGO_HOME") or (Path.home() / ".cargo"))
    fallback = home / "bin" / ("rustc.exe" if os.name == "nt" else "rustc")
    return str(fallback) if fallback.exists() else None


def rust_host_triple(rustc: str | None) -> str | None:
    if not rustc:
        return None
    out = run_capture([rustc, "-vV"])
    if not out:
        return None
    for line in out.splitlines():
        if line.startswith("host: "):
            return line[6:].strip()
    return None


def cargo_version(cargo: str) -> str | None:
    out = run_capture([cargo, "--version"])
    return out or None


def detect_system() -> tuple[str, str]:
    system = platform.system()
    machine = platform.machine() or "unknown"
    return system, machine


def detect_session(system: str) -> tuple[str, str]:
    """返回 (会话类型, 诊断说明)。

    会话类型：wayland / x11 / headless / aqua / windows / unknown。
    编译主要用它决定是否加入 winit 的 Wayland 后端。
    """
    if system == "Windows":
        return "windows", "Windows 桌面"
    if system == "Darwin":
        return "aqua", "macOS Aqua"
    if system == "Linux":
        session_type = os.environ.get("XDG_SESSION_TYPE", "").strip().lower()
        wayland = os.environ.get("WAYLAND_DISPLAY", "").strip()
        display = os.environ.get("DISPLAY", "").strip()
        ssh = os.environ.get("SSH_CONNECTION", "").strip()
        bits = [
            f"XDG_SESSION_TYPE={session_type or '-'}",
            f"WAYLAND_DISPLAY={wayland or '-'}",
            f"DISPLAY={display or '-'}",
        ]
        if ssh:
            bits.append("SSH")
        if session_type == "wayland" or wayland:
            return "wayland", " ".join(bits)
        if session_type == "x11" or display:
            return "x11", " ".join(bits)
        return "headless", " ".join(bits)
    return "unknown", f"{system or '?'} {platform.release()}"


def target_os_from_triple(triple: str | None, host_system: str) -> str:
    if not triple:
        return host_system
    lowered = triple.lower()
    if "linux" in lowered:
        return "Linux"
    if "windows" in lowered:
        return "Windows"
    if "darwin" in lowered or "apple" in lowered:
        return "Darwin"
    if "android" in lowered:
        return "Android"
    if "ios" in lowered:
        return "iOS"
    return triple


def choose_backend(requested: str, target_os: str, session: str) -> str:
    """返回实际采用的图形后端：wayland / x11 / native。

    Linux 上 X11 支持始终随 bevy 的 x11 特性编译；wayland 是可选特性。
    因此 backend=both 与 backend=wayland 在 Linux 上构建结果相同（都含两者）。
    默认 auto 也编译两者，保证同一个二进制可复制到 X11/Wayland 机器上运行；
    --backend x11 可构建更小的纯 X11 版本（不推荐跨机分发）。
    """
    if target_os == "Linux":
        if requested == "auto":
            return "wayland"
        if requested in ("wayland", "both"):
            return "wayland"
        if requested == "x11":
            return "x11"
        return "x11"
    # Windows / macOS：使用系统原生窗口后端，没有 x11/wayland 特性。
    if requested not in ("auto", "native"):
        log(f"提示：{target_os} 使用原生窗口后端，忽略 --backend {requested}。")
    return "native"


def check_toolchain(system: str, rustc: str | None, host_triple: str | None) -> list[str]:
    warnings: list[str] = []
    if system == "Linux":
        if not any(shutil.which(x) for x in ("cc", "gcc", "clang")):
            warnings.append("未找到 C 编译器（cc/gcc/clang）；Rust 链接可能失败。")
    elif system == "Darwin":
        if shutil.which("xcrun"):
            if not run_capture(["xcrun", "--find", "clang"]):
                warnings.append("xcrun 找不到 clang；请安装 Xcode Command Line Tools。")
        elif not any(shutil.which(x) for x in ("cc", "clang")):
            warnings.append("未找到 clang/cc；请先运行 xcode-select --install。")
    elif system == "Windows":
        if host_triple and "msvc" in host_triple:
            if not shutil.which("cl"):
                warnings.append(
                    "当前 Rust 工具链是 MSVC，但 PATH 中没有 cl.exe；"
                    "若链接失败，请从 Visual Studio Developer Command Prompt 运行。"
                )
        elif host_triple and "gnu" in host_triple:
            if not any(shutil.which(x) for x in ("gcc", "cc")):
                warnings.append("当前 Rust 工具链是 GNU，但 PATH 中没有 gcc/cc。")
    return warnings


def cargo_target_dir(cargo: str) -> Path:
    out = run_capture([cargo, "metadata", "--format-version=1", "--no-deps"], cwd=ROOT)
    if out:
        try:
            return Path(json.loads(out)["target_directory"])
        except (ValueError, KeyError):
            pass
    return Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target"))


def build_command(
    cargo: str, profile: str, features: list[str], target: str | None, jobs: int | None
) -> list[str]:
    cmd = [
        cargo,
        "build",
        "-p",
        "lbo-host",
        "--no-default-features",
        "--features",
        ",".join(features),
    ]
    if profile == "release":
        cmd.append("--release")
    if target:
        cmd += ["--target", target]
    if jobs:
        cmd += ["--jobs", str(jobs)]
    return cmd


def copy_out(src: Path, out: str) -> Path:
    dest = Path(out).expanduser()
    if dest.is_dir() or str(out).endswith((os.sep, "/", "\\")):
        dest = dest / BIN_NAME
    elif os.name == "nt" and dest.suffix == "" and not dest.exists():
        # Windows 上 --out .../lbo 也产出可双击的 lbo.exe。
        dest = dest.with_suffix(".exe")
    dest = dest.resolve()
    dest.parent.mkdir(parents=True, exist_ok=True)
    shutil.copy2(src, dest)
    try:
        dest.chmod(dest.stat().st_mode | 0o755)
    except OSError:
        pass
    return dest


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description="构建 LBO 的 lbo 可执行文件（不启动游戏）。",
        formatter_class=argparse.RawDescriptionHelpFormatter,
    )
    parser.add_argument("--debug", action="store_true", help="构建 dev profile（默认 release）")
    parser.add_argument("--target", help="cargo 目标三元组；缺省为本机")
    parser.add_argument("--jobs", type=int, help="并行编译任务数")
    parser.add_argument(
        "--backend",
        choices=("auto", "x11", "wayland", "both", "native"),
        default="auto",
        help="Linux 窗口后端特性选择（默认同时编译 Wayland + X11）",
    )
    parser.add_argument("--out", help="构建成功后把 lbo 复制到该路径（文件或目录）")
    parser.add_argument("--json", action="store_true", help="stdout 输出 JSON 构建结果")
    parser.add_argument("--dry-run", action="store_true", help="只打印命令，不编译")
    parser.add_argument("--print-config", action="store_true", help="只打印探测结果，不编译")
    parser.add_argument("--quiet", action="store_true", help="减少诊断输出")
    args = parser.parse_args(argv)

    def info(msg: str) -> None:
        if not args.quiet:
            log(msg)

    system, machine = detect_system()
    session, session_detail = detect_session(system)
    # --target 优先；也尊重 cargo 自己的 CARGO_BUILD_TARGET。
    build_target = args.target or os.environ.get("CARGO_BUILD_TARGET") or None
    target_os = target_os_from_triple(build_target, system)
    if build_target and target_os != system:
        # 交叉编译时不要用当前桌面会话决定目标平台的特性。
        effective_session = "headless"
    else:
        effective_session = session
    backend = choose_backend(args.backend, target_os, effective_session)
    profile = "debug" if args.debug else "release"

    features = ["military-models"]
    if target_os == "Linux" and backend == "wayland":
        features.append("wayland")

    cargo = find_cargo()
    rustc = find_rustc()
    host_triple = rust_host_triple(rustc)
    warnings = check_toolchain(system, rustc, host_triple)

    if not cargo:
        log("错误：未找到 cargo。请安装 Rust 工具链（https://rustup.rs），")
        log("      或把 ~/.cargo/bin 加入 PATH。")
        return 2

    command = build_command(cargo, profile, features, args.target, args.jobs)
    target_dir = cargo_target_dir(cargo)
    out_dir = target_dir
    if build_target:
        out_dir = out_dir / build_target
    binary = out_dir / PROFILE_DIR[profile] / BIN_NAME

    summary = {
        "system": system,
        "machine": machine,
        "session": session,
        "session_detail": session_detail,
        "target_os": target_os,
        "target": build_target,
        "backend": backend,
        "profile": profile,
        "features": features,
        "cargo": cargo,
        "rustc_host": host_triple,
        "command": command,
        "binary": str(binary),
        "warnings": warnings,
    }

    info("LBO 构建器")
    info(f"  系统/架构: {system} / {machine}")
    info(f"  会话: {session}（{session_detail}）")
    info(f"  目标: {target_os}" + (f" / {build_target}" if build_target else ""))
    info(f"  配置: {profile}，backend={backend}，features={','.join(features)}")
    info(f"  工具链: {cargo}" + (f"；host={host_triple}" if host_triple else ""))
    if cargo_version(cargo):
        info(f"  cargo: {cargo_version(cargo)}")
    for warning in warnings:
        log(f"  警告: {warning}")
    info(f"  命令: {' '.join(command)}")
    info(f"  产物: {binary}")

    if args.print_config or args.dry_run:
        if args.json:
            print(json.dumps(summary, ensure_ascii=False, indent=2))
        return 0

    started = time.time()
    try:
        subprocess.run(command, cwd=ROOT, check=True)
    except subprocess.CalledProcessError as exc:
        log(f"错误：cargo 构建失败（退出码 {exc.returncode}）。")
        return exc.returncode or 1
    except OSError as exc:
        log(f"错误：无法执行 cargo：{exc}")
        return 2

    if not binary.exists():
        log(f"错误：构建结束后没有找到产物 {binary}。")
        return 1

    copied: Path | None = None
    if args.out:
        try:
            copied = copy_out(binary, args.out)
            info(f"  已复制: {copied}")
        except OSError as exc:
            log(f"错误：复制产物失败：{exc}")
            return 1

    elapsed = time.time() - started
    summary.update(
        {
            "ok": True,
            "binary": str(copied or binary),
            "built_binary": str(binary),
            "seconds": round(elapsed, 2),
        }
    )
    # 记录这次构建针对的系统与会话；不影响运行。
    try:
        meta = target_dir / "lbo-build.json"
        meta.parent.mkdir(parents=True, exist_ok=True)
        meta.write_text(
            json.dumps(
                {**summary, "built_at": time.strftime("%Y-%m-%dT%H:%M:%S%z")},
                ensure_ascii=False,
                indent=2,
            ),
            encoding="utf-8",
        )
    except OSError:
        pass

    if args.json:
        print(json.dumps(summary, ensure_ascii=False, indent=2))
    else:
        info(f"构建完成（{elapsed:.1f}s）：{summary['binary']}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
