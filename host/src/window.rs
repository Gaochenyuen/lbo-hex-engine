//! 窗口模式：Bevy 引擎 ↔ Luau 游戏帧桥接。
//!
//! 每帧：drain 引擎输入/UI 动作 → game.on_input(events, dt) + game.tick(dt)
//! → 脚本返回 {view?, ui?, screen?, exit?} → 更新 ViewFrame/UiFrame/状态。
//! 空闲帧（无输入、无 tick 产出）不产生视图更新，引擎按 revision 缓存。

use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use hexfield_render::{
    app,
    config::{AppState, EngineConfig},
    input::EngineInput,
    ui::{UiAction, UiFrame, UiTree},
    view::WorldView,
    ViewFrame,
};
use mlua::{LuaSerdeExt, Value};
use crate::game::{ContentRoot, GameManifest};
use std::path::Path;
use std::sync::Mutex;

#[derive(Resource)]
pub struct LuaBridge(pub Mutex<crate::lua::GameVm>);

/// 清单中的窗口标题，避免把游戏名称写死在窗口系统里。
#[derive(Resource)]
struct WindowTitle(String);

/// 已应用的脚本帧版本：世界视图与 UI 独立按需拉取；同 scene_revision 复用静态 MapView。
#[derive(Resource, Default)]
struct AppliedRevision {
    view: u64,
    ui: u64,
    scene: u64,
}

fn script_u64(vm: &crate::lua::GameVm, name: &str) -> Option<u64> {
    let v = call_opt(vm, name, &[])?;
    match v {
        Value::Integer(i) => Some(i.max(0) as u64),
        Value::Number(n) => Some(n.max(0.0) as u64),
        _ => None,
    }
}

fn fetch_frames(
    vm: &crate::lua::GameVm,
    view: &mut ViewFrame,
    ui: &mut UiFrame,
    applied: &mut AppliedRevision,
) {
    let view_rev = script_u64(vm, "revision").unwrap_or(0);
    let ui_rev = script_u64(vm, "ui_revision").unwrap_or(view_rev);
    if view_rev != applied.view {
        applied.view = view_rev;
        let cached_scene = if applied.scene > 0 && view.view.map.cols > 0 {
            Value::Integer(applied.scene as i64)
        } else {
            Value::Nil
        };
        if let Some(v) = call_opt(vm, "get_view", &[cached_scene]) {
            match vm.lua.from_value::<WorldView>(v) {
                Ok(mut w) => {
                    if applied.scene > 0
                        && w.scene_revision == applied.scene
                        && w.map.cols == view.view.map.cols
                        && w.map.rows == view.view.map.rows
                        && w.map.obstacles.is_empty()
                        && w.map.forests.is_empty()
                        && w.map.buildings.is_empty()
                        && w.map.water.is_empty()
                        && w.map.roads.is_empty()
                        && w.map.elevations.is_empty()
                    {
                        let night = w.map.night;
                        std::mem::swap(&mut w.map, &mut view.view.map);
                        w.map.night = night;
                    }
                    applied.scene = w.scene_revision;
                    view.view = w;
                }
                Err(e) => eprintln!("[视图转换] {e}"),
            }
        }
    }
    if ui_rev != applied.ui {
        applied.ui = ui_rev;
        if let Some(v) = call_opt(vm, "get_ui", &[]) {
            match vm.lua.from_value::<UiTree>(v) {
                Ok(tree) => {
                    ui.tree = Some(tree);
                    ui.revision += 1;
                }
                Err(e) => eprintln!("[UI 转换] {e}"),
            }
        }
    }
}

pub fn run(entry: &Path, assets: &Path, root: &Path, manifest: &GameManifest) {
    let vm = match crate::lua::GameVm::new(entry, root, manifest) {
        Ok(vm) => vm,
        Err(e) => {
            eprintln!("加载游戏失败: {e}");
            std::process::exit(1);
        }
    };
    // 字母键交给游戏快捷键（S 补给 / D 招募 / F 聚焦等），镜头用方向键/拖动。
    let cfg = EngineConfig {
        width: manifest.window_width.unwrap_or(1600),
        height: manifest.window_height.unwrap_or(900),
        camera_wasd: false,
        ..default()
    };
    let mut app = app::window(cfg, Some(assets.to_path_buf()), default());
    let empty: WorldView = serde_json::from_value(serde_json::json!({
        "revision": 0, "scene_revision": 0,
        "map": {"cols": 0, "rows": 0}, "sides": [], "units": {}
    })).expect("空 WorldView");
    app.insert_resource(ViewFrame::new(empty))
        .init_resource::<AppliedRevision>()
        .insert_resource(LuaBridge(Mutex::new(vm)))
        .insert_resource(WindowTitle(manifest.title().to_string()))
        .insert_resource(manifest.clone())
        .insert_resource(ContentRoot(root.to_path_buf()))
        .add_plugins(crate::model_pack::RuntimeModelsPlugin)
        .add_systems(Startup, (initial_frames, set_window_title))
        .add_systems(Update, bridge);
    app.run();
}

/// 启动时按游戏清单设置窗口标题（引擎默认标题是通用名 Hexfield）。
fn set_window_title(title: Res<WindowTitle>, mut windows: Query<&mut Window, With<PrimaryWindow>>) {
    if let Ok(mut window) = windows.single_mut() {
        window.title = title.0.clone();
    }
}

/// 调用脚本可选函数；不存在返回 None。
fn call_opt(vm: &crate::lua::GameVm, name: &str, args: &[Value]) -> Option<Value> {
    let f: mlua::Function = vm.game.get(name).ok()?;
    match f.call::<Value>(mlua::MultiValue::from_vec(args.to_vec())) {
        Ok(v) => Some(v),
        Err(e) => {
            eprintln!("[game.{name}] {e}");
            None
        }
    }
}

fn apply_response(vm: &crate::lua::GameVm, resp: Value, view: &mut ViewFrame, ui: &mut UiFrame, screen: &mut NextState<AppState>, exit: &mut EventWriter<AppExit>) {
    let Value::Table(t) = resp else { return };
    if let Ok(Some(v)) = t.get::<Option<Value>>("view") {
        match vm.lua.from_value::<WorldView>(v) {
            Ok(w) => view.view = w,
            Err(e) => eprintln!("[view 转换] {e}"),
        }
    }
    if let Ok(Some(v)) = t.get::<Option<Value>>("ui") {
        match vm.lua.from_value::<UiTree>(v) {
            Ok(tree) => {
                ui.tree = Some(tree);
                ui.revision += 1;
            }
            Err(e) => eprintln!("[ui 转换] {e}"),
        }
    }
    if let Ok(Some(s)) = t.get::<Option<String>>("screen") {
        match s.as_str() {
            "battle" => screen.set(AppState::InGame),
            "menu" => screen.set(AppState::MainMenu),
            _ => {}
        }
    }
    if t.get::<Option<bool>>("exit").ok().flatten().unwrap_or(false) {
        exit.write(AppExit::Success);
    }
}

fn initial_frames(
    bridge: Res<LuaBridge>,
    mut view: ResMut<ViewFrame>,
    mut ui: ResMut<UiFrame>,
    mut applied: ResMut<AppliedRevision>,
    mut screen: ResMut<NextState<AppState>>,
    mut exit: EventWriter<AppExit>,
) {
    let vm = bridge.0.lock().unwrap();
    // 先创建对局（game.init），再按 revision 取首帧视图/HUD。
    if let Some(resp) = call_opt(&vm, "init", &[]) {
        apply_response(&vm, resp, &mut view, &mut ui, &mut screen, &mut exit);
    }
    *applied = AppliedRevision::default();
    fetch_frames(&vm, &mut view, &mut ui, &mut applied);
}

fn bridge(
    bridge: Res<LuaBridge>,
    mut inputs: EventReader<EngineInput>,
    mut actions: EventReader<UiAction>,
    time: Res<Time>,
    mut view: ResMut<ViewFrame>,
    mut ui: ResMut<UiFrame>,
    mut applied: ResMut<AppliedRevision>,
    mut screen: ResMut<NextState<AppState>>,
    mut exit: EventWriter<AppExit>,
) {
    let mut events: Vec<serde_json::Value> = Vec::new();
    for ev in inputs.read() {
        let j = match ev {
            EngineInput::Hover { hex } => serde_json::json!({"type":"hover","hex":hex}),
            EngineInput::Click { hex } => serde_json::json!({"type":"click","hex":hex}),
            EngineInput::Key { code } => serde_json::json!({"type":"key","code":format!("{code:?}")}),
            EngineInput::Wheel { x, y } => serde_json::json!({"type":"wheel","x":x,"y":y}),
            EngineInput::MarkerClick { side, label } => serde_json::json!({"type":"marker_click","side":side,"label":label}),
            EngineInput::SupportImpact { side, label, hex } => serde_json::json!({"type":"support_impact","side":side,"label":label,"hex":hex}),
            EngineInput::CameraGesture { kind, delta } => {
                let k = match kind {
                    hexfield_render::input::CameraGestureKind::Pan => "pan",
                    hexfield_render::input::CameraGestureKind::Rotate => "rotate",
                    hexfield_render::input::CameraGestureKind::Zoom => "zoom",
                };
                serde_json::json!({"type":"camera_gesture","kind":k,"delta":delta})
            }
        };
        events.push(j);
    }
    for a in actions.read() {
        events.push(serde_json::json!({"type":"ui_action","id":a.id,"kind":a.kind,"payload":a.payload}));
    }
    let dt = time.delta_secs();
    let vm = bridge.0.lock().unwrap();
    if !events.is_empty() {
        let ev = vm.lua.to_value(&events).unwrap_or(Value::Nil);
        if let Some(resp) = call_opt(&vm, "on_input", &[ev, vm.lua.to_value(&dt).unwrap_or(Value::Nil)]) {
            apply_response(&vm, resp, &mut view, &mut ui, &mut screen, &mut exit);
        }
    }
    // 播放/定时器推进（脚本无 tick 时零开销）
    if let Some(resp) = call_opt(&vm, "tick", &[vm.lua.to_value(&dt).unwrap_or(Value::Nil)]) {
        apply_response(&vm, resp, &mut view, &mut ui, &mut screen, &mut exit);
    }
    // 交互/AI 播放都会 bump 脚本 revision；变化时才重建视图与 UI。
    fetch_frames(&vm, &mut view, &mut ui, &mut applied);
}