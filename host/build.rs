//! 编译极小的原生 starter 模板，供 lbo 嵌入并在运行时复制。
//!
//! 模板只使用 std，不依赖 Bevy/Luau；Windows 下是 GUI 子系统，不会弹控制台。

use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let target = env::var("TARGET").expect("TARGET");
    let host = env::var("HOST").expect("HOST");
    let rustc = env::var("RUSTC").unwrap_or_else(|_| "rustc".into());
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let source = manifest.join("src/starter_stub.rs");
    let name = if target.contains("windows") {
        "starter-template.exe"
    } else {
        "starter-template"
    };
    let output = out_dir.join(name);

    let mut command = Command::new(&rustc);
    command
        .arg("--edition=2021")
        .arg("-C")
        .arg("opt-level=z")
        .arg("-C")
        .arg("panic=abort")
        .arg("-C")
        .arg("strip=symbols")
        .arg("-C")
        .arg("codegen-units=1")
        .arg(&source)
        .arg("-o")
        .arg(&output);
    if target != host {
        command.arg("--target").arg(&target);
    }
    let status = command.status().expect("运行 rustc 编译 starter 模板失败");
    if !status.success() {
        panic!("starter 模板编译失败：{status}");
    }
    println!("cargo:rerun-if-changed=src/starter_stub.rs");
}
