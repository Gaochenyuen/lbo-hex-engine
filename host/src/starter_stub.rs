//! 原生 starter 模板（由 build.rs 编译后嵌入 lbo）。
//!
//! starter 运行时：
//! 1. 找到所在游戏目录（macOS .app 内向上找到 .app 的父目录）；
//! 2. 读取 game.json；
//! 3. 读取 lbo 路径（macOS 为 .app/Contents/Resources/lbo.path，其他平台为
//!    二进制内嵌槽），执行 lbo 并传 --data <游戏目录>。
//!
//! Windows 使用 windows 子系统，避免启动时出现控制台窗口。
#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

use std::path::{Path, PathBuf};
use std::process::Command;

const MAGIC: &[u8] = b"LBO-STARTER-PATH-V1";
const SLOT_LEN: usize = 4096;

/// lbo 生成 starter 时会把 MAGIC 后面的 4096 字节区域改写成绝对路径。
static SLOT: [u8; SLOT_LEN] = {
    let mut bytes = [0u8; SLOT_LEN];
    let mut i = 0;
    while i < MAGIC.len() {
        bytes[i] = MAGIC[i];
        i += 1;
    }
    bytes
};

fn embedded_lbo_path() -> Option<&'static str> {
    // 防止编译器把 SLOT 当成全零/常量内联：lbo 会在生成 starter 时改写文件里的
    // 这段数据，必须从实际静态内存读取。
    let slot = std::hint::black_box(&SLOT);
    let start = MAGIC.len();
    let rest = &slot[start..];
    let end = rest.iter().position(|b| *b == 0)?;
    std::str::from_utf8(&rest[..end]).ok()
}

#[cfg(target_os = "macos")]
fn sidecar_lbo_path() -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    let contents = exe.parent()?.parent()?;
    let text = std::fs::read_to_string(contents.join("Resources/lbo.path")).ok()?;
    // 只去掉写文件时可能附带的换行，路径本身的空格必须保留。
    let path = text.trim_end_matches(['\r', '\n']);
    (!path.is_empty()).then(|| path.to_string())
}

fn lbo_path() -> Option<String> {
    #[cfg(target_os = "macos")]
    if let Some(path) = sidecar_lbo_path() {
        return Some(path);
    }
    embedded_lbo_path().map(str::to_string)
}

fn game_dir(exe: &Path) -> PathBuf {
    let Some(parent) = exe.parent() else {
        return PathBuf::from(".");
    };
    // macOS: starter.app/Contents/MacOS/starter → game 目录是 .app 的父目录。
    if parent.file_name().is_some_and(|n| n == "MacOS") {
        if let Some(contents) = parent.parent() {
            if contents.file_name().is_some_and(|n| n == "Contents") {
                if let Some(app) = contents.parent() {
                    if let Some(game) = app.parent() {
                        return game.to_path_buf();
                    }
                }
            }
        }
    }
    parent.to_path_buf()
}

fn fail(message: &str) -> ! {
    eprintln!("starter: {message}");
    std::process::exit(2);
}

fn main() {
    let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("."));
    let dir = game_dir(&exe);
    let manifest = dir.join("game.json");
    let bytes = std::fs::read(&manifest)
        .unwrap_or_else(|e| fail(&format!("无法读取 {}：{e}", manifest.display())));
    if bytes.is_empty() {
        fail(&format!("{} 为空", manifest.display()));
    }
    let lbo = lbo_path().unwrap_or_else(|| fail("starter 内没有 lbo 路径（缺少 lbo.path 或内嵌槽）"));

    let mut command = Command::new(&lbo);
    command.args(std::env::args().skip(1));
    command.arg("--data").arg(&dir);

    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        let error = command.exec();
        fail(&format!("启动 {lbo} 失败：{error}"));
    }
    #[cfg(windows)]
    {
        match command.status() {
            Ok(status) => std::process::exit(status.code().unwrap_or(1)),
            Err(error) => fail(&format!("启动 {lbo} 失败：{error}")),
        }
    }
}
