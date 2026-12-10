//! lbo-host：Luau 游戏宿主。
//!
//! 模式：
//! - `lbo headless [--game DIR]`：stdin/stdout JSON 行协议，驱动游戏命令与快照
//!   （差分测试与无头模拟用）。
//! - `lbo run [--game DIR]`：窗口模式（Bevy 引擎 + Luau 帧桥接）。

mod bind;
mod lua;
mod window;

use std::io::{BufRead, Write};
use std::path::PathBuf;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mode = args.first().map(|s| s.as_str()).unwrap_or("run");

    // 数据根：--data > 环境变量 > 可执行文件所在仓库根（target/<profile>/lbo 上溯 3 层）
    let root = arg_value(&args, "--data")
        .map(PathBuf::from)
        .or_else(|| std::env::var("LBO_DATA_ROOT").ok().map(PathBuf::from))
        .unwrap_or_else(executable_root);
    std::env::set_var("LBO_DATA_ROOT", &root);

    // 默认从数据根下取 game/ 与 assets/，桌面快捷方式从任意工作目录启动也能找到。
    let game_dir = arg_value(&args, "--game")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("game"));
    let assets = arg_value(&args, "--assets")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("assets"));
    init_logging(mode == "run");
    match mode {
        "headless" => headless(&game_dir),
        "shot" => shot(&game_dir, &args),
        "run" => window::run(&game_dir, &assets),
        other => {
            eprintln!("未知模式 {other}；用法: lbo headless|run [--game DIR] [--data ROOT]");
            std::process::exit(2);
        }
    }
}

/// 可执行文件位于 `<repo>/target/<profile>/lbo` 时返回仓库根；否则返回当前目录。
fn executable_root() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(root) = exe.parent().and_then(|p| p.parent()).and_then(|p| p.parent()) {
            if root.join("game").is_dir() || root.join("assets").is_dir() {
                return root.to_path_buf();
            }
        }
    }
    PathBuf::from(".")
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
fn shot(game_dir: &PathBuf, args: &[String]) {
    let vm = lua::GameVm::new(game_dir).unwrap_or_else(|e| {
        eprintln!("加载游戏失败: {e}");
        std::process::exit(1);
    });
    let op = arg_value(args, "--op").unwrap_or_else(|| "new_seeded".into());
    let seed: u64 = arg_value(args, "--seed").and_then(|s| s.parse().ok()).unwrap_or(42);
    let viewer = arg_value(args, "--viewer").unwrap_or_else(|| "Player".into());
    let out = arg_value(args, "--out").unwrap_or_else(|| "/tmp/lbo_shot.png".into());
    let assets = arg_value(args, "--assets").unwrap_or_else(|| "assets".into());
    let req = serde_json::json!({"module": "shot_view", "op": op, "seed": seed, "viewer": viewer});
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
    let cfg = hexfield_render::config::EngineConfig { width: 1600, height: 900, ..Default::default() };
    let (app, tick) = hexfield_render::headless::scene(
        view, cfg, PathBuf::from(&out), Some(PathBuf::from(&assets)));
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
fn headless(game_dir: &PathBuf) {
    let vm = match lua::GameVm::new(game_dir) {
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