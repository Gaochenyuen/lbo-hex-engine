//! 战斗特效：曳光弹、炮弹抛物线、爆炸、烟幕、枪口火光、残骸与临时点光。
//!
//! 由 [`crate::view::EffectEvent`]（ViewFrame.effects）驱动；游戏侧负责
//! 判定与状态推进，引擎只播放画面。旧版的会话回调
//! （resolve_fire_impact / resolve_unit_state / ai_move_*）已剥离：
//! 伤害/击毁在弹着时由游戏通过下一帧视图表达。

use super::assets::WorldAssets;
use super::terrain::tile_center_y;
use super::units::{start_move, UnitVisual, Wreck};
use super::WorldRoot;
use crate::camera::{CameraFocus, CameraShake};
use crate::config::EngineConfig;
use crate::registry::{InfantryState, ModelCache, ModelRegistry, Motion, WeaponMode};
use crate::view::{EffectEvent, Hex, KilledView, MapView};
use crate::ViewFrame;
use bevy::prelude::*;
use std::collections::HashSet;

/// 视觉事件延迟队列。
#[derive(Resource, Default)]
pub struct VisualQueue {
    pub items: Vec<(f32, EffectEvent)>,
}

#[derive(Component)]
pub struct Tracer {
    thickness: f32,
    ttl: f32,
    max: f32,
}

#[derive(Component)]
pub struct Projectile {
    from: Vec3,
    to: Vec3,
    peak: f32,
    t: f32,
    dur: f32,
    fire: EffectEvent,
}

#[derive(Component)]
pub struct Explosion {
    t: f32,
    dur: f32,
    max_scale: f32,
}

#[derive(Component)]
pub struct SmokePuff {
    t: f32,
    dur: f32,
    vel: Vec3,
    max_scale: f32,
}

/// 战场烟幕格中的持续性烟雾团（跟随 `view.smoke` 的存在与剩余回合）。
#[derive(Component)]
pub struct CellSmoke {
    hex: Hex,
    slot: u8,
    base: Vec3,
    phase: f32,
    base_scale: f32,
}

/// 每个烟幕格叠加的烟团数量。多层大小不一的球体相互交叠形成连续烟云。
const CELL_SMOKE_PUFFS: u8 = 6;

/// 给每个烟团的形状/位置提供稳定但互不相同的伪随机扰动。
fn smoke_jitter(hex: Hex, slot: u8, salt: f32) -> f32 {
    let v = (hex.q as f32 * 12.9898 + hex.r as f32 * 78.233 + slot as f32 * 37.719 + salt * 19.19)
        .sin()
        * 43758.5453;
    v.fract().abs()
}

#[derive(Component)]
pub struct LightFade {
    t: f32,
    dur: f32,
    base: f32,
}

#[derive(Component)]
pub struct MuzzleFlash {
    ttl: f32,
}

pub struct FxPlugin;

impl Plugin for FxPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<VisualQueue>()
            .add_systems(Update, (collect_visuals, process_visuals, tick_fx).chain());
    }
}

/// 让 `view.smoke` 中的每个格子都拥有持续可见的 3D 烟团（零逐帧 HashMap 分配）。
#[allow(clippy::too_many_arguments)]
pub fn sync_smoke_field(
    mut commands: Commands,
    time: Res<Time>,
    frame: Option<Res<ViewFrame>>,
    root: Query<Entity, With<WorldRoot>>,
    assets: Res<WorldAssets>,
    terrain_cache: Res<super::terrain::TerrainCache>,
    mut puffs: Query<(Entity, &CellSmoke, &mut Transform, Option<&ViewVisibility>)>,
    mut last_reported: Local<usize>,
    mut last_spawn_key: Local<(u64, u64)>,
) {
    let _perf = crate::perf::span("world.fx.sync_smoke_field");
    let (Some(frame), Ok(root)) = (frame, root.single()) else {
        return;
    };
    let view = &frame.view;
    if view.smoke.is_empty() && puffs.is_empty() {
        return;
    }

    let now = time.elapsed_secs();
    let spawn_key = (view.revision, view.scene_revision);
    let check_spawns = *last_spawn_key != spawn_key || (puffs.is_empty() && !view.smoke.is_empty());
    let mut seen: HashSet<(Hex, u8)> = if check_spawns {
        HashSet::with_capacity(view.smoke.len() * CELL_SMOKE_PUFFS as usize)
    } else {
        HashSet::new()
    };

    for (entity, smoke, mut tf, view_vis) in &mut puffs {
        let Some(&turns) = view.smoke.get(&smoke.hex) else {
            commands.entity(entity).despawn();
            continue;
        };
        if check_spawns {
            seen.insert((smoke.hex, smoke.slot));
        }
        if !view_vis.is_none_or(|vv| vv.get()) {
            continue;
        }
        let wave = now * 0.55 + smoke.phase;
        let drift = Vec3::new(
            wave.cos() * 0.65,
            (wave * 0.7).sin() * 0.28,
            wave.sin() * 0.65,
        );
        tf.translation = smoke.base + drift;
        let fade = if turns >= 2 { 1.0 } else { 0.72 };
        let breathe = 1.0 + (wave * 1.4).sin() * 0.10;
        tf.scale = Vec3::splat((smoke.base_scale * breathe * fade).max(0.1));
    }

    if !check_spawns {
        return;
    }
    *last_spawn_key = spawn_key;

    let desired_total = view.smoke.len() * CELL_SMOKE_PUFFS as usize;
    if *last_reported != desired_total {
        *last_reported = desired_total;
        crate::perf::event_with("fx.smoke_field", || {
            serde_json::json!({
                "smoke_cells": view.smoke.len(),
                "smoke_puffs": desired_total,
                "entities_before_spawn": puffs.iter().count(),
            })
        });
    }

    let map = &view.map;
    let use_cache = terrain_cache.scene_revision == view.scene_revision && terrain_cache.cols > 0;
    for (&hex, &turns) in &view.smoke {
        for slot in 0..CELL_SMOKE_PUFFS {
            if seen.contains(&(hex, slot)) {
                continue;
            }
            let center = crate::hexmap::axial_to_world(hex);
            let r_angle = smoke_jitter(hex, slot, 1.0);
            let r_radius = smoke_jitter(hex, slot, 2.0);
            let r_height = smoke_jitter(hex, slot, 3.0);
            let r_scale = smoke_jitter(hex, slot, 4.0);
            let angle = slot as f32 * std::f32::consts::TAU / CELL_SMOKE_PUFFS as f32
                + r_angle * 1.15
                + hex.q as f32 * 0.31
                + hex.r as f32 * 0.47;
            let radius = if slot == 0 {
                r_radius * 0.6
            } else {
                1.4 + r_radius * 2.4
            };
            let ground_y = if use_cache {
                terrain_cache.tile_center_y(hex)
            } else {
                tile_center_y(map, hex)
            };
            let y = ground_y + 4.2 + r_height * 2.0 + if slot == 0 { 0.8 } else { 0.0 };
            let base = Vec3::new(
                center.x + angle.cos() * radius,
                y,
                center.y + angle.sin() * radius,
            );
            let base_scale = if slot == 0 {
                5.4 + r_scale * 1.6
            } else {
                2.8 + r_scale * 2.0
            };
            let phase = (hex.q as f32 * 0.71 + hex.r as f32 * 1.13 + slot as f32 * 1.7)
                .rem_euclid(std::f32::consts::TAU);
            let fade = if turns >= 2 { 1.0 } else { 0.78 };
            commands.spawn((
                Mesh3d(assets.smoke_mesh.clone()),
                MeshMaterial3d(assets.smoke_field.clone()),
                Transform::from_translation(base).with_scale(Vec3::splat(base_scale * fade)),
                bevy::pbr::NotShadowCaster,
                CellSmoke {
                    hex,
                    slot,
                    base,
                    phase,
                    base_scale,
                },
                ChildOf(root),
            ));
        }
    }
}

/// 收集本视图附带的特效事件（按 revision 去重）。
pub fn collect_visuals(
    frame: Option<Res<ViewFrame>>,
    mut queue: ResMut<VisualQueue>,
    mut last: Local<u64>,
) {
    let _perf = crate::perf::span("world.fx.collect_visuals");
    let Some(frame) = frame else { return };
    if frame.view.revision == *last {
        return;
    }
    *last = frame.view.revision;
    for ev in &frame.view.effects {
        let delay = match ev {
            EffectEvent::Fire { delay, .. }
            | EffectEvent::Move { delay, .. }
            | EffectEvent::Strike { delay, .. } => *delay,
            _ => 0.0,
        };
        queue.items.push((delay, ev.clone()));
    }
}

#[allow(clippy::too_many_arguments)]
pub fn process_visuals(
    mut commands: Commands,
    time: Res<Time>,
    mut queue: ResMut<VisualQueue>,
    frame: Option<Res<ViewFrame>>,
    root: Query<Entity, With<WorldRoot>>,
    assets: Res<WorldAssets>,
    mut meshes: ResMut<Assets<Mesh>>,
    registry: Res<ModelRegistry>,
    mut cache: ResMut<ModelCache>,
    cfg: Res<EngineConfig>,
    aircraft: Res<super::support::StrikeAircraft>,
    mut focus: EventWriter<CameraFocus>,
    jets: Query<(), With<super::support::Jet>>,
    mut units: Query<(
        Entity,
        &mut UnitVisual,
        &mut Transform,
        Option<&super::units::MoveAnim>,
    )>,
) {
    let _perf = crate::perf::span("world.fx.process_visuals");
    if queue.items.is_empty() {
        return;
    }
    let (Some(frame), Ok(root)) = (frame, root.single()) else {
        return;
    };
    let view = &frame.view;
    let dt = time.delta_secs();
    let air_in_play = !jets.is_empty();
    let mut due = Vec::new();
    let mut pending = Vec::new();
    for (mut delay, ev) in std::mem::take(&mut queue.items) {
        delay -= dt;
        let support = matches!(&ev, EffectEvent::Strike { .. });
        if delay > 0.0 || (air_in_play && support) {
            pending.push((delay.max(0.0), ev));
            continue;
        }
        due.push(ev);
    }
    queue.items = pending;
    if !due.is_empty() {
        crate::perf::event_with("fx.visuals_due", || {
            serde_json::json!({
                "due": due.len(),
                "pending": queue.items.len(),
                "units": units.iter().count(),
            })
        });
    }
    for ev in due {
        match ev {
            EffectEvent::Move {
                side,
                label,
                path,
                air,
                ..
            } => {
                if let Some((e, mut vis, mut tf, _anim)) = units
                    .iter_mut()
                    .find(|(_, v, _, _)| v.side == side && v.label == label)
                {
                    start_move(e, &mut vis, &mut tf, &view.map, &path, air, &mut commands);
                }
            }
            EffectEvent::Fire { .. } => {
                let (from, to, side, label, missile, aa) = match &ev {
                    EffectEvent::Fire {
                        from, to, side, label, missile, aa, ..
                    } => (*from, *to, *side, label.clone(), *missile, *aa),
                    _ => unreachable!(),
                };
                let mut muzzle = None;
                // 攻击方朝向目标
                if let Some((entity, mut vis, mut tf, _)) = units
                    .iter_mut()
                    .find(|(_, v, _, _)| v.side == side && v.label == label)
                {
                    let a = crate::hexmap::axial_to_world(from);
                    let b = crate::hexmap::axial_to_world(to);
                    let aim = (b.y - a.y).atan2(b.x - a.x);
                    if vis.foot {
                        vis.target_heading = aim;
                        vis.heading = aim;
                        tf.rotation = Quat::from_rotation_y(-aim);
                        vis.fire_pose_remaining = 0.48;
                        vis.fire_mode = WeaponMode::selected(missile, aa);
                        let state = InfantryState {
                            motion: Motion::Aim,
                            mode: vis.fire_mode,
                            coarse: false,
                            far: vis.infantry.far,
                        };
                        let model = cache.get_lod(
                            &registry,
                            &vis.model,
                            vis.side,
                            vis.hp,
                            vis.deployed,
                            vis.faction,
                            vis.detail,
                            vis.near,
                            state,
                            &vis.squad_weapon,
                            &mut meshes,
                        );
                        muzzle = model.muzzle.map(|socket| tf.transform_point(socket));
                        commands.entity(entity).insert(Mesh3d(model.body));
                        vis.infantry = state;
                    }
                    vis.target_turret = aim;
                }
                spawn_fire(&mut commands, root, &assets, muzzle, &view.map, &ev);
            }
            EffectEvent::Blast { hex, big } => {
                let c = crate::hexmap::axial_to_world(hex);
                let y = tile_center_y(&view.map, hex) + 1.4;
                spawn_explosion(
                    &mut commands,
                    root,
                    &assets,
                    &mut meshes,
                    Vec3::new(c.x, y, c.y),
                    if big { 4.5 } else { 2.2 },
                );
            }
            EffectEvent::Smoke { hex } => {
                let c = crate::hexmap::axial_to_world(hex);
                let y = tile_center_y(&view.map, hex) + 1.5;
                spawn_smoke_cloud(&mut commands, root, &assets, Vec3::new(c.x, y, c.y), 26);
            }
            EffectEvent::Strike {
                hex,
                style,
                side,
                blast,
                targets,
                killed_units,
                aa_shots,
                aircraft_lost,
                ..
            } => {
                let spec = super::support::StrikeSpec {
                    side,
                    style,
                    center: hex,
                    blast,
                    targets,
                    killed_units,
                    aa_shots,
                    aircraft_lost,
                };
                super::support::spawn_strike(
                    &mut commands,
                    root,
                    &assets,
                    &aircraft,
                    &cfg,
                    view,
                    &spec,
                    &mut focus,
                );
            }
            EffectEvent::Custom { .. } => {
                // TODO(stage2): 游戏自定义特效钩子。
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn spawn_fire(
    commands: &mut Commands,
    root: Entity,
    assets: &WorldAssets,
    muzzle: Option<Vec3>,
    map: &MapView,
    ev: &EffectEvent,
) {
    let EffectEvent::Fire {
        from,
        to,
        area,
        smoke_shell,
        missile,
        aa,
        ..
    } = ev
    else {
        return;
    };
    let from = muzzle.unwrap_or_else(|| {
        let c = crate::hexmap::axial_to_world(*from);
        Vec3::new(c.x, tile_center_y(map, *from) + 2.4, c.y)
    });
    let target = {
        let c = crate::hexmap::axial_to_world(*to);
        Vec3::new(c.x, tile_center_y(map, *to) + 1.2, c.y)
    };
    spawn_muzzle_flash(commands, root, assets, from, 0.9);

    if *area || *missile || *aa || *smoke_shell {
        // 抛物/直射炮弹
        let dist = from.distance(target);
        let peak = if *area { (dist * 0.22).max(6.0) } else { 0.5 };
        let dur = if *area { 0.55 } else { 0.20 };
        commands.spawn((
            Mesh3d(assets.shell_mesh.clone()),
            MeshMaterial3d(assets.shell.clone()),
            Transform::from_translation(from),
            Projectile {
                from,
                to: target,
                peak,
                t: 0.0,
                dur,
                fire: ev.clone(),
            },
            ChildOf(root),
        ));
    } else {
        spawn_tracer(commands, root, assets, from, target);
        // 轻武器：短延迟后小爆炸/命中效果
        commands.spawn((
            Mesh3d(assets.shell_mesh.clone()),
            MeshMaterial3d(assets.shell.clone()),
            Transform::from_translation(from),
            Projectile {
                from,
                to: target,
                peak: 0.2,
                t: 0.0,
                dur: 0.12,
                fire: ev.clone(),
            },
            ChildOf(root),
        ));
    }
    if *smoke_shell {
        spawn_smoke_cloud(commands, root, assets, target, 26);
    }
}

pub(super) fn spawn_tracer(
    commands: &mut Commands,
    root: Entity,
    assets: &WorldAssets,
    from: Vec3,
    to: Vec3,
) {
    spawn_tracer_thick(commands, root, assets, from, to, 1.0);
}

pub(super) fn spawn_muzzle_flash(
    commands: &mut Commands,
    root: Entity,
    assets: &WorldAssets,
    from: Vec3,
    radius: f32,
) {
    commands.spawn((
        Mesh3d(assets.explosion_mesh.clone()),
        MeshMaterial3d(assets.flash.clone()),
        Transform::from_translation(from).with_scale(Vec3::splat(radius)),
        MuzzleFlash { ttl: 0.09 },
        ChildOf(root),
    ));
}

/// 粗细可调的曳光：`thickness` 是相对普通曳光的倍数（空中支援的扫射用更粗的）。
#[allow(clippy::too_many_arguments)]
pub(super) fn spawn_tracer_thick(
    commands: &mut Commands,
    root: Entity,
    assets: &WorldAssets,
    from: Vec3,
    to: Vec3,
    thickness: f32,
) {
    let d = to - from;
    let len = d.length().max(0.1);
    let dir = d.normalize_or_zero();
    let rot = Quat::from_rotation_arc(Vec3::X, dir);
    commands.spawn((
        Mesh3d(assets.tracer_mesh.clone()),
        MeshMaterial3d(assets.tracer.clone()),
        Transform::from_translation((from + to) * 0.5)
            .with_rotation(rot)
            .with_scale(Vec3::new(len, thickness, thickness)),
        Tracer {
            thickness,
            ttl: 0.10,
            max: 0.10,
        },
        ChildOf(root),
    ));
}

#[allow(clippy::too_many_arguments)]
fn spawn_impact(
    commands: &mut Commands,
    root: Entity,
    assets: &WorldAssets,
    meshes: &mut Assets<Mesh>,
    registry: &ModelRegistry,
    cache: &mut ModelCache,
    cfg: &EngineConfig,
    map: &MapView,
    ev: &EffectEvent,
) {
    let EffectEvent::Fire {
        to,
        area,
        smoke_shell,
        blast,
        killed_units,
        ..
    } = ev
    else {
        return;
    };
    if *smoke_shell {
        let c = crate::hexmap::axial_to_world(*to);
        let y = tile_center_y(map, *to) + 1.5;
        spawn_smoke_cloud(commands, root, assets, Vec3::new(c.x, y, c.y), 30);
        return;
    }
    let mut hexes = vec![*to];
    for h in blast {
        if *h != *to {
            hexes.push(*h);
        }
    }
    for h in &hexes {
        let c = crate::hexmap::axial_to_world(*h);
        let y = tile_center_y(map, *h) + 1.4;
        spawn_explosion(
            commands,
            root,
            assets,
            meshes,
            Vec3::new(c.x, y, c.y),
            if *area { 4.5 } else { 2.2 },
        );
    }
    // 残骸与浓烟
    spawn_wrecks(commands, root, assets, meshes, registry, cache, cfg, map, killed_units);
}

/// 被击毁的单位换成残骸并冒出浓烟（直射/间瞄/战术支援共用）。
#[allow(clippy::too_many_arguments)]
pub(super) fn spawn_wrecks(
    commands: &mut Commands,
    root: Entity,
    assets: &WorldAssets,
    meshes: &mut Assets<Mesh>,
    registry: &ModelRegistry,
    cache: &mut ModelCache,
    cfg: &EngineConfig,
    map: &MapView,
    killed: &[KilledView],
) {
    for k in killed {
        let c = crate::hexmap::axial_to_world(k.hex);
        let y = tile_center_y(map, k.hex);
        let mesh = cache
            .get_lod(
                registry,
                &k.model,
                k.side,
                2,
                true,
                k.faction,
                cfg.model_detail,
                false,
                Default::default(),
                "",
                meshes,
            )
            .body;
        let wreck_scale = 0.98 * cfg.model_scale(k.air, k.foot);
        commands.spawn((
            Mesh3d(mesh),
            MeshMaterial3d(assets.wreck.clone()),
            Transform::from_translation(Vec3::new(c.x, y + 0.02, c.y))
                .with_scale(Vec3::splat(wreck_scale)),
            Wreck { ttl: 22.0 },
            ChildOf(root),
        ));
        spawn_smoke_cloud(commands, root, assets, Vec3::new(c.x, y + 2.0, c.y), 14);
    }
}

pub(super) fn spawn_explosion(
    commands: &mut Commands,
    root: Entity,
    assets: &WorldAssets,
    meshes: &mut Assets<Mesh>,
    pos: Vec3,
    max_scale: f32,
) {
    spawn_explosion_with_light(commands, root, assets, meshes, pos, max_scale, true);
}

/// 一次爆炸火球；`light` 为 false 时不生成临时点光（密集齐射时控制光源数量）。
#[allow(clippy::too_many_arguments)]
pub(super) fn spawn_explosion_with_light(
    commands: &mut Commands,
    root: Entity,
    assets: &WorldAssets,
    meshes: &mut Assets<Mesh>,
    pos: Vec3,
    max_scale: f32,
    light: bool,
) {
    commands.spawn((
        Mesh3d(assets.explosion_mesh.clone()),
        MeshMaterial3d(assets.explosion.clone()),
        Transform::from_translation(pos).with_scale(Vec3::splat(0.2)),
        Explosion {
            t: 0.0,
            dur: 0.55,
            max_scale,
        },
        ChildOf(root),
    ));
    // 临时点光：短促照亮周围。
    if !light {
        return;
    }
    commands.spawn((
        PointLight {
            color: Color::srgb(1.0, 0.55, 0.2),
            intensity: 900_000.0,
            range: 34.0,
            shadows_enabled: false,
            ..default()
        },
        Transform::from_translation(pos + Vec3::Y * 2.0),
        LightFade {
            t: 0.0,
            dur: 0.35,
            base: 900_000.0,
        },
        ChildOf(root),
    ));
    let _ = meshes;
}

pub(super) fn spawn_smoke_cloud(
    commands: &mut Commands,
    root: Entity,
    assets: &WorldAssets,
    center: Vec3,
    count: usize,
) {
    for i in 0..count {
        let a = i as f32 * 2.399963;
        let r = 0.6 + (i as f32 * 0.37) % 2.8;
        let off = Vec3::new(a.cos() * r, (i % 5) as f32 * 0.45, a.sin() * r);
        let scale = 0.9 + (i % 4) as f32 * 0.4;
        commands.spawn((
            Mesh3d(assets.smoke_mesh.clone()),
            MeshMaterial3d(assets.smoke.clone()),
            Transform::from_translation(center + off).with_scale(Vec3::splat(0.2)),
            bevy::pbr::NotShadowCaster,
            SmokePuff {
                t: 0.0,
                dur: 1.6 + (i % 5) as f32 * 0.25,
                vel: Vec3::new(off.x * 0.15, 0.5 + (i % 3) as f32 * 0.2, off.z * 0.15),
                max_scale: scale,
            },
            ChildOf(root),
        ));
    }
}

#[allow(clippy::too_many_arguments)]
pub fn tick_fx(
    mut commands: Commands,
    time: Res<Time>,
    frame: Option<Res<ViewFrame>>,
    assets: Res<WorldAssets>,
    mut meshes: ResMut<Assets<Mesh>>,
    registry: Res<ModelRegistry>,
    mut cache: ResMut<ModelCache>,
    cfg: Res<EngineConfig>,
    mut shake: EventWriter<CameraShake>,
    root: Query<Entity, With<WorldRoot>>,
    mut q: Query<
        (
            Entity,
            &mut Transform,
            Option<&mut Tracer>,
            Option<&mut Projectile>,
            Option<&mut Explosion>,
            Option<&mut SmokePuff>,
            Option<&mut LightFade>,
            Option<&mut PointLight>,
            Option<&mut MuzzleFlash>,
        ),
        Or<(
            With<Tracer>,
            With<Projectile>,
            With<Explosion>,
            With<SmokePuff>,
            With<LightFade>,
            With<MuzzleFlash>,
        )>,
    >,
) {
    let _perf = crate::perf::span("world.fx.tick_fx");
    let dt = time.delta_secs();
    let mut impacts = Vec::new();
    for (e, mut tf, tracer, projectile, explosion, smoke, light, point_light, flash) in &mut q {
        if let Some(mut tr) = tracer {
            tr.ttl -= dt;
            let k = (tr.ttl / tr.max).clamp(0.0, 1.0);
            tf.scale.y = tr.thickness * k.max(0.05);
            tf.scale.z = tf.scale.y;
            if tr.ttl <= 0.0 {
                commands.entity(e).despawn();
            }
            continue;
        }
        if let Some(mut p) = projectile {
            p.t += dt;
            let k = (p.t / p.dur).clamp(0.0, 1.0);
            let mut pos = p.from.lerp(p.to, k);
            pos.y += (std::f32::consts::PI * k).sin() * p.peak;
            tf.translation = pos;
            if k >= 1.0 {
                impacts.push(p.fire.clone());
                commands.entity(e).despawn();
            }
            continue;
        }
        if let Some(mut ex) = explosion {
            ex.t += dt;
            let k = (ex.t / ex.dur).clamp(0.0, 1.0);
            let s = (k * 1.7).min(1.0) * ex.max_scale * (1.0 - k * 0.35);
            tf.scale = Vec3::splat(s.max(0.05));
            if k >= 1.0 {
                commands.entity(e).despawn();
            }
            continue;
        }
        if let Some(mut sp) = smoke {
            sp.t += dt;
            let k = (sp.t / sp.dur).clamp(0.0, 1.0);
            tf.translation += sp.vel * dt;
            let s = (0.2 + k * sp.max_scale * 1.8).max(0.1);
            tf.scale = Vec3::splat(s);
            if k >= 1.0 {
                commands.entity(e).despawn();
            }
            continue;
        }
        if let Some(mut lf) = light {
            lf.t += dt;
            let k = (lf.t / lf.dur).clamp(0.0, 1.0);
            if let Some(mut pl) = point_light {
                pl.intensity = lf.base * (1.0 - k).powf(1.7);
            }
            if k >= 1.0 {
                commands.entity(e).despawn();
            }
            continue;
        }
        if let Some(mut f) = flash {
            f.ttl -= dt;
            if f.ttl <= 0.0 {
                commands.entity(e).despawn();
            }
        }
    }
    let (Some(frame), Ok(root)) = (frame, root.single()) else {
        return;
    };
    for fire in impacts {
        // 弹着点才是“击毁/掉血”真正发生在画面上的时刻；
        // 状态推进由游戏侧在下一帧视图表达。
        let (killed, area, smoke_shell) = match &fire {
            EffectEvent::Fire {
                killed,
                area,
                smoke_shell,
                ..
            } => (*killed, *area, *smoke_shell),
            _ => (false, false, false),
        };
        if killed || (area && !smoke_shell) {
            shake.write(CameraShake { strength: 0.35 });
        }
        spawn_impact(
            &mut commands,
            root,
            &assets,
            &mut meshes,
            &registry,
            &mut cache,
            &cfg,
            &frame.view.map,
            &fire,
        );
    }
}