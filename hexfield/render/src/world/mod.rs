//! 3D 战场视图插件：场景生命周期、灯光/相机、地形、单位、特效、高亮。
//!
//! 引擎只消费 [`crate::ViewFrame`]（宿主从游戏脚本更新）；场景版本
//! （scene_revision）变化时整体重建，保证换图/读档干净。

pub mod assets;
pub mod building_style;
pub mod buildings;
pub mod fx;
pub mod highlights;
pub use crate::mesh_kit;
pub mod model_kit;
#[cfg(feature = "military-models")]
pub mod models;
pub mod support;
pub mod terrain;
pub mod terrain_style;
pub mod units;

use crate::camera::{CameraFocus, CameraRig};
use crate::config::{AppState, EngineConfig};
use crate::view::{Hex, KeypointView, SideStyle};
use crate::ViewFrame;
use assets::WorldAssets;
use bevy::asset::load_internal_asset;
use bevy::core_pipeline::tonemapping::Tonemapping;
use bevy::pbr::{DistanceFog, FogFalloff, MaterialPlugin};
use bevy::prelude::*;
use bevy::render::view::RenderLayers;

/// 3D 战场根实体。
#[derive(Component)]
pub struct WorldRoot;

/// 太阳/月光光源标记。
#[derive(Component)]
pub struct SunLight;

/// 据点地面标记/旗帜所属的视觉角色。
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum KeypointVisualRole {
    /// 地面标记：大本营三环或关键据点加粗六边形。
    Ground,
    /// 旗面：随控制方换色。
    Flag,
}

/// 关键据点/大本营的视觉实体；每帧按当前控制方刷新材质颜色。
#[derive(Component)]
pub struct KeypointVisual {
    pub hex: Hex,
    pub role: KeypointVisualRole,
}

/// 已构建的场景版本。
#[derive(Resource, Default)]
pub struct BuiltWorld {
    pub revision: u64,
}

pub struct WorldPlugin;

impl Plugin for WorldPlugin {
    fn build(&self, app: &mut App) {
        load_internal_asset!(
            app,
            crate::material::BUILDING_ARRAY_SHADER_HANDLE,
            "../building_array.wgsl",
            Shader::from_wgsl
        );
        load_internal_asset!(
            app,
            crate::material::SKY_SHADER_HANDLE,
            "../sky.wgsl",
            Shader::from_wgsl
        );
        load_internal_asset!(
            app,
            crate::material::NIGHT_LIT_SHADER_HANDLE,
            "../night_lit.wgsl",
            Shader::from_wgsl
        );
        app.add_plugins(MaterialPlugin::<crate::material::BuildingArrayMaterial>::default())
            .add_plugins(MaterialPlugin::<crate::material::SkyMaterial> {
                prepass_enabled: false,
                shadows_enabled: false,
                ..default()
            })
            .add_plugins(MaterialPlugin::<crate::material::NightLitMaterial> {
                prepass_enabled: false,
                shadows_enabled: false,
                ..default()
            })
            .init_resource::<BuiltWorld>()
            .init_resource::<terrain::TerrainCache>()
            .init_resource::<crate::badges::BadgeAssets>()
            .init_resource::<crate::badges::BadgeIcons>()
            .add_systems(OnExit(AppState::MainMenu), crate::menu_scene::cleanup)
            .add_systems(OnExit(AppState::InGame), cleanup_world)
            .add_systems(Update, crate::badges::fulfill_requests)
            .add_systems(PostUpdate, units::publish_marker_anchors)
            .add_systems(
                Update,
                (
                    crate::menu_scene::ensure_menu_scene,
                    crate::menu_scene::animate_menu_camera,
                )
                    .chain()
                    .run_if(in_state(AppState::MainMenu)),
            )
            .init_resource::<WorldAssets>()
            .init_resource::<crate::registry::ModelRegistry>()
            .init_resource::<crate::registry::ModelCache>()
            .init_resource::<fx::VisualQueue>()
            .init_resource::<highlights::HighlightState>()
            .init_resource::<highlights::PathVisual>()
            .init_resource::<support::SupportMarkerState>()
            .init_resource::<support::StrikeAircraft>()
            .add_systems(
                Update,
                (
                    ensure_world,
                    sync_shadow_setting,
                    sync_side_palette,
                    sync_keypoint_visuals,
                    sync_camera_focus,
                    units::sync_units,
                    fx::collect_visuals,
                    fx::process_visuals,
                    highlights::sync_highlights,
                    units::animate_units,
                    units::spin_rotors,
                    units::tick_wrecks,
                    fx::tick_fx,
                    support::tick_support,
                    fx::sync_smoke_field,
                    support::sync_support_markers,
                    support::animate_support_markers,
                    highlights::update_rings,
                    highlights::sync_path_visual,
                    highlights::draw_gizmos,
                )
                    .chain()
                    .run_if(in_state(AppState::InGame)),
            );
    }
}

/// 离开对局回主菜单时清空整个战场（相机/灯光/地形/单位/高亮/特效），
/// 否则主菜单会继续显示上一局的 3D 画面，菜单展示台也被压在下面。
fn cleanup_world(
    mut commands: Commands,
    roots: Query<Entity, With<WorldRoot>>,
    mut built: ResMut<BuiltWorld>,
) {
    for entity in &roots {
        commands.entity(entity).despawn();
    }
    built.revision = u64::MAX;
}

/// 构建/重建战场。场景版本变化时整体重建，保证读档/换图干净。
#[allow(clippy::too_many_arguments)]
fn ensure_world(
    mut commands: Commands,
    frame: Option<Res<ViewFrame>>,
    cfg: Res<EngineConfig>,
    mut built: ResMut<BuiltWorld>,
    mut queue: ResMut<fx::VisualQueue>,
    roots: Query<Entity, With<WorldRoot>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    assets: Option<Res<WorldAssets>>,
    mut terrain_cache: ResMut<terrain::TerrainCache>,
    mut camera_rig: ResMut<CameraRig>,
    target: Res<crate::config::RenderTargetImage>,
) {
    let _perf = crate::perf::span("world.ensure_world");
    let Some(frame) = frame else {
        return;
    };
    let view = &frame.view;
    let assets = assets.expect("WorldAssets 必须在 Startup 初始化");
    if built.revision == view.scene_revision && !roots.is_empty() {
        return;
    }
    queue.items.clear();
    for e in &roots {
        commands.entity(e).despawn();
    }
    let root = commands
        .spawn((WorldRoot, Transform::default(), Visibility::default()))
        .id();

    let night = view.map.night;
    commands.insert_resource(ClearColor(if night {
        Color::srgb_u8(6, 11, 23)
    } else {
        Color::srgb_u8(126, 158, 188)
    }));
    // 程序化天空穹顶（单三角形反向 Z 远平面 + Transparent3d 极远排序 + Early-Z，
    // 确保严格在不透明地表/建筑/兵模之后、半透明烟幕之前绘制，前景覆盖像素 0 片元开销）。
    commands.spawn((
        Mesh3d(assets.sky_mesh.clone()),
        MeshMaterial3d(if night {
            assets.sky_material_night.clone()
        } else {
            assets.sky_material_day.clone()
        }),
        Transform::from_xyz(0.0, -500_000.0, 0.0),
        bevy::render::view::NoFrustumCulling,
        bevy::pbr::NotShadowCaster,
        bevy::pbr::NotShadowReceiver,
        ChildOf(root),
    ));
    commands.insert_resource(AmbientLight {
        color: if night {
            Color::srgb_u8(105, 145, 218)
        } else {
            Color::srgb_u8(190, 205, 220)
        },
        brightness: if night { 1_250.0 } else { 1400.0 },
        ..default()
    });
    // 主光源：白天为暖阳（原规则不变）；黑夜为斜射冷银月光（方向与白天不同，增强夜间起伏与轮廓层次）。
    commands.spawn((
        DirectionalLight {
            color: if night {
                Color::srgb_u8(152, 194, 255)
            } else {
                Color::srgb_u8(255, 240, 215)
            },
            illuminance: if night { 6_200.0 } else { 6_200.0 },
            shadows_enabled: cfg.shadows,
            ..default()
        },
        if night {
            Transform::from_xyz(-130.0, 155.0, 110.0).looking_at(Vec3::ZERO, Vec3::Y)
        } else {
            Transform::from_xyz(120.0, 200.0, 90.0).looking_at(Vec3::ZERO, Vec3::Y)
        },
        SunLight,
        ChildOf(root),
    ));
    // 补光：白天维持原冷色补光；黑夜改为低仰角钢蓝轮廓光，确保背光侧地形/建筑/兵模清晰可见不死黑。
    commands.spawn((
        DirectionalLight {
            color: if night {
                Color::srgb_u8(94, 142, 215)
            } else {
                Color::srgb_u8(90, 130, 180)
            },
            illuminance: if night { 2_200.0 } else { 2_200.0 },
            shadows_enabled: false,
            ..default()
        },
        if night {
            Transform::from_xyz(155.0, 85.0, -135.0).looking_at(Vec3::ZERO, Vec3::Y)
        } else {
            Transform::from_xyz(-150.0, 90.0, -120.0).looking_at(Vec3::ZERO, Vec3::Y)
        },
        ChildOf(root),
    ));

    // 主相机。MSAA 档位由设置面板控制（默认 4×，与旧版一致）。
    // 注意：UI 相机必须使用同一采样数，否则共享渲染目标的画面会整体消失。
    commands.spawn((
        Camera3d::default(),
        crate::config::msaa_setting(cfg.msaa),
        Camera {
            hdr: false,
            target: target
                .0
                .clone()
                .map(|h| bevy::render::camera::RenderTarget::Image(h.into()))
                .unwrap_or_default(),
            ..default()
        },
        Tonemapping::AcesFitted,
        bevy::render::camera::Exposure { ev100: 10.7 },
        DistanceFog {
            color: if night {
                Color::srgb_u8(12, 22, 42)
            } else {
                Color::srgb_u8(168, 198, 224)
            },
            falloff: if night {
                FogFalloff::Linear {
                    start: 280.0,
                    end: 860.0,
                }
            } else {
                FogFalloff::Linear {
                    start: 360.0,
                    end: 1050.0,
                }
            },
            ..default()
        },
        Transform::default(),
        crate::camera::MainCamera,
        // 主 3D 相机渲染战场层 0 + Gizmos 辅助层 1。
        RenderLayers::from_layers(&[0, 1]),
        ChildOf(root),
    ));

    *terrain_cache = terrain::spawn_terrain(
        &mut commands,
        root,
        view.scene_revision,
        &view.map,
        &view.keypoints,
        cfg.shadows,
        match std::env::var("HEXFIELD_MAP_DETAIL").as_deref() {
            Ok("high") => false,
            Ok("optimized") => true,
            _ => cfg.model_detail != crate::config::ModelDetail::High,
        },
        &mut images,
        &mut materials,
        &assets,
        &mut meshes,
    );
    crate::perf::event_with("scene.build", || {
        serde_json::json!({
            "scene_revision": view.scene_revision,
            "units": view.units.len() + view.air_units.len(),
            "smoke_cells": view.smoke.len(),
            "buildings": view.map.buildings.len(),
            "forests": view.map.forests.len(),
            "obstacles": view.map.obstacles.len(),
            "rows": view.map.rows,
            "cols": view.map.cols,
            "model_detail": cfg.model_detail.label(),
            "msaa": cfg.msaa.label(),
            "shadows": cfg.shadows,
        })
    });

    // 选中/悬停环（贴地辅助图形不投射阴影）
    commands.spawn((
        Mesh3d(assets.selection_ring_mesh.clone()),
        MeshMaterial3d(assets.selection_ring.clone()),
        Transform::default(),
        Visibility::Hidden,
        bevy::pbr::NotShadowCaster,
        highlights::SelectionRing,
        ChildOf(root),
    ));
    commands.spawn((
        Mesh3d(assets.ring_mesh.clone()),
        MeshMaterial3d(assets.ring_white.clone()),
        Transform::default().with_scale(Vec3::splat(4.4)),
        Visibility::Hidden,
        bevy::pbr::NotShadowCaster,
        highlights::HoverRing,
        ChildOf(root),
    ));
    commands.spawn((
        Mesh3d(assets.hover_hex_mesh.clone()),
        MeshMaterial3d(assets.ring_white.clone()),
        Transform::default(),
        Visibility::Hidden,
        bevy::pbr::NotShadowCaster,
        highlights::HoverHexOutline,
        ChildOf(root),
    ));
    commands.spawn((
        Mesh3d(assets.hover_hex_mesh.clone()),
        MeshMaterial3d(assets.selection_ring.clone()),
        Transform::default(),
        Visibility::Hidden,
        bevy::pbr::NotShadowCaster,
        highlights::SelectionHexOutline,
        ChildOf(root),
    ));

    // 开局镜头：整张战场居中；部署区域非空时聚焦该区。
    let (min, max) = terrain::map_bounds(&view.map);
    let span = max - min;
    let home_distance = (span.x.max(span.y) * 0.82).clamp(170.0, 340.0);
    let mut center = terrain::map_center(&view.map);
    let mut initial_distance = home_distance;
    let cells: Vec<Hex> = view.interaction.deploy_cells.iter().copied().collect();
    if !cells.is_empty() {
        let sum = cells
            .iter()
            .map(|h| crate::hexmap::axial_to_world(*h))
            .fold(Vec2::ZERO, |a, b| a + b);
        center = sum / cells.len() as f32;
        initial_distance = 105.0;
    }
    camera_rig.home_distance = home_distance;
    camera_rig.focus = center;
    camera_rig.target_focus = center;
    camera_rig.bounds_min = min;
    camera_rig.bounds_max = max;
    camera_rig.yaw = 0.0;
    camera_rig.target_yaw = 0.0;
    camera_rig.pitch = 1.12;
    camera_rig.target_pitch = 1.12;
    camera_rig.distance = initial_distance;
    camera_rig.target_distance = initial_distance;

    commands.insert_resource(highlights::PathVisual::default());
    built.revision = view.scene_revision;
    debug!("构建战场：版本 {}", built.revision);
}

/// 据点易手后，地面标记与旗面立即换成当前控制方的阵营色（仅在视图版本变化时执行）。
fn sync_keypoint_visuals(
    frame: Option<Res<ViewFrame>>,
    assets: Res<WorldAssets>,
    mut visuals: Query<(&KeypointVisual, &mut MeshMaterial3d<StandardMaterial>)>,
    mut last_key: Local<(u64, u64)>,
) {
    let Some(frame) = frame else {
        return;
    };
    let key = (frame.view.revision, frame.view.scene_revision);
    if *last_key == key {
        return;
    }
    *last_key = key;
    let keypoints = &frame.view.keypoints;
    for (visual, mut material) in &mut visuals {
        let Some(kp) = keypoints.iter().find(|kp| kp.hex == visual.hex) else {
            continue;
        };
        let side = kp.owner.unwrap_or(0) as usize;
        let expected = match visual.role {
            KeypointVisualRole::Flag => assets.flag_material(side),
            KeypointVisualRole::Ground => assets.objective_material(side),
        };
        if material.0 != expected {
            material.0 = expected;
        }
    }
}

/// 视图调色板变化时刷新 side 材质（旗帜/据点）。
fn sync_side_palette(
    frame: Option<Res<ViewFrame>>,
    mut assets: ResMut<WorldAssets>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut last: Local<Option<Vec<SideStyle>>>,
) {
    let Some(frame) = frame else {
        return;
    };
    let sides = &frame.view.sides;
    let changed = last
        .as_ref()
        .map(|prev| {
            prev.len() != sides.len()
                || prev
                    .iter()
                    .zip(sides)
                    .any(|(a, b)| a.color != b.color || a.dark != b.dark)
        })
        .unwrap_or(true);
    if changed {
        assets.sync_side_palette(&mut materials, sides);
        *last = Some(sides.clone());
    }
}

/// 设置面板切换阴影时立即生效。
fn sync_shadow_setting(
    cfg: Res<EngineConfig>,
    mut lights: Query<&mut DirectionalLight, With<SunLight>>,
) {
    if !cfg.is_changed() {
        return;
    }
    for mut light in &mut lights {
        if light.shadows_enabled != cfg.shadows {
            light.shadows_enabled = cfg.shadows;
        }
    }
}

/// 视图里的相机聚焦指令 → CameraFocus 事件（只在变化时发一次）。
fn sync_camera_focus(
    frame: Option<Res<ViewFrame>>,
    mut focus: EventWriter<CameraFocus>,
    mut last: Local<Option<Hex>>,
) {
    let Some(frame) = frame else {
        return;
    };
    let target = frame.view.interaction.camera_focus;
    if target != *last {
        if let Some(h) = target {
            focus.write(CameraFocus {
                target: crate::hexmap::axial_to_world(h),
                zoom: None,
            });
        }
        *last = target;
    }
}

/// 供 stage2 高亮/特效使用的据点查找辅助。
pub fn keypoint_at<'a>(keypoints: &'a [KeypointView], hex: Hex) -> Option<&'a KeypointView> {
    keypoints.iter().find(|kp| kp.hex == hex)
}

#[cfg(test)]
mod cleanup_tests {
    use super::*;

    #[test]
    fn leaving_game_despawns_world_root() {
        let mut app = App::new();
        app.init_resource::<BuiltWorld>();
        app.add_systems(Update, cleanup_world);
        let root = app.world_mut().spawn(WorldRoot).id();
        app.update();
        assert!(app.world().get_entity(root).is_err(), "WorldRoot 应被清理");
        assert_eq!(app.world().resource::<BuiltWorld>().revision, u64::MAX);
    }
}
