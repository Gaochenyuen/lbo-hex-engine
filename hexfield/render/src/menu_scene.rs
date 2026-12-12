//! 主菜单 3D 背景场景：六边形展示台 + 若干模型 + 缓慢环绕镜头。
//!
//! 自包含（不依赖菜单 UI 状态）；模型来自通用注册表，
//! 内置军事包存在时展示 Tank/Ifv/HeavyTank/AaMgv，否则只留展示台。

use crate::config::EngineConfig;
use crate::registry::{ModelCache, ModelRegistry};
use crate::world::assets::WorldAssets;
use crate::world::mesh_kit::{rgb, MeshBuilder};
use bevy::core_pipeline::tonemapping::Tonemapping;
use bevy::pbr::{DistanceFog, FogFalloff};
use bevy::prelude::*;

#[derive(Component)]
pub struct MenuSceneRoot;

#[derive(Component)]
pub struct MenuCamera;

/// 3D 资源在首帧可能尚未初始化：在 Update 中等待资源就绪后补建菜单背景。
pub fn ensure_menu_scene(
    mut commands: Commands,
    assets: Option<Res<WorldAssets>>,
    registry: Option<Res<ModelRegistry>>,
    mut cache: Option<ResMut<ModelCache>>,
    cfg: Res<EngineConfig>,
    mut meshes: ResMut<Assets<Mesh>>,
    target: Res<crate::config::RenderTargetImage>,
    scene: Query<Entity, With<MenuSceneRoot>>,
) {
    if !scene.is_empty() {
        return;
    }
    let (Some(assets), Some(registry), Some(cache)) = (assets, registry, cache.as_mut()) else {
        return;
    };
    spawn_diorama(&mut commands, &assets, &mut meshes, &registry, cache, &cfg, &target);
}

#[allow(clippy::too_many_arguments)]
fn spawn_diorama(
    commands: &mut Commands,
    assets: &WorldAssets,
    meshes: &mut Assets<Mesh>,
    registry: &ModelRegistry,
    cache: &mut ModelCache,
    cfg: &EngineConfig,
    target: &crate::config::RenderTargetImage,
) {
    let root = commands
        .spawn((MenuSceneRoot, Transform::default(), Visibility::default()))
        .id();
    commands.spawn((
        Camera3d::default(),
        // 必须与 UI 相机用同一采样数，否则共享窗口渲染目标的画面会整体消失
        // （低配自动档 msaa=off 时，菜单会只剩 UI、3D 背景整体黑屏）。
        crate::config::msaa_setting(cfg.msaa),
        Camera {
            hdr: false,
            order: 0,
            target: target
                .0
                .clone()
                .map(|h| bevy::render::camera::RenderTarget::Image(h.into()))
                .unwrap_or_default(),
            ..default()
        },
        Tonemapping::AcesFitted,
        DistanceFog {
            color: Color::srgb_u8(152, 184, 214),
            falloff: FogFalloff::Linear {
                start: 85.0,
                end: 240.0,
            },
            ..default()
        },
        Transform::from_xyz(0.0, 22.0, 44.0).looking_at(Vec3::new(0.0, 2.5, 0.0), Vec3::Y),
        MenuCamera,
        ChildOf(root),
    ));
    commands.insert_resource(ClearColor(Color::srgb_u8(126, 158, 188)));
    commands.spawn((
        Mesh3d(assets.sky_mesh.clone()),
        MeshMaterial3d(assets.sky_material_day.clone()),
        Transform::from_xyz(0.0, -500_000.0, 0.0),
        bevy::render::view::NoFrustumCulling,
        bevy::pbr::NotShadowCaster,
        bevy::pbr::NotShadowReceiver,
        ChildOf(root),
    ));
    commands.insert_resource(AmbientLight {
        color: Color::srgb_u8(100, 120, 160),
        brightness: 260.0,
        ..default()
    });
    commands.spawn((
        DirectionalLight {
            color: Color::srgb_u8(255, 235, 205),
            illuminance: 10_000.0,
            shadows_enabled: cfg.shadows,
            ..default()
        },
        Transform::from_xyz(30.0, 55.0, 30.0).looking_at(Vec3::ZERO, Vec3::Y),
        ChildOf(root),
    ));

    // 六边形展示台
    let mut mb = MeshBuilder::new();
    let tiles = [(0, 0), (1, 0), (0, 1), (-1, 1), (2, 0), (1, -1), (-1, 0)];
    for (i, (q, r)) in tiles.iter().enumerate() {
        let c = crate::hexmap::axial_to_world(crate::view::Hex::new(*q, *r));
        let color = if i % 3 == 0 {
            rgb(0x4c6038)
        } else if i % 3 == 1 {
            rgb(0x3f5330)
        } else {
            rgb(0x566b3c)
        };
        mb.hex_face(c, 0.0, 5.75, color);
        mb.hex_face(c, -0.5, 5.55, rgb(0x2a2c28));
    }
    commands.spawn((
        Mesh3d(meshes.add(mb.build())),
        MeshMaterial3d(assets.vertex_material.clone()),
        Transform::default(),
        ChildOf(root),
    ));
    // 地面底座
    commands.spawn((
        Mesh3d(meshes.add(Cylinder::new(14.0, 1.2))),
        MeshMaterial3d(assets.bridge_material.clone()),
        Transform::from_xyz(0.0, -0.8, 0.0),
        ChildOf(root),
    ));

    // 展示模型（默认装备方案：side 0 美制、side 1 俄制）。
    let units = [
        ("Tank", 0u8, -8.0, 0.0, 0.4),
        ("Ifv", 1u8, 8.0, 3.0, -0.7),
        ("HeavyTank", 0u8, 3.0, -8.0, 2.2),
        ("AaMgv", 1u8, -6.0, 8.0, -2.4),
    ];
    for (name, side, x, z, heading) in units {
        if !registry.contains(name) {
            continue;
        }
        let model = cache.get(registry, name, side, 2, true, side, cfg.model_detail, meshes);
        let parent = commands
            .spawn((
                Mesh3d(model.body.clone()),
                MeshMaterial3d(assets.vertex_material.clone()),
                Transform::from_xyz(x, 0.03, z)
                    .with_rotation(Quat::from_rotation_y(-heading))
                    .with_scale(Vec3::splat(1.15)),
                ChildOf(root),
            ))
            .id();
        if let Some(turret) = &model.turret {
            commands.spawn((
                Mesh3d(turret.clone()),
                MeshMaterial3d(assets.vertex_material.clone()),
                Transform::from_translation(model.turret_pivot),
                ChildOf(parent),
            ));
        }
    }
    // 零星树木/岩石剪影
    for (x, z, s) in [(-20.0, -12.0, 1.2), (20.0, -14.0, 1.0), (24.0, 9.0, 0.8)] {
        commands.spawn((
            Mesh3d(assets.tree_pine.clone()),
            MeshMaterial3d(assets.vertex_material.clone()),
            Transform::from_xyz(x, 0.0, z).with_scale(Vec3::splat(s)),
            ChildOf(root),
        ));
    }
}

pub fn animate_menu_camera(time: Res<Time>, mut q: Query<&mut Transform, With<MenuCamera>>) {
    let t = time.elapsed_secs() * 0.055;
    let r = 42.0;
    for mut tf in &mut q {
        tf.translation = Vec3::new(t.sin() * r, 24.0 + (t * 0.7).sin() * 2.0, t.cos() * r);
        tf.look_at(Vec3::new(0.0, 2.5, 0.0), Vec3::Y);
    }
}

pub fn cleanup(mut commands: Commands, roots: Query<Entity, With<MenuSceneRoot>>) {
    for entity in &roots {
        commands.entity(entity).despawn();
    }
}
