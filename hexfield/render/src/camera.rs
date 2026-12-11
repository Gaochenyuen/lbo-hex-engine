//! 轨道镜头：WASD 平移、Q/E 旋转、左键拖动平移、中键拖动旋转、右键拖动平移、滚轮缩放。
//!
//! 镜头与游戏逻辑完全解耦，只消费 [`CameraFocus`] 事件；新增镜头模式
//! （例如电影镜头/战术俯视）可以另加系统并复用 [`CameraRig`]。

use crate::config::{AppState, EngineConfig, ModalState, PointerState};
use crate::ViewFrame;
use bevy::input::mouse::{MouseMotion, MouseWheel};
use bevy::prelude::*;

/// 请求镜头聚焦到某个世界坐标（XZ）。
#[derive(Event, Clone, Debug)]
pub struct CameraFocus {
    pub target: Vec2,
    pub zoom: Option<f32>,
}

/// 屏幕震动请求（爆炸/炮击）。
#[derive(Event, Clone, Debug)]
pub struct CameraShake {
    pub strength: f32,
}

#[derive(Resource)]
pub struct CameraRig {
    pub focus: Vec2,
    pub yaw: f32,
    pub pitch: f32,
    pub distance: f32,
    /// 全图视野距离（Home 键）。
    pub home_distance: f32,
    pub target_focus: Vec2,
    pub target_yaw: f32,
    pub target_pitch: f32,
    pub target_distance: f32,
    pub bounds_min: Vec2,
    pub bounds_max: Vec2,
    /// 镜头震动强度。
    pub shake: f32,
    pub time: f32,
}

impl Default for CameraRig {
    fn default() -> Self {
        Self {
            focus: Vec2::ZERO,
            yaw: 0.0,
            pitch: 0.95,
            distance: 180.0,
            home_distance: 190.0,
            target_focus: Vec2::ZERO,
            target_yaw: 0.0,
            target_pitch: 0.95,
            target_distance: 180.0,
            bounds_min: Vec2::splat(-200.0),
            bounds_max: Vec2::splat(200.0),
            shake: 0.0,
            time: 0.0,
        }
    }
}

/// 战场主相机标记。
pub use crate::presentation::MainCamera;

/// 镜头输入/更新插件。
pub struct CameraPlugin;

impl Plugin for CameraPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<CameraRig>()
            .add_event::<CameraFocus>()
            .add_event::<CameraShake>()
            .add_systems(
                Update,
                (
                    camera_focus_events,
                    camera_shake_events,
                    camera_input,
                    camera_update,
                )
                    .chain()
                    .run_if(in_state(AppState::InGame)),
            );
    }
}

fn camera_focus_events(mut events: EventReader<CameraFocus>, mut rig: ResMut<CameraRig>) {
    for e in events.read() {
        rig.target_focus = e.target;
        if let Some(z) = e.zoom {
            rig.target_distance = z;
        }
    }
}

fn camera_shake_events(mut events: EventReader<CameraShake>, mut rig: ResMut<CameraRig>) {
    for e in events.read() {
        rig.shake = (rig.shake + e.strength).min(1.6);
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum DragMode {
    #[default]
    None,
    /// 左键已按下但尚未超过点击阈值。
    LeftPending,
    LeftPan,
    LeftRotate,
    MiddleRotate,
    RightPan,
}

#[derive(Default)]
struct DragState {
    mode: DragMode,
    pending: Vec2,
}

fn camera_input(
    keys: Res<ButtonInput<KeyCode>>,
    buttons: Res<ButtonInput<MouseButton>>,
    mut wheel: EventReader<MouseWheel>,
    mut motion: EventReader<MouseMotion>,
    pointer: Res<PointerState>,
    modal: Res<ModalState>,
    cfg: Res<EngineConfig>,
    frame: Option<Res<ViewFrame>>,
    ui_interactions: Query<&bevy::prelude::Interaction, With<Node>>,
    mut rig: ResMut<CameraRig>,
    mut drag: Local<DragState>,
    mut input_out: EventWriter<crate::input::EngineInput>,
) {
    let _perf = crate::perf::span("camera.camera_input");
    if modal.any() {
        *drag = DragState::default();
        motion.clear();
        return;
    }
    let speed = 70.0 * cfg.camera_speed;
    let wasd = cfg.camera_wasd;
    let mut pan = Vec2::ZERO;
    if (wasd && keys.pressed(KeyCode::KeyW)) || keys.pressed(KeyCode::ArrowUp) {
        pan.y -= 1.0;
    }
    if (wasd && keys.pressed(KeyCode::KeyS)) || keys.pressed(KeyCode::ArrowDown) {
        pan.y += 1.0;
    }
    if (wasd && keys.pressed(KeyCode::KeyA)) || keys.pressed(KeyCode::ArrowLeft) {
        pan.x -= 1.0;
    }
    if (wasd && keys.pressed(KeyCode::KeyD)) || keys.pressed(KeyCode::ArrowRight) {
        pan.x += 1.0;
    }
    if pan != Vec2::ZERO {
        let (sin, cos) = rig.yaw.sin_cos();
        let forward = Vec2::new(-sin, -cos);
        let right = Vec2::new(cos, -sin);
        let delta = (forward * -pan.y + right * pan.x) * speed;
        rig.target_focus += delta;
    }
    if keys.pressed(KeyCode::KeyQ) {
        rig.target_yaw += 1.4 * cfg.camera_speed;
    }
    if keys.pressed(KeyCode::KeyE) {
        rig.target_yaw -= 1.4 * cfg.camera_speed;
    }

    // 滚轮缩放；UI 上不响应。
    let mut zoom = 0.0;
    for ev in wheel.read() {
        zoom += ev.y;
    }
    let any_btn_just_pressed = buttons.just_pressed(MouseButton::Left)
        || buttons.just_pressed(MouseButton::Middle)
        || buttons.just_pressed(MouseButton::Right);
    let over_ui = if pointer.over_ui {
        true
    } else if zoom != 0.0 || (drag.mode == DragMode::None && any_btn_just_pressed) {
        ui_interactions
            .iter()
            .any(|i| !matches!(i, bevy::prelude::Interaction::None))
    } else {
        false
    };

    if !over_ui && zoom != 0.0 {
        rig.target_distance = (rig.target_distance * (1.0 - zoom * 0.12)).clamp(55.0, 360.0);
        input_out.write(crate::input::EngineInput::CameraGesture {
            kind: crate::input::CameraGestureKind::Zoom,
            delta: zoom.abs(),
        });
    }

    // 本帧鼠标位移（UI 上也会读取并丢弃，避免积压）。
    let mut movement = Vec2::ZERO;
    for ev in motion.read() {
        movement += ev.delta;
    }

    // 开始新的拖动。只有在没有进行中的拖动、且按下时不在 UI 上才响应。
    if drag.mode == DragMode::None && !over_ui {
        if buttons.just_pressed(MouseButton::Left) {
            drag.mode = if keys.pressed(KeyCode::ShiftLeft) || keys.pressed(KeyCode::ShiftRight) {
                DragMode::LeftRotate
            } else {
                DragMode::LeftPending
            };
            drag.pending = Vec2::ZERO;
        } else if buttons.just_pressed(MouseButton::Middle) {
            drag.mode = DragMode::MiddleRotate;
        } else if buttons.just_pressed(MouseButton::Right) {
            drag.mode = DragMode::RightPan;
        }
    }

    // 按钮松开/丢失后重置，避免下一次移动继续拖动。
    let held = match drag.mode {
        DragMode::None => false,
        DragMode::LeftPending | DragMode::LeftPan | DragMode::LeftRotate => {
            buttons.pressed(MouseButton::Left)
        }
        DragMode::MiddleRotate => buttons.pressed(MouseButton::Middle),
        DragMode::RightPan => buttons.pressed(MouseButton::Right),
    };
    if drag.mode != DragMode::None && !held {
        drag.mode = DragMode::None;
        drag.pending = Vec2::ZERO;
    }

    if drag.mode == DragMode::LeftPending {
        drag.pending += movement;
        if drag.pending.length() < 6.0 {
            movement = Vec2::ZERO;
        } else {
            // 超过点击阈值后，把按下以来的全部位移一次性补上，避免“先丢 6px”。
            movement = std::mem::take(&mut drag.pending);
            drag.mode = DragMode::LeftPan;
        }
    }

    if movement != Vec2::ZERO {
        match drag.mode {
            DragMode::LeftPan | DragMode::RightPan => {
                let (sin, cos) = rig.yaw.sin_cos();
                let forward = Vec2::new(-sin, -cos);
                let right = Vec2::new(cos, -sin);
                // 抓取式：光标向右拖动 → 镜头向左移，地图内容跟随鼠标。
                let scale = rig.distance / 700.0;
                rig.target_focus += (right * -movement.x + forward * movement.y) * scale;
                input_out.write(crate::input::EngineInput::CameraGesture {
                    kind: crate::input::CameraGestureKind::Pan,
                    delta: movement.length(),
                });
            }
            DragMode::LeftRotate | DragMode::MiddleRotate => {
                rig.target_yaw -= movement.x * 0.0055;
                rig.target_pitch = (rig.target_pitch + movement.y * 0.0045).clamp(0.18, 1.38);
                input_out.write(crate::input::EngineInput::CameraGesture {
                    kind: crate::input::CameraGestureKind::Rotate,
                    delta: movement.length(),
                });
            }
            DragMode::None | DragMode::LeftPending => {}
        }
    }

    // 键盘 F 聚焦选中单位。
    if keys.just_pressed(KeyCode::KeyF) {
        if let Some(frame) = frame.as_ref() {
            if let Some(h) = frame.view.interaction.selected_pos() {
                rig.target_focus = crate::hexmap::axial_to_world(h);
                rig.target_distance = rig.target_distance.min(150.0);
            }
        }
    }
    // 回到全图。
    if keys.just_pressed(KeyCode::Home) {
        rig.target_focus = (rig.bounds_min + rig.bounds_max) * 0.5;
        rig.target_distance = rig.home_distance;
    }
}

fn camera_update(
    time: Res<Time<Real>>,
    mut rig: ResMut<CameraRig>,
    mut camera: Query<&mut Transform, With<MainCamera>>,
) {
    let _perf = crate::perf::span("camera.camera_update");
    let r = rig.as_ref();
    let clamped_target_focus = Vec2::new(
        r.target_focus
            .x
            .clamp(r.bounds_min.x - 25.0, r.bounds_max.x + 25.0),
        r.target_focus
            .y
            .clamp(r.bounds_min.y - 25.0, r.bounds_max.y + 25.0),
    );
    let settled = r.shake <= 0.001
        && (r.focus - clamped_target_focus).length_squared() < 1e-8
        && (r.yaw - r.target_yaw).abs() < 1e-6
        && (r.pitch - r.target_pitch).abs() < 1e-6
        && (r.distance - r.target_distance).abs() < 1e-5;
    if !settled {
        let dt = time.delta_secs().min(0.1);
        let rm = rig.as_mut();
        if rm.shake > 0.001 {
            rm.time += dt;
        }
        let t = 1.0 - (-dt * 8.0).exp();
        let next_focus = rm.focus.lerp(clamped_target_focus, t);
        rm.focus = if (next_focus - clamped_target_focus).length_squared() < 1e-6 {
            clamped_target_focus
        } else {
            next_focus
        };
        let dy = rm.target_yaw - rm.yaw;
        rm.yaw = if dy.abs() < 1e-5 { rm.target_yaw } else { rm.yaw + dy * t };
        let dp = rm.target_pitch - rm.pitch;
        rm.pitch = if dp.abs() < 1e-5 { rm.target_pitch } else { rm.pitch + dp * t };
        let dd = rm.target_distance - rm.distance;
        rm.distance = if dd.abs() < 1e-4 { rm.target_distance } else { rm.distance + dd * t };
        rm.focus = Vec2::new(
            rm.focus
                .x
                .clamp(rm.bounds_min.x - 25.0, rm.bounds_max.x + 25.0),
            rm.focus
                .y
                .clamp(rm.bounds_min.y - 25.0, rm.bounds_max.y + 25.0),
        );
    }
    let shake = if rig.as_ref().shake > 0.001 {
        let dt = time.delta_secs().min(0.1);
        let rm = rig.as_mut();
        let s = rm.shake * 2.2;
        rm.shake = (rm.shake - dt * 2.4).max(0.0);
        Vec3::new(
            (rm.time * 61.0).sin() * s,
            (rm.time * 47.0).cos() * s * 0.6,
            (rm.time * 53.0).sin() * s,
        )
    } else {
        Vec3::ZERO
    };
    let r = rig.as_ref();
    let (sp, cp) = (r.pitch.sin(), r.pitch.cos());
    let offset = Vec3::new(
        r.yaw.sin() * cp * r.distance,
        sp * r.distance,
        r.yaw.cos() * cp * r.distance,
    );
    let base = Vec3::new(r.focus.x, 0.0, r.focus.y);
    let look = base + Vec3::Y * 2.0;
    for mut tf in &mut camera {
        let mut desired = Transform::from_translation(base + offset + shake);
        desired.look_at(look + shake * 0.3, Vec3::Y);
        let cur = tf.as_ref();
        if (cur.translation - desired.translation).length_squared() > 1e-8
            || cur.rotation.angle_between(desired.rotation) > 1e-6
        {
            *tf = desired;
        }
    }
}