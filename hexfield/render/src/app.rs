//! 应用装配与插件注册。
//!
//! 宿主可以直接用 [`window`] 快速起一个窗口 App，也可以自己组装 Bevy App：
//! 只需插入 [`crate::ViewFrame`] / [`EngineConfig`] / [`crate::config::AssetRoot`]
//! 并添加 [`EnginePlugin`]（见 lib.rs 文档）。

use crate::config::{
    resolve_assets_dir, AppState, AssetRoot, EngineConfig, MenuError, ModelDetail, MsaaLevel,
    PointerState, RenderTargetImage,
};
use bevy::gizmos::config::{DefaultGizmoConfigGroup, GizmoConfig};
use bevy::gizmos::AppGizmoBuilder;
use bevy::prelude::*;
use bevy::render::renderer::RenderAdapterInfo;
use bevy::render::view::RenderLayers;
use bevy::window::WindowResolution;
use std::path::PathBuf;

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
        .add_plugins(
            DefaultPlugins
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

/// 可选的帧率上限。`fps_cap = 0` 关闭。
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
        }
    }
    state.last = Some(std::time::Instant::now());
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