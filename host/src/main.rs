//! lbo-host：Luau 游戏宿主，同时是玩家侧的原生启动器。
//!
//! 模式：
//! - `lbo` / `lbo run`：窗口模式（Bevy 引擎 + Luau 帧桥接）。默认模式。
//! - `lbo headless`：stdin/stdout JSON 行协议（差分测试与无头模拟）。
//! - `lbo shot`：离屏截图。
//! - `lbo shortcut`：生成指向本二进制的系统原生快捷方式（Linux/Windows/macOS）。
//!
//! 启动器不依赖 Python/cargo：自动在可执行文件附近、当前目录和祖先目录中
//! 寻找含 `game/` + `assets/` 的内容根；Linux 下按会话设置 Wayland/X11，
//! Wayland 启动失败时自动用 X11 重试。
#![cfg_attr(all(target_os = "windows", not(debug_assertions)), windows_subsystem = "windows")]

mod bind;
mod game;
mod lua;
mod model_pack;
mod starter;
mod window;

use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
#[cfg(any(target_os = "linux", target_os = "windows"))]
use std::process::Command;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--help" || a == "-h") {
        print_help();
        return;
    }
    if args.iter().any(|a| a == "--version") {
        println!("lbo {}", env!("CARGO_PKG_VERSION"));
        return;
    }

    let mode = detect_mode(&args);
    if mode == "starter" {
        generate_starter(&args);
        return;
    }
    let root = match resolve_data_root(&args) {
        Some(root) => root,
        None => {
            eprintln!(
                "lbo 不再自动查找 game.json。\n\
                 请用 starter 启动游戏，或显式指定 --data DIR：\n\
                   ./starter\n\
                   ./lbo --data /path/to/game\n\
                   生成 starter：./lbo"
            );
            std::process::exit(2);
        }
    };
    std::env::set_var("LBO_DATA_ROOT", &root);
    let manifest = match game::GameManifest::load(&root) {
        Ok(manifest) => manifest,
        Err(err) => {
            eprintln!("加载 game.json 失败：{err}");
            std::process::exit(2);
        }
    };

    if mode == "shortcut" {
        shortcut(&root, &manifest, &args);
        return;
    }

    // 清单给出相对内容根的入口/资源；命令行仍可覆盖，便于测试和工具。
    let entry = if let Some(p) = arg_value(&args, "--entry") {
        absolutize(PathBuf::from(p))
    } else if let Some(dir) = arg_value(&args, "--game") {
        let path = absolutize(PathBuf::from(dir));
        if path.is_dir() {
            path.join("main.luau")
        } else {
            path
        }
    } else {
        manifest.entry_path(&root)
    };
    let assets = arg_value(&args, "--assets")
        .map(|p| absolutize(PathBuf::from(p)))
        .unwrap_or_else(|| manifest.assets_path(&root));
    ensure_content(&root, &entry, &assets);

    if std::env::var_os("LBO_RELAUNCHED").is_none() {
        apply_backend_arg(&args);
    }
    apply_game_args(&args);
    maybe_relaunch_for_backend(mode, &args);
    init_logging(mode == "run");
    match mode {
        "headless" => headless(&entry, &root, &manifest),
        "shot" => shot(&entry, &assets, &root, &manifest, &args),
        "run" => window::run(&entry, &assets, &root, &manifest),
        other => {
            eprintln!("未知模式 {other}；用 --help 查看用法。");
            std::process::exit(2);
        }
    }
}

/// 无参数时生成 starter；显式模式仍可运行/测试。
fn detect_mode(args: &[String]) -> &str {
    if args.is_empty() {
        return "starter";
    }
    match args.first().map(String::as_str) {
        Some("starter") => "starter",
        Some("run") => "run",
        Some("headless") => "headless",
        Some("shot") => "shot",
        Some("shortcut") => "shortcut",
        Some(other) if other.starts_with('-') => "run",
        Some(other) => {
            eprintln!("未知模式 {other}；用 --help 查看用法。");
            std::process::exit(2);
        }
        None => "starter",
    }
}

/// 数据根只接受显式指定；不再从 lbo 所在目录或当前目录自动查找。
fn resolve_data_root(args: &[String]) -> Option<PathBuf> {
    if let Some(p) = arg_value(args, "--data") {
        return Some(absolutize(PathBuf::from(p)));
    }
    if let Ok(p) = std::env::var("LBO_DATA_ROOT") {
        if !p.is_empty() {
            return Some(absolutize(PathBuf::from(p)));
        }
    }
    for key in ["--game", "--assets"] {
        if let Some(p) = arg_value(args, key) {
            let path = absolutize(PathBuf::from(p));
            if let Some(parent) = path.parent() {
                if is_content_root(parent) {
                    return Some(parent.to_path_buf());
                }
            }
        }
    }
    if let Some(p) = arg_value(args, "--entry") {
        let path = absolutize(PathBuf::from(p));
        for dir in path.ancestors().skip(1).take(4) {
            if is_content_root(dir) {
                return Some(dir.to_path_buf());
            }
        }
    }
    None
}

fn is_content_root(path: &Path) -> bool {
    path.join("game.json").is_file()
        || (path.join("game").is_dir() && path.join("assets").is_dir())
}

fn absolutize(path: PathBuf) -> PathBuf {
    if path.is_absolute() {
        path
    } else {
        std::env::current_dir()
            .map(|cwd| cwd.join(&path))
            .unwrap_or(path)
    }
}

fn ensure_content(root: &Path, entry: &Path, assets: &Path) {
    if !entry.is_file() {
        eprintln!(
            "找不到游戏入口脚本：{}\n\
             数据根：{}\n\
             用法：./starter 或 lbo run --data DIR [--entry FILE] [--assets DIR]",
            entry.display(),
            root.display()
        );
        std::process::exit(2);
    }
    if !assets.is_dir() {
        eprintln!(
            "找不到美术资源目录：{}\n\
             数据根：{}\n\
             用法：lbo [run] [--data DIR] [--assets DIR]",
            assets.display(),
            root.display()
        );
        std::process::exit(2);
    }
}

/// 命令行 --backend 覆盖；未指定时交给 maybe_relaunch_for_backend 按会话自动选择。
fn apply_backend_arg(args: &[String]) {
    let Some(value) = arg_value(args, "--backend") else {
        return;
    };
    match value.as_str() {
        "x11" | "wayland" => {
            std::env::remove_var("LBO_BACKEND_NATIVE");
            std::env::set_var("WINIT_UNIX_BACKEND", value);
        }
        "auto" => {
            std::env::remove_var("LBO_BACKEND_NATIVE");
            std::env::remove_var("WINIT_UNIX_BACKEND");
        }
        "native" => {
            std::env::remove_var("WINIT_UNIX_BACKEND");
            std::env::set_var("LBO_BACKEND_NATIVE", "1");
        }
        other => {
            eprintln!("无效的 --backend {other}（可选 auto/x11/wayland/native）");
            std::process::exit(2);
        }
    }
}

/// 把常用启动参数转成 Luau 宿主读取的环境变量。
fn apply_game_args(args: &[String]) {
    if let Some(value) = arg_value(args, "--start") {
        std::env::set_var("LBO_START_OP", value);
    }
    if let Some(value) = arg_value(args, "--seed") {
        std::env::set_var("LBO_START_SEED", value);
    }
    if let Some(value) = arg_value(args, "--ai") {
        std::env::set_var("LBO_AI", value);
    }
}

/// Linux 下按当前会话选择窗口后端；Wayland 失败时用子进程回退 X11。
///
/// 用子进程而不是在当前进程里切换，是因为 winit/Bevy 的后端选择发生在进程
/// 初始化阶段，失败后无法在同一进程重新初始化。
#[cfg(target_os = "linux")]
fn maybe_relaunch_for_backend(mode: &str, args: &[String]) {
    if mode != "run" || std::env::var_os("LBO_RELAUNCHED").is_some() {
        return;
    }
    if std::env::var_os("WINIT_UNIX_BACKEND").is_some()
        || std::env::var_os("LBO_BACKEND_NATIVE").is_some()
    {
        return;
    }

    let session_type = std::env::var("XDG_SESSION_TYPE")
        .unwrap_or_default()
        .to_ascii_lowercase();
    let wayland = std::env::var("WAYLAND_DISPLAY")
        .map(|v| !v.is_empty())
        .unwrap_or(false);
    let x11 = std::env::var("DISPLAY").map(|v| !v.is_empty()).unwrap_or(false);

    if session_type == "x11" || (!wayland && x11) {
        std::env::set_var("WINIT_UNIX_BACKEND", "x11");
        return;
    }
    if session_type != "wayland" && !wayland {
        return;
    }

    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    std::env::set_var("WINIT_UNIX_BACKEND", "wayland");
    std::env::set_var("LBO_RELAUNCHED", "1");
    eprintln!("尝试 Wayland 后端…");
    match Command::new(&exe).args(args).status() {
        Ok(status) if status.success() => std::process::exit(0),
        _ => {
            eprintln!("Wayland 启动失败，回退 X11 重试（详见 logs/lbo.log）");
            std::env::set_var("WINIT_UNIX_BACKEND", "x11");
            let code = Command::new(&exe)
                .args(args)
                .status()
                .ok()
                .and_then(|status| status.code())
                .unwrap_or(1);
            std::process::exit(code);
        }
    }
}

#[cfg(not(target_os = "linux"))]
fn maybe_relaunch_for_backend(_mode: &str, _args: &[String]) {}

/// 无参数运行 lbo 时生成 starter；不读取 game.json。
fn generate_starter(args: &[String]) {
    let out = arg_value(args, "--out")
        .map(|p| absolutize(PathBuf::from(p)))
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
    match starter::generate(&out) {
        Ok(path) => {
            println!("{}", path.display());
            eprintln!(
                "starter 已生成：把它复制到游戏目录，运行它即可启动游戏。\n\
                 硬编码的 lbo：{}",
                std::env::current_exe()
                    .map(|p| p.display().to_string())
                    .unwrap_or_else(|_| "<unknown>".into())
            );
        }
        Err(err) => {
            eprintln!("生成 starter 失败：{err}");
            std::process::exit(1);
        }
    }
}

fn print_help() {
    println!(
        "lbo {version} — LBO 原生启动器\n\
         \n\
         用法：\n\
           lbo                         生成 starter（当前目录）\n\
           lbo starter [--out DIR]     生成 starter 到指定目录\n\
           lbo run --data DIR          显式启动游戏（不自动查找 game.json）\n\
           lbo headless --data DIR     无头 JSON 行协议（测试）\n\
           lbo shot --data DIR         离屏截图\n\
           lbo shortcut --data DIR     生成指向本程序的系统快捷方式\n\
         \n\
         游戏启动：把 starter 复制到含 game.json 的目录后运行。\n\
         数据根：默认不查找，必须 --data DIR 或 LBO_DATA_ROOT。\n\
         入口：game.json 的 entry；可用 --entry FILE 覆盖\n\
         窗口后端：--backend auto|x11|wayland|native（也可设 WINIT_UNIX_BACKEND）\n\
         开局参数：--start OP --seed N --ai v2|legacy\n\
         例如：\n\
           ./lbo\n\
           ./starter --start new_deploy --seed 7\n\
           ./lbo run --data /games/spearhead-regiments\n",
        version = env!("CARGO_PKG_VERSION")
    );
}

/// 生成系统原生快捷方式，内部保存 lbo 的绝对路径，可移动到任意目录。
fn shortcut(root: &Path, manifest: &game::GameManifest, args: &[String]) {
    let raw_name = arg_value(args, "--name")
        .unwrap_or_else(|| manifest.shortcut_display_name().to_string());
    let name = sanitize_name(&raw_name);
    let out = arg_value(args, "--out");
    let Ok(exe) = std::env::current_exe() else {
        eprintln!("无法定位 lbo 可执行文件");
        std::process::exit(1);
    };
    let exe = absolutize(exe);
    if !is_content_root(root) {
        eprintln!(
            "提示：{} 不是完整内容根；快捷方式仍会生成，工作目录设为该路径。",
            root.display()
        );
    }
    match create_shortcut(root, &exe, &name, out.as_deref()) {
        Ok(path) => {
            println!("{}", path.display());
            eprintln!("快捷方式已生成，可移动到任意目录；它指向 {}", exe.display());
        }
        Err(err) => {
            eprintln!("生成快捷方式失败：{err}");
            std::process::exit(1);
        }
    }
}

fn create_shortcut(
    root: &Path,
    exe: &Path,
    name: &str,
    out: Option<&str>,
) -> Result<PathBuf, String> {
    #[cfg(target_os = "linux")]
    {
        return linux_shortcut(root, exe, name, out);
    }
    #[cfg(target_os = "windows")]
    {
        return windows_shortcut(root, exe, name, out);
    }
    #[cfg(target_os = "macos")]
    {
        return macos_shortcut(root, exe, name, out);
    }
    #[allow(unreachable_code)]
    Err(format!("当前平台不支持快捷方式：{}", std::env::consts::OS))
}

fn sanitize_name(name: &str) -> String {
    let mut out: String = name
        .chars()
        .map(|c| match c {
            '/' | '\\' | '\n' | '\r' | '\t' => ' ',
            _ => c,
        })
        .collect();
    if cfg!(target_os = "windows") {
        out = out
            .chars()
            .map(|c| match c {
                '<' | '>' | ':' | '"' | '|' | '?' | '*' => '_',
                _ => c,
            })
            .collect();
        out = out.trim_end_matches(&[' ', '.'][..]).to_string();
    }
    let trimmed = out.trim();
    if trimmed.is_empty() {
        "Game".into()
    } else {
        trimmed.to_string()
    }
}

fn shortcut_dir(root: &Path) -> PathBuf {
    if let Ok(dir) = std::env::var("XDG_DESKTOP_DIR") {
        if !dir.is_empty() {
            return absolutize(PathBuf::from(dir));
        }
    }
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    let desktop = home.join("Desktop");
    if desktop.is_dir() {
        desktop
    } else {
        root.to_path_buf()
    }
}

fn shortcut_path(root: &Path, name: &str, suffix: &str, out: Option<&str>) -> PathBuf {
    if let Some(out) = out {
        let path = absolutize(PathBuf::from(out));
        if path.is_dir() || path.extension().is_none() {
            return path.join(format!("{name}{suffix}"));
        }
        return path;
    }
    shortcut_dir(root).join(format!("{name}{suffix}"))
}

#[cfg(target_os = "linux")]
fn linux_shortcut(root: &Path, exe: &Path, name: &str, out: Option<&str>) -> Result<PathBuf, String> {
    use std::os::unix::fs::PermissionsExt;

    let path = shortcut_path(root, name, ".desktop", out);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("创建目录失败：{e}"))?;
    }
    let content = format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Version=1.0\n\
         Name={name}\n\
         Name[zh_CN]={name}\n\
         Comment=LBO game: {name}\n\
         Exec={exe}\n\
         Path={root}\n\
         Icon=applications-games\n\
         Terminal=false\n\
         StartupNotify=true\n\
         StartupWMClass=lbo\n\
         Categories=Game;StrategyGame;\n",
        exe = desktop_quote(&exe.display().to_string()),
        root = root.display()
    );
    std::fs::write(&path, content).map_err(|e| format!("写入失败：{e}"))?;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))
        .map_err(|e| format!("设置权限失败：{e}"))?;
    Ok(path)
}

#[cfg(target_os = "linux")]
fn desktop_quote(value: &str) -> String {
    format!(
        "\"{}\"",
        value
            .replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('`', "\\`")
            .replace('$', "\\$")
    )
}

#[cfg(target_os = "windows")]
fn ps_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

#[cfg(target_os = "windows")]
fn windows_shortcut(
    root: &Path,
    exe: &Path,
    name: &str,
    out: Option<&str>,
) -> Result<PathBuf, String> {
    let path = shortcut_path(root, name, ".lnk", out);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("创建目录失败：{e}"))?;
    }
    let script = format!(
        "$ErrorActionPreference = 'Stop'\n\
         $ws = New-Object -ComObject WScript.Shell\n\
         $s = $ws.CreateShortcut({path})\n\
         $s.TargetPath = {exe}\n\
         $s.WorkingDirectory = {root}\n\
         $s.Description = {description}\n\
         $s.Save()\n",
        path = ps_quote(&path.display().to_string()),
        exe = ps_quote(&exe.display().to_string()),
        root = ps_quote(&root.display().to_string()),
        description = ps_quote(&format!("LBO: {name}"))
    );
    let tmp = std::env::temp_dir().join(format!("lbo-shortcut-{}.ps1", std::process::id()));
    // Windows PowerShell 5 对无 BOM 的 UTF-8 非 ASCII 路径可能按 ANSI 读取。
    let _ = std::fs::write(&tmp, format!("\u{feff}{script}"));
    let made = ["powershell", "pwsh"].iter().any(|ps| {
        Command::new(ps)
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-ExecutionPolicy",
                "Bypass",
                "-File",
            ])
            .arg(&tmp)
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    });
    let _ = std::fs::remove_file(&tmp);
    if made && path.is_file() {
        return Ok(path);
    }

    // 没有可用的 PowerShell 时退化为原生 .cmd 启动器（仍然不依赖 Python）。
    let fallback = path.with_extension("cmd");
    let content = format!(
        "@echo off\r\ncd /d \"{}\"\r\nstart \"\" \"{}\"\r\n",
        root.display(),
        exe.display()
    );
    std::fs::write(&fallback, content).map_err(|e| format!("写入失败：{e}"))?;
    Ok(fallback)
}

#[cfg(target_os = "macos")]
fn shell_quote(value: &str) -> String {
    if value
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || "-_./".contains(c))
    {
        value.to_string()
    } else {
        format!("'{}'", value.replace('\'', "'\\''"))
    }
}

#[cfg(target_os = "macos")]
fn xml_escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

#[cfg(target_os = "macos")]
fn macos_shortcut(
    root: &Path,
    exe: &Path,
    name: &str,
    out: Option<&str>,
) -> Result<PathBuf, String> {
    use std::os::unix::fs::PermissionsExt;

    let path = shortcut_path(root, name, ".app", out);
    if path.exists() {
        return Err(format!("{} 已存在；请换 --name 或先移除旧应用包", path.display()));
    }
    let macos = path.join("Contents/MacOS");
    std::fs::create_dir_all(&macos).map_err(|e| format!("创建应用包失败：{e}"))?;
    let launcher = macos.join("launch");
    let script = format!(
        "#!/bin/sh\nLBO_DATA_ROOT={root}\nexport LBO_DATA_ROOT\nexec {exe}\n",
        root = shell_quote(&root.display().to_string()),
        exe = shell_quote(&exe.display().to_string())
    );
    std::fs::write(&launcher, script).map_err(|e| format!("写入启动脚本失败：{e}"))?;
    std::fs::set_permissions(&launcher, std::fs::Permissions::from_mode(0o755))
        .map_err(|e| format!("设置权限失败：{e}"))?;
    let plist = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \
         \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
         <plist version=\"1.0\">\n\
         <dict>\n\
           <key>CFBundleName</key><string>{name}</string>\n\
           <key>CFBundleDisplayName</key><string>{name}</string>\n\
           <key>CFBundleIdentifier</key><string>org.hexfield.lbo</string>\n\
           <key>CFBundleVersion</key><string>1</string>\n\
           <key>CFBundleShortVersionString</key><string>1.0</string>\n\
           <key>CFBundlePackageType</key><string>APPL</string>\n\
           <key>CFBundleExecutable</key><string>launch</string>\n\
           <key>LSMinimumSystemVersion</key><string>10.13</string>\n\
           <key>NSHighResolutionCapable</key><true/>\n\
         </dict>\n\
         </plist>\n",
        name = xml_escape(name)
    );
    std::fs::write(path.join("Contents/Info.plist"), plist)
        .map_err(|e| format!("写入 Info.plist 失败：{e}"))?;
    Ok(path)
}

/// 窗口模式日志：桌面快捷方式/启动器下 stderr 通常丢失，统一落盘到 logs/lbo.log，
/// 并记录会话环境，便于诊断“无窗口”这类静默失败。
fn init_logging(redirect_stderr: bool) {
    use std::io::Write;
    let root = std::env::var("LBO_DATA_ROOT").unwrap_or_else(|_| ".".into());
    let dir = std::path::Path::new(&root).join("logs");
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("lbo.log");
    let mut file = std::fs::OpenOptions::new().create(true).append(true).open(&path).ok();
    if let Some(f) = file.as_mut() {
        let _ = writeln!(
            f,
            "\n=== lbo 启动 === session={:?} DISPLAY={:?} WAYLAND_DISPLAY={:?} WINIT_UNIX_BACKEND={:?}",
            std::env::var("XDG_SESSION_TYPE").ok(),
            std::env::var("DISPLAY").ok(),
            std::env::var("WAYLAND_DISPLAY").ok(),
            std::env::var("WINIT_UNIX_BACKEND").ok(),
        );
        let _ = f.flush();
    }
    if redirect_stderr && !std::io::IsTerminal::is_terminal(&std::io::stderr()) {
        #[cfg(unix)]
        if let Some(f) = file.as_ref() {
            use std::os::unix::io::AsRawFd;
            // SAFETY: dup2 只复制已打开文件的 fd 到 stderr，进程生命周期内有效。
            unsafe { libc::dup2(f.as_raw_fd(), libc::STDERR_FILENO) };
        }
    }
    let log_path = path.clone();
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let msg = format!("PANIC: {info}");
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&log_path) {
            let _ = writeln!(f, "{msg}");
        }
        eprintln!("{msg}");
        prev(info);
    }));
}

/// 离屏截图：构造局面 → WorldView → 引擎无头渲染 PNG。
fn shot(entry: &Path, assets: &Path, root: &Path, manifest: &game::GameManifest, args: &[String]) {
    let vm = lua::GameVm::new(entry, root, manifest).unwrap_or_else(|e| {
        eprintln!("加载游戏失败: {e}");
        std::process::exit(1);
    });
    let shot_cfg = manifest.screenshot.clone().unwrap_or_default();
    let module = match arg_value(args, "--module").or(shot_cfg.module) {
        Some(module) => module,
        None => {
            eprintln!("game.json 未配置 screenshot.module；请加 --module 或在清单中配置");
            std::process::exit(2);
        }
    };
    let op = arg_value(args, "--op")
        .or(shot_cfg.op)
        .unwrap_or_else(|| "menu".into());
    let seed: u64 = arg_value(args, "--seed")
        .and_then(|s| s.parse().ok())
        .or(shot_cfg.seed)
        .unwrap_or(42);
    let viewer = arg_value(args, "--viewer")
        .or(shot_cfg.viewer)
        .unwrap_or_else(|| "Player".into());
    let out = arg_value(args, "--out").unwrap_or_else(|| "/tmp/lbo_shot.png".into());
    let req = serde_json::json!({"module": module, "op": op, "seed": seed, "viewer": viewer});
    let v = vm.command("eval", &req);
    if let Some(err) = v.get("err") {
        eprintln!("视图生成失败: {err}");
        std::process::exit(1);
    }
    let view: hexfield_render::view::WorldView =
        serde_json::from_value(v).unwrap_or_else(|e| {
            eprintln!("WorldView 转换失败: {e}");
            std::process::exit(1);
        });
    let cfg = hexfield_render::config::EngineConfig {
        width: shot_cfg.width.unwrap_or(1600),
        height: shot_cfg.height.unwrap_or(900),
        ..Default::default()
    };
    let (mut app, tick) = hexfield_render::headless::scene(
        view, cfg, PathBuf::from(&out), Some(assets.to_path_buf()));
    // 无头截图也使用清单中的运行时模型包。
    app.insert_resource(manifest.clone())
        .insert_resource(game::ContentRoot(root.to_path_buf()))
        .add_plugins(model_pack::RuntimeModelsPlugin);
    hexfield_render::headless::run(app, tick);
    println!("截图: {out}");
}

fn arg_value(args: &[String], key: &str) -> Option<String> {
    args.iter().position(|a| a == key).and_then(|i| args.get(i + 1)).cloned()
}

/// JSON 行协议：
/// 请求  {"id":1,"op":"command","name":"deploy_unit","args":{...}}
///       {"id":2,"op":"snapshot"}
/// 响应  {"id":1,"ok":true,"result":...} / {"id":1,"ok":false,"err":"..."}
fn headless(entry: &Path, root: &Path, manifest: &game::GameManifest) {
    let vm = match lua::GameVm::new(entry, root, manifest) {
        Ok(vm) => vm,
        Err(e) => {
            eprintln!("加载游戏失败: {e}");
            std::process::exit(1);
        }
    };
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    for line in stdin.lock().lines() {
        let line = match line {
            Ok(l) => l,
            Err(_) => break,
        };
        if line.trim().is_empty() {
            continue;
        }
        let req: serde_json::Value = match serde_json::from_str(&line) {
            Ok(v) => v,
            Err(e) => {
                let _ = writeln!(out, "{{\"ok\":false,\"err\":\"JSON 解析: {e}\"}}");
                continue;
            }
        };
        let id = req.get("id").cloned().unwrap_or(serde_json::Value::Null);
        let op = req.get("op").and_then(|v| v.as_str()).unwrap_or("");
        let reply = match op {
            "command" => {
                let name = req.get("name").and_then(|v| v.as_str()).unwrap_or("");
                let args = req.get("args").cloned().unwrap_or(serde_json::json!({}));
                let result = vm.command(name, &args);
                if let Some(err) = result.get("err").and_then(|v| v.as_str()) {
                    serde_json::json!({"id": id, "ok": false, "err": err})
                } else {
                    serde_json::json!({"id": id, "ok": true, "result": result})
                }
            }
            "snapshot" => {
                let snap = vm.snapshot();
                serde_json::json!({"id": id, "ok": true, "result": snap})
            }
            "ui_check" => match vm.ui_validate() {
                Ok(tree) => serde_json::json!({
                    "id": id, "ok": true,
                    "result": {"root": tree.root.id, "children": tree.root.children.len()},
                }),
                Err(e) => serde_json::json!({"id": id, "ok": false, "err": e}),
            },
            "ping" => serde_json::json!({"id": id, "ok": true, "result": "pong"}),
            other => serde_json::json!({"id": id, "ok": false, "err": format!("未知 op {other}")}),
        };
        let _ = writeln!(out, "{reply}");
        let _ = out.flush();
    }
}
