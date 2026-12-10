//! 应用装配与插件注册。
//!
//! 宿主可以直接用 [`window`] 快速起一个窗口 App，也可以自己组装 Bevy App：
//! 只需插入 [`crate::ViewFrame`] / [`EngineConfig`] / [`crate::config::AssetRoot`]
//! 并添加 [`EnginePlugin`]（见 lib.rs 文档）。

use crate::config::{
    resolve_assets_dir, AppState, AssetRoot, EngineConfig, MenuError, ModelDetail, MsaaLevel,
    PointerState, RenderTargetImage,
};
use bevy::app::TaskPoolThreadAssignmentPolicy;
use bevy::ecs::schedule::ExecutorKind;
use bevy::gizmos::config::{DefaultGizmoConfigGroup, GizmoConfig};
use bevy::gizmos::AppGizmoBuilder;
use bevy::prelude::*;
use bevy::render::renderer::RenderAdapterInfo;
use bevy::render::view::RenderLayers;
use bevy::render::{Render, RenderApp};
use bevy::window::WindowResolution;
use bevy::winit::{UpdateMode, WinitSettings};
use std::path::PathBuf;
use std::time::Duration;

/// 引擎总插件：相机 + 世界 + 输入 + 声明式 UI 套件 +（可选）内置军事模型包。
pub struct EnginePlugin;

impl Plugin for EnginePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<EngineConfig>()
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
        .add_systems(Last, cap_frame_rate);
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
    overrides: Option<Res<QualityOverrides>>,
    adapter: Option<Res<RenderAdapterInfo>>,
) {
    if std::env::var("HEXFIELD_AUTO_QUALITY").as_deref() == Ok("0") {
        return;
    }
    let Some(adapter) = adapter else {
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
            "检测到集成显卡（{}），自动采用轻量画质：{}",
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
    last: Option<std::time::Instant>,
}

/// 可选的帧率上限。`fps_cap = 0` 关闭；使用无漂移截止时间避免系统定时器抖动拉低实际帧率。
fn cap_frame_rate(cfg: Res<EngineConfig>, mut state: ResMut<FrameCapState>) {
    let cap = cfg.fps_cap;
    if cap == 0 {
        state.last = Some(std::time::Instant::now());
        return;
    }
    let interval = std::time::Duration::from_secs_f64(1.0 / f64::from(cap));
    let now = std::time::Instant::now();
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
    device_type == "IntegratedGpu"
        && (name.contains("intel") || name.contains("amd") || name.contains("radeon"))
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
}