#!/usr/bin/env python3
"""运行 Rust 测试，并把内容仓库的 assets 指给渲染/模型测试。

引擎仓库本身不含美术资产；渲染器的模型/地形/UI 单元测试需要读取内容仓库的
`assets/`。本脚本自动定位内容仓库并设置 `HEXFIELD_ASSETS`，因此不需要在
仓库里复制资产，也不依赖测试进程的当前目录。

用法：
  python3 test.py                          # cargo test（全部 workspace 测试）
  python3 test.py -p hexfield-ops          # 透传 cargo 参数
  python3 test.py -p hexfield-render --lib -- --nocapture
  LBO_CONTENT_ROOT=/path/to/content python3 test.py

内容仓库定位顺序：`--content` > `LBO_CONTENT_ROOT` > 当前目录 >
engine 的并列目录（第一个含 assets/style.json + game/ 的目录）。
"""
from __future__ import annotations

import argparse
import os
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent


def find_cargo() -> str | None:
    found = shutil.which("cargo")
    if found:
        return found
    home = Path(os.environ.get("CARGO_HOME") or (Path.home() / ".cargo"))
    fallback = home / "bin" / ("cargo.exe" if os.name == "nt" else "cargo")
    return str(fallback) if fallback.exists() else None


def looks_like_content(path: Path) -> bool:
    return (path / "assets" / "style.json").is_file() and (path / "game").is_dir()


def find_content(explicit: str | None) -> Path | None:
    candidates: list[Path] = []
    if explicit:
        candidates.append(Path(explicit).expanduser())
    env = os.environ.get("LBO_CONTENT_ROOT", "").strip()
    if env:
        candidates.append(Path(env).expanduser())
    candidates.append(Path.cwd())
    for candidate in candidates:
        resolved = candidate.resolve()
        if looks_like_content(resolved):
            return resolved
    # 不绑定具体游戏仓库名：扫描 engine 的并列目录，找第一个内容仓库。
    try:
        entries = ROOT.parent.iterdir()
    except OSError:
        return None
    for entry in entries:
        if entry.is_dir() and looks_like_content(entry):
            return entry.resolve()
    return None


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description="运行引擎 Rust 测试（自动指向内容仓库 assets）。",
        add_help=True,
    )
    parser.add_argument("--content", help="内容仓库路径（含 assets/ 与 game/）")
    parser.add_argument("--no-quiet", action="store_true", help="不传 cargo -q")
    args, cargo_args = parser.parse_known_args(argv)

    content = find_content(args.content)
    if content is None:
        print(
            "错误：找不到内容仓库（需要含 assets/style.json 与 game/）。\n"
            "请用 --content / LBO_CONTENT_ROOT 指定，或把内容仓库放在 engine "
            f"的并列目录（例如 {ROOT.parent / 'my-game'}）。",
            file=sys.stderr,
        )
        return 2
    cargo = find_cargo()
    if not cargo:
        print("错误：未找到 cargo。", file=sys.stderr)
        return 2

    env = dict(os.environ)
    env["HEXFIELD_ASSETS"] = str(content / "assets")
    cmd = [cargo, "test"]
    if not args.no_quiet:
        cmd.append("-q")
    # 默认跑引擎库测试；host 没有单元测试，不把它拖进 debug 编译。
    if not cargo_args:
        cmd += ["-p", "hexfield-ops", "-p", "hexfield-render"]
    cmd += cargo_args
    print(f"内容仓库: {content}", file=sys.stderr)
    print(f"HEXFIELD_ASSETS={env['HEXFIELD_ASSETS']}", file=sys.stderr)
    print(f"命令: {' '.join(cmd)}", file=sys.stderr)
    try:
        return subprocess.run(cmd, cwd=ROOT, env=env).returncode
    except OSError as exc:
        print(f"错误：无法执行 cargo：{exc}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.exit(main())
