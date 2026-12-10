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

/// 预缓存常用脚本函数句柄，避免每帧 60 次 Lua 表字符串哈希查找与 serde 封包。
pub struct CachedBridge {
    pub vm: crate::lua::GameVm,
    fn_on_input: Option<mlua::Function>,
    fn_tick: Option<mlua::Function>,
    fn_revision: Option<mlua::Function>,
    fn_ui_revision: Option<mlua::Function>,
    fn_get_view: Option<mlua::Function>,
    fn_get_ui: Option<mlua::Function>,
}

impl CachedBridge {
    fn new(vm: crate::lua::GameVm) -> Self {
        let fn_on_input = vm.game.get("on_input").ok();
        let fn_tick = vm.game.get("tick").ok();
        let fn_revision = vm.game.get("revision").ok();
        let fn_ui_revision = vm.game.get("ui_revision").ok();
        let fn_get_view = vm.game.get("get_view").ok();
        let fn_get_ui = vm.game.get("get_ui").ok();
        Self {
            vm,
            fn_on_input,
            fn_tick,
            fn_revision,
            fn_ui_revision,
            fn_get_view,
            fn_get_ui,
        }
    }
}

#[derive(Resource)]
pub struct LuaBridge(pub Mutex<CachedBridge>);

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

fn call_cached_u64(f: Option<&mlua::Function>, name: &str) -> Option<u64> {
    let f = f?;
    match f.call::<Value>(()) {
        Ok(Value::Integer(i)) => Some(i.max(0) as u64),
        Ok(Value::Number(n)) => Some(n.max(0.0) as u64),
        Ok(_) => None,
        Err(e) => {
            eprintln!("[game.{name}] {e}");
            None
        }
    }
}

fn fetch_frames(
    cb: &CachedBridge,
    view: &mut ViewFrame,
    ui: &mut UiFrame,
    applied: &mut AppliedRevision,
) {
    let view_rev = call_cached_u64(cb.fn_revision.as_ref(), "revision").unwrap_or(0);
    let ui_rev = call_cached_u64(cb.fn_ui_revision.as_ref(), "ui_revision").unwrap_or(view_rev);
    if view_rev != applied.view {
        applied.view = view_rev;
        let cached_scene = if applied.scene > 0 && view.view.map.cols > 0 {
            Value::Integer(applied.scene as i64)
        } else {
            Value::Nil
        };
        if let Some(f) = cb.fn_get_view.as_ref() {
            match f.call::<Value>(cached_scene) {
                Ok(v) => match cb.vm.lua.from_value::<WorldView>(v) {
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
                },
                Err(e) => eprintln!("[game.get_view] {e}"),
            }
        }
    }
    if ui_rev != applied.ui {
        applied.ui = ui_rev;
        if let Some(f) = cb.fn_get_ui.as_ref() {
            match f.call::<Value>(()) {
                Ok(v) => match cb.vm.lua.from_value::<UiTree>(v) {
                    Ok(tree) => {
                        ui.tree = Some(tree);
                        ui.revision += 1;
                    }
                    Err(e) => eprintln!("[UI 转换] {e}"),
                },
                Err(e) => eprintln!("[game.get_ui] {e}"),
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
        .insert_resource(LuaBridge(Mutex::new(CachedBridge::new(vm))))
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
    let cb = bridge.0.lock().unwrap();
    // 先创建对局（game.init），再按 revision 取首帧视图/HUD。
    if let Some(resp) = call_opt(&cb.vm, "init", &[]) {
        apply_response(&cb.vm, resp, &mut view, &mut ui, &mut screen, &mut exit);
    }
    *applied = AppliedRevision::default();
    fetch_frames(&cb, &mut view, &mut ui, &mut applied);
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
    let has_events = !inputs.is_empty() || !actions.is_empty();
    let mut events: Vec<serde_json::Value> = Vec::new();
    if has_events {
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
    }
    let dt_val = Value::Number(time.delta_secs() as f64);
    let cb = bridge.0.lock().unwrap();
    if !events.is_empty() {
        if let Some(f) = cb.fn_on_input.as_ref() {
            let ev = cb.vm.lua.to_value(&events).unwrap_or(Value::Nil);
            match f.call::<Value>((ev, dt_val.clone())) {
                Ok(resp) => apply_response(&cb.vm, resp, &mut view, &mut ui, &mut screen, &mut exit),
                Err(e) => eprintln!("[game.on_input] {e}"),
            }
        }
    }
    // 播放/定时器推进（使用预缓存函数句柄与直接 f64 传参，零表查找/serde 开销）
    if let Some(f) = cb.fn_tick.as_ref() {
        match f.call::<Value>(dt_val) {
            Ok(resp) => apply_response(&cb.vm, resp, &mut view, &mut ui, &mut screen, &mut exit),
            Err(e) => eprintln!("[game.tick] {e}"),
        }
    }
    // 交互/AI 播放都会 bump 脚本 revision；变化时才重建视图与 UI。
    fetch_frames(&cb, &mut view, &mut ui, &mut applied);
}