//! 应用装配与插件注册。
//!
//! 宿主可以直接用 [`window`] 快速起一个窗口 App，也可以自己组装 Bevy App：
//! 只需插入 [`crate::ViewFrame`] / [`EngineConfig`] / [`crate::config::AssetRoot`]
//! 并添加 [`EnginePlugin`]（见 lib.rs 文档）。

use crate::camera::CameraRig;
use crate::config::{
    resolve_assets_dir, AppState, AssetRoot, EngineConfig, MenuError, ModelDetail, MsaaLevel,
    PointerState, RenderTargetImage,
};
use crate::ViewFrame;
use bevy::app::TaskPoolThreadAssignmentPolicy;
use bevy::ecs::schedule::ExecutorKind;
use bevy::gizmos::config::{DefaultGizmoConfigGroup, GizmoConfig};
use bevy::gizmos::AppGizmoBuilder;
use bevy::input::keyboard::KeyboardInput;
use bevy::input::mouse::{MouseButtonInput, MouseMotion, MouseWheel};
use bevy::prelude::*;
use bevy::render::renderer::RenderAdapterInfo;
use bevy::render::view::RenderLayers;
use bevy::render::{Render, RenderApp};
use bevy::window::WindowResolution;
use bevy::winit::{UpdateMode, WinitSettings};
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// 引擎总插件：相机 + 世界 + 输入 + 声明式 UI 套件 +（可选）内置军事模型包。
pub struct EnginePlugin;

impl Plugin for EnginePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<EngineConfig>()
            .init_resource::<ThermalGovernor>()
            .init_resource::<PointerState>()
            .init_resource::<crate::config::ModalState>()
            .init_resource::<MenuError>()
            .init_resource::<RenderTargetImage>()
            .add_plugins((
                crate::camera::CameraPlugin,
                crate::world::WorldPlugin,
                crate::input::InputPlugin,
                crate::ui::UiKitPlugin,
            ))
            .add_systems(
                Update,
                (
                    crate::markers::ensure_root,
                    crate::markers::ensure_ui_camera,
                    crate::markers::attach_roots,
                    crate::markers::sync_markers,
                    crate::markers::marker_clicks,
                )
                    .chain(),
            );
        #[cfg(feature = "military-models")]
        app.add_plugins(crate::world::models::MilitaryModelsPlugin);
    }
}

/// 温控与低功耗治理状态（面向受限核显与严苛限热笔记本）。
///
/// 1. **空闲降温节流**：在回合制思考阶段（无键鼠输入、镜头静止、无战斗/移动/空袭动画），
///    超过 `2.5s` 自动降为 `30 FPS`，超过 `10s` 降为 `20 FPS`，令 CPU+核显共享封装功耗
///    大幅下降以主动散热；一旦出现任何鼠标/键盘输入、视角移动或动画播放，当帧零延迟恢复满帧（如 60 FPS）。
/// 2. **热降频自适应 LOD 保护**：监测活跃帧真实计算耗时（不含帧率上限休眠），
///    若设备因严苛温控墙导致持续活跃帧耗时 > 18.0ms，自动平缓收缩步兵远景 LOD 距离系数
///    （`1.0 -> 0.60`），释放几何与光栅压力；帧耗时回到 < 13.0ms 后平缓恢复。
#[derive(Resource, Debug, Clone)]
pub struct ThermalGovernor {
    /// 是否启用空闲降温降帧（核显/软渲染默认开启；`HEXFIELD_THERMAL_SAVE=0|1` 可覆写）。
    pub idle_cooling_enabled: bool,
    /// 当前是否处于受限硬件环境（核显 / 虚拟 GPU / 软件渲染）。
    pub constrained_device: bool,
    /// 最近一次交互/动画活跃时间。
    pub last_activity: Instant,
    last_revision: u64,
    last_scene_revision: u64,
    /// 当前生效的帧率上限（0 = 不限；空闲时低于 `cfg.fps_cap`）。
    pub effective_fps_cap: u32,
    /// 动态 LOD 距离缩放系数（`0.60..=1.0`，1.0 为默认满距离）。
    pub lod_scale: f32,
    /// 活跃帧真实耗时指数滑动平均（ms，不含 sleep）。
    active_ms_ema: f32,
    hot_secs: f32,
    cool_secs: f32,
    warmup_frames: u32,
}

impl Default for ThermalGovernor {
    fn default() -> Self {
        Self {
            idle_cooling_enabled: false,
            constrained_device: false,
            last_activity: Instant::now(),
            last_revision: u64::MAX,
            last_scene_revision: u64::MAX,
            effective_fps_cap: 0,
            lod_scale: 1.0,
            active_ms_ema: 8.0,
            hot_secs: 0.0,
            cool_secs: 0.0,
            warmup_frames: 30,
        }
    }
}

impl ThermalGovernor {
    /// 根据空闲时长计算当前生效的帧率上限。
    pub fn compute_effective_fps_cap(&self, base_cap: u32, idle_secs: f32) -> u32 {
        if !self.idle_cooling_enabled {
            return base_cap;
        }
        let active_cap = if base_cap == 0 { 60 } else { base_cap };
        if idle_secs >= 10.0 {
            active_cap.min(20)
        } else if idle_secs >= 2.5 {
            active_cap.min(30)
        } else {
            base_cap
        }
    }

    /// 按活跃帧耗时平滑调节步兵远景 LOD 距离系数，抵御硬件严苛温控降频。
    pub fn update_thermal_lod(&mut self, active_ms: f32, dt: f32, is_idle_throttled: bool) {
        if self.warmup_frames > 0 {
            self.warmup_frames -= 1;
            return;
        }
        if is_idle_throttled || !active_ms.is_finite() || active_ms <= 0.0 || dt <= 0.0 {
            return;
        }
        let alpha = (dt * 2.5).clamp(0.02, 0.25);
        self.active_ms_ema += (active_ms.min(80.0) - self.active_ms_ema) * alpha;
        if self.active_ms_ema > 18.0 {
            self.cool_secs = 0.0;
            self.hot_secs += dt;
            if self.hot_secs >= 1.5 {
                self.lod_scale = (self.lod_scale - dt * 0.12).max(0.60);
            }
        } else if self.active_ms_ema < 13.0 {
            self.hot_secs = 0.0;
            self.cool_secs += dt;
            if self.cool_secs >= 4.0 {
                self.lod_scale = (self.lod_scale + dt * 0.08).min(1.0);
            }
        } else {
            self.hot_secs = (self.hot_secs - dt * 0.5).max(0.0);
            self.cool_secs = (self.cool_secs - dt * 0.5).max(0.0);
        }
    }
}

/// 记录用户是否显式指定了画质参数，避免自动档位覆盖手动选择。
#[derive(Resource, Clone, Copy, Default)]
pub struct QualityOverrides {
    pub model_detail: bool,
    pub msaa: bool,
    pub fps_cap: bool,
}

/// 低发热线程池配置：默认使用极简线程数（1 compute + 1 async + 1 io），
/// 避免默认按逻辑核数拉起 20~40 个线程导致每帧 futex 唤醒风暴与笔记本 CPU 过热降频。
/// 设置 `HEXFIELD_THREADS=0` 可恢复 Bevy 默认自动线程数，或指定正整数设置 compute 线程数。
pub fn thermal_task_pool_plugin() -> TaskPoolPlugin {
    if let Ok(raw) = std::env::var("HEXFIELD_THREADS") {
        let trimmed = raw.trim();
        if trimmed == "0" {
            return TaskPoolPlugin::default();
        }
        if let Ok(n) = trimmed.parse::<usize>() {
            return build_task_pool(n.clamp(1, 32));
        }
    }
    build_task_pool(1)
}

fn build_task_pool(compute_threads: usize) -> TaskPoolPlugin {
    let fixed_one = TaskPoolThreadAssignmentPolicy {
        min_threads: 1,
        max_threads: 1,
        percent: 0.0,
        on_thread_spawn: None,
        on_thread_destroy: None,
    };
    TaskPoolPlugin {
        task_pool_options: TaskPoolOptions {
            min_total_threads: compute_threads + 2,
            max_total_threads: compute_threads + 2,
            io: fixed_one.clone(),
            async_compute: fixed_one,
            compute: TaskPoolThreadAssignmentPolicy {
                min_threads: compute_threads,
                max_threads: compute_threads,
                percent: 1.0,
                on_thread_spawn: None,
                on_thread_destroy: None,
            },
        },
    }
}

/// 将主世界与渲染世界的核心调度切换为 `SingleThreaded` 执行器：
/// 本引擎单帧 ECS 工作量约 1~2ms，单线程紧凑执行可消除跨核调度/缓存抖动与内核上下文切换，
/// 实测总 CPU 耗时降低 65%+ 且不损失帧率与画质。设置 `HEXFIELD_MULTI_EXEC=1` 可切回默认多线程调度。
pub fn configure_low_cpu_schedules(app: &mut App) {
    if std::env::var("HEXFIELD_MULTI_EXEC").as_deref() == Ok("1") {
        return;
    }
    app.edit_schedule(First, |s| {
        s.set_executor_kind(ExecutorKind::SingleThreaded);
    });
    app.edit_schedule(PreUpdate, |s| {
        s.set_executor_kind(ExecutorKind::SingleThreaded);
    });
    app.edit_schedule(RunFixedMainLoop, |s| {
        s.set_executor_kind(ExecutorKind::SingleThreaded);
    });
    app.edit_schedule(Update, |s| {
        s.set_executor_kind(ExecutorKind::SingleThreaded);
    });
    app.edit_schedule(PostUpdate, |s| {
        s.set_executor_kind(ExecutorKind::SingleThreaded);
    });
    app.edit_schedule(Last, |s| {
        s.set_executor_kind(ExecutorKind::SingleThreaded);
    });
    if let Some(render_app) = app.get_sub_app_mut(RenderApp) {
        render_app.edit_schedule(Render, |s| {
            s.set_executor_kind(ExecutorKind::SingleThreaded);
        });
    }
}

/// 快速构建一个窗口 App（宿主仍需在之后插入/更新 ViewFrame）。
pub fn window(cfg: EngineConfig, assets: Option<PathBuf>, overrides: QualityOverrides) -> App {
    let assets = resolve_assets_dir(&assets);
    info!("assets 目录：{}", assets.display());
    crate::device::warn_if_power_limited();

    let mut app = App::new();
    app.insert_resource(cfg.clone())
        .insert_resource(overrides)
        .insert_resource(AssetRoot(assets.clone()))
        .insert_resource(ClearColor(Color::srgb_u8(8, 12, 17)))
        .insert_resource(WinitSettings {
            // 前台保持连续流畅帧率；切到后台/失焦时自动切为低功耗响应式刷新（~8 FPS），
            // 收到输入或重新聚焦立即唤醒，避免切屏后笔记本持续高热。
            focused_mode: UpdateMode::Continuous,
            unfocused_mode: UpdateMode::reactive_low_power(Duration::from_millis(120)),
        })
        .add_plugins(
            DefaultPlugins
                .set(thermal_task_pool_plugin())
                .set(AssetPlugin {
                    file_path: assets.to_string_lossy().to_string(),
                    ..default()
                })
                .set(crate::device::render_plugin())
                .set(WindowPlugin {
                    primary_window: Some(Window {
                        title: "Hexfield".into(),
                        resolution: WindowResolution::new(cfg.width as f32, cfg.height as f32),
                        mode: if cfg.fullscreen {
                            bevy::window::WindowMode::Fullscreen(
                                bevy::window::MonitorSelection::Primary,
                                bevy::window::VideoModeSelection::Current,
                            )
                        } else {
                            bevy::window::WindowMode::Windowed
                        },
                        resizable: true,
                        ..default()
                    }),
                    ..default()
                }),
        )
        .init_state::<AppState>()
        .add_plugins(EnginePlugin)
        .init_resource::<FrameCapState>()
        .add_systems(Startup, apply_integrated_gpu_defaults)
        .add_systems(Last, (update_thermal_governor, cap_frame_rate).chain());
    configure_low_cpu_schedules(&mut app);
    if cfg.perf_debug {
        app.add_plugins(crate::perf::PerfDebugPlugin);
    }
    configure_gizmos(&mut app);
    app
}

/// 核显默认使用更轻的画质档，避免 4× MSAA + 原版高模把集成 GPU 推到功耗/温度墙。
/// 显式 overrides 尊重用户选择；`HEXFIELD_AUTO_QUALITY=0` 可整体关闭自动档位。
fn apply_integrated_gpu_defaults(
    mut cfg: ResMut<EngineConfig>,
    mut governor: ResMut<ThermalGovernor>,
    overrides: Option<Res<QualityOverrides>>,
    adapter: Option<Res<RenderAdapterInfo>>,
) {
    let adapter_info = adapter.as_deref();
    let constrained = adapter_info.is_some_and(|a| {
        let device_type = format!("{:?}", a.device_type);
        is_known_integrated_gpu(&a.name, &device_type)
    });
    governor.constrained_device = constrained;
    governor.idle_cooling_enabled = match std::env::var("HEXFIELD_THERMAL_SAVE").as_deref() {
        Ok("1") => true,
        Ok("0") => false,
        _ => constrained,
    };
    if governor.idle_cooling_enabled {
        info!("已启用受限设备温控保护（空闲降温 30/20 FPS + 动态 LOD）");
    }

    if std::env::var("HEXFIELD_AUTO_QUALITY").as_deref() == Ok("0") {
        return;
    }
    let Some(adapter) = adapter_info else {
        return;
    };
    let overrides = overrides.map(|o| *o).unwrap_or_default();
    let device_type = format!("{:?}", adapter.device_type);
    let changes = apply_auto_quality(&mut cfg, &adapter.name, &device_type, overrides);
    if !changes.is_empty() {
        let summary = changes.join(", ");
        crate::perf::event_with("quality.auto", || {
            serde_json::json!({
                "gpu": adapter.name,
                "changes": summary.clone(),
                "model_detail": cfg.model_detail.label(),
                "msaa": cfg.msaa.label(),
                "fps_cap": cfg.fps_cap,
            })
        });
        info!(
            "检测到受限/集成显卡（{}），自动采用轻量画质：{}",
            adapter.name, summary
        );
    }
}

/// 纯函数形式的自动画质决策，便于单元测试覆盖显式参数与不同 GPU。
pub fn apply_auto_quality(
    cfg: &mut EngineConfig,
    adapter_name: &str,
    device_type: &str,
    overrides: QualityOverrides,
) -> Vec<&'static str> {
    if !is_known_integrated_gpu(adapter_name, device_type) {
        return Vec::new();
    }
    let mut changes = Vec::new();
    if !overrides.model_detail && cfg.model_detail == ModelDetail::High {
        cfg.model_detail = ModelDetail::Optimized;
        changes.push("model_detail=optimized");
    }
    if !overrides.msaa && cfg.msaa == MsaaLevel::X4 {
        cfg.msaa = MsaaLevel::Off;
        changes.push("msaa=off");
    }
    if !overrides.fps_cap && cfg.fps_cap == 0 {
        cfg.fps_cap = 60;
        changes.push("fps_cap=60");
    }
    changes
}

#[derive(Resource, Default)]
struct FrameCapState {
    last: Option<Instant>,
    last_work_ms: f32,
}

#[allow(clippy::too_many_arguments)]
fn update_thermal_governor(
    time: Res<Time>,
    cfg: Res<EngineConfig>,
    cap_state: Res<FrameCapState>,
    mut governor: ResMut<ThermalGovernor>,
    frame: Option<Res<ViewFrame>>,
    rig: Option<Res<CameraRig>>,
    mut mouse_motion: EventReader<MouseMotion>,
    mut mouse_wheel: EventReader<MouseWheel>,
    mut mouse_button: EventReader<MouseButtonInput>,
    mut keyboard: EventReader<KeyboardInput>,
    active_fx: Query<
        (),
        Or<(
            With<crate::world::units::MoveAnim>,
            With<crate::world::fx::Tracer>,
            With<crate::world::fx::Projectile>,
            With<crate::world::fx::Explosion>,
            With<crate::world::fx::SmokePuff>,
            With<crate::world::support::StrikeShell>,
            With<crate::world::support::Jet>,
            With<crate::world::support::AaMissile>,
            With<crate::world::support::Bomb>,
        )>,
    >,
) {
    let now = Instant::now();
    let has_mouse_motion = mouse_motion.read().count() > 0;
    let has_mouse_wheel = mouse_wheel.read().count() > 0;
    let has_mouse_button = mouse_button.read().count() > 0;
    let has_keyboard = keyboard.read().count() > 0;
    let mut active = has_mouse_motion
        || has_mouse_wheel
        || has_mouse_button
        || has_keyboard
        || !active_fx.is_empty();

    if let Some(frame) = frame {
        if frame.view.scene_revision != governor.last_scene_revision {
            governor.last_scene_revision = frame.view.scene_revision;
            governor.last_revision = frame.view.revision;
            governor.warmup_frames = 30;
            active = true;
        } else if frame.view.revision != governor.last_revision {
            governor.last_revision = frame.view.revision;
            active = true;
        }
    }
    if let Some(rig) = rig {
        let cam_moving = (rig.focus - rig.target_focus).length_squared() > 1e-4
            || (rig.distance - rig.target_distance).abs() > 1e-3
            || (rig.yaw - rig.target_yaw).abs() > 1e-4
            || (rig.pitch - rig.target_pitch).abs() > 1e-4
            || rig.shake > 1e-4;
        if cam_moving {
            active = true;
        }
    }

    if active {
        governor.last_activity = now;
    }
    let idle_secs = now.saturating_duration_since(governor.last_activity).as_secs_f32();
    let effective_cap = governor.compute_effective_fps_cap(cfg.fps_cap, idle_secs);
    governor.effective_fps_cap = effective_cap;

    let is_idle_throttled = governor.idle_cooling_enabled && idle_secs >= 2.5;
    if governor.constrained_device || cfg.model_detail.is_optimized() {
        governor.update_thermal_lod(cap_state.last_work_ms, time.delta_secs(), is_idle_throttled);
    }
}

/// 可选的帧率上限（结合温控空闲降温节流）。`fps_cap = 0` 且未触发空闲降温时关闭；
/// 使用无漂移截止时间避免系统定时器抖动拉低实际帧率，并精确记录不含 sleep 的单帧真实耗时。
fn cap_frame_rate(
    cfg: Res<EngineConfig>,
    governor: Option<Res<ThermalGovernor>>,
    mut state: ResMut<FrameCapState>,
) {
    let now = Instant::now();
    if let Some(last) = state.last {
        state.last_work_ms = now.saturating_duration_since(last).as_secs_f32() * 1000.0;
    }
    let cap = governor
        .map(|g| {
            if g.idle_cooling_enabled {
                g.effective_fps_cap
            } else {
                cfg.fps_cap
            }
        })
        .unwrap_or(cfg.fps_cap);
    if cap == 0 {
        state.last = Some(now);
        return;
    }
    let interval = Duration::from_secs_f64(1.0 / f64::from(cap));
    if let Some(last) = state.last {
        let target = last + interval;
        if target > now {
            std::thread::sleep(target - now);
            state.last = Some(target);
            return;
        }
    }
    state.last = Some(now);
}

fn is_known_integrated_gpu(name: &str, device_type: &str) -> bool {
    let name = name.to_ascii_lowercase();
    if device_type == "VirtualGpu" || device_type == "Cpu" {
        return true;
    }
    device_type == "IntegratedGpu"
        && !name.contains("apple")
        && (name.contains("intel")
            || name.contains("amd")
            || name.contains("radeon")
            || name.contains("vega")
            || name.contains("adreno")
            || name.contains("mali"))
}

/// 战场 Gizmos 仅由 3D 相机（默认包含所有层）渲染；UI 相机在第 0 层。
pub fn configure_gizmos(app: &mut App) {
    app.insert_gizmo_config(
        DefaultGizmoConfigGroup,
        GizmoConfig {
            render_layers: RenderLayers::layer(1),
            ..default()
        },
    );
}

#[cfg(test)]
mod tests {
    use super::{apply_auto_quality, is_known_integrated_gpu, QualityOverrides};
    use crate::config::{EngineConfig, ModelDetail, MsaaLevel};

    #[test]
    fn detects_weak_integrated_gpus_but_not_apple_silicon() {
        assert!(is_known_integrated_gpu(
            "Intel(R) Arc(tm) Graphics (MTL)",
            "IntegratedGpu"
        ));
        assert!(is_known_integrated_gpu(
            "AMD Radeon 780M Graphics",
            "IntegratedGpu"
        ));
        assert!(!is_known_integrated_gpu("Apple M4 Pro", "IntegratedGpu"));
        assert!(!is_known_integrated_gpu(
            "NVIDIA GeForce RTX 3090",
            "DiscreteGpu"
        ));
    }

    #[test]
    fn integrated_gpu_gets_light_preset_unless_user_forced_flags() {
        let mut cfg = EngineConfig::default();
        let changes = apply_auto_quality(
            &mut cfg,
            "Intel(R) Arc(tm) Graphics (MTL)",
            "IntegratedGpu",
            QualityOverrides::default(),
        );
        assert_eq!(
            changes,
            vec!["model_detail=optimized", "msaa=off", "fps_cap=60"]
        );
        assert_eq!(cfg.model_detail, ModelDetail::Optimized);
        assert_eq!(cfg.msaa, MsaaLevel::Off);

        let mut explicit = EngineConfig::default();
        explicit.model_detail = ModelDetail::High;
        explicit.msaa = MsaaLevel::X4;
        let changes = apply_auto_quality(
            &mut explicit,
            "Intel(R) Arc(tm) Graphics (MTL)",
            "IntegratedGpu",
            QualityOverrides {
                model_detail: true,
                msaa: true,
                fps_cap: true,
            },
        );
        assert!(changes.is_empty());
        assert_eq!(explicit.model_detail, ModelDetail::High);
        assert_eq!(explicit.msaa, MsaaLevel::X4);
    }

    #[test]
    fn detects_virtual_and_software_renderers_as_constrained() {
        assert!(is_known_integrated_gpu(
            "llvmpipe (LLVM 19.1.7, 256 bits)",
            "Cpu"
        ));
        assert!(is_known_integrated_gpu("VirtIO-GPU Venus", "VirtualGpu"));
        assert!(is_known_integrated_gpu(
            "Qualcomm Adreno X1-85",
            "IntegratedGpu"
        ));
    }

    #[test]
    fn thermal_governor_cools_on_idle_and_adapts_lod_under_throttle() {
        let mut gov = super::ThermalGovernor {
            idle_cooling_enabled: true,
            constrained_device: true,
            warmup_frames: 0,
            ..Default::default()
        };
        assert_eq!(gov.compute_effective_fps_cap(60, 0.0), 60);
        assert_eq!(gov.compute_effective_fps_cap(60, 2.4), 60);
        assert_eq!(gov.compute_effective_fps_cap(60, 3.0), 30);
        assert_eq!(gov.compute_effective_fps_cap(60, 11.0), 20);
        // 低于 30 的手动上限保持更低值
        assert_eq!(gov.compute_effective_fps_cap(25, 3.0), 25);

        // 模拟严苛温控降频（持续 25ms 活跃帧）：应平滑收缩 lod_scale
        for _ in 0..120 {
            gov.update_thermal_lod(25.0, 0.05, false);
        }
        assert!(gov.lod_scale < 0.85 && gov.lod_scale >= 0.60);

        // 散热恢复后（持续 8ms 活跃帧）：应平滑恢复到 1.0
        for _ in 0..300 {
            gov.update_thermal_lod(8.0, 0.05, false);
        }
        assert!((gov.lod_scale - 1.0).abs() < 1e-4);
    }
}