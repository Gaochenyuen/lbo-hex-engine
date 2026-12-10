//! HUD 叠加截图（阶段 2c 视觉验证）：读 --view JSON（WorldView）+ --ui JSON
//! （UiTree），把声明式 HUD 叠在 3D 战场上离屏渲染 PNG，对照旧版截图。
//!
//! JSON 由 `lbo headless` eval `ui.test_hud`（dump=true）导出。
//!
//! 用法：
//! ```text
//! cargo run -p hexfield-render --example hud_shot -- \
//!   --view /tmp/hud_view.json --ui /tmp/hud_ui.json --out /tmp/hud_shot.png
//! ```

use hexfield_render::config::EngineConfig;
use hexfield_render::ui::{UiFrame, UiTree};
use hexfield_render::view::WorldView;
use std::path::PathBuf;

fn arg_value(args: &[String], key: &str) -> Option<String> {
    args.iter().position(|a| a == key).and_then(|i| args.get(i + 1)).cloned()
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let view_path = arg_value(&args, "--view").expect("--view 需要 WorldView JSON 路径");
    let ui_path = arg_value(&args, "--ui").expect("--ui 需要 UiTree JSON 路径");
    let out = PathBuf::from(arg_value(&args, "--out").unwrap_or_else(|| "/tmp/hud_shot.png".into()));
    let width: u32 = arg_value(&args, "--width").and_then(|s| s.parse().ok()).unwrap_or(1600);
    let height: u32 = arg_value(&args, "--height").and_then(|s| s.parse().ok()).unwrap_or(900);
    let assets = arg_value(&args, "--assets").map(PathBuf::from);

    let view: WorldView = serde_json::from_str(
        &std::fs::read_to_string(&view_path).expect("读取 view JSON"),
    )
    .expect("WorldView 解析");
    let tree: UiTree = serde_json::from_str(
        &std::fs::read_to_string(&ui_path).expect("读取 ui JSON"),
    )
    .expect("UiTree 解析");

    if let Some(parent) = out.parent() {
        std::fs::create_dir_all(parent).expect("创建输出目录");
    }
    let cfg = EngineConfig { width, height, ..Default::default() };
    let (mut app, tick) = hexfield_render::headless::scene(view, cfg, out.clone(), assets);
    app.insert_resource(UiFrame { tree: Some(tree), revision: 1 });
    hexfield_render::headless::run(app, tick);
    println!("HUD 截图: {}", out.display());
}