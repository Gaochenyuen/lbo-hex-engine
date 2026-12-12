//! 单位视图：WorldView → 3D 实体，移动补间、朝向、炮塔/旋翼、悬浮与残骸。
//!
//! 旧版的 AI 播放会话逻辑（pending spawn/death、ai_display_hp 等）已移除：
//! 游戏侧通过连续下发 WorldView + 特效事件驱动播放；引擎只对视图做差分。
//! 位置变化且无进行中补间时，自动从旧格补间到新格。

use super::assets::WorldAssets;
use super::terrain::{tile_center_y, TerrainCache};
use super::WorldRoot;
use crate::config::{EngineConfig, ModelDetail};
use crate::hexmap;
use crate::material::NightLitMaterial;
use crate::registry::{InfantryState, ModelCache, ModelRegistry, Motion, RotorAxis, WeaponMode};
use crate::view::{Hex, MapView, UnitView};
use crate::ViewFrame;
use bevy::prelude::*;
use std::collections::{HashMap, HashSet};

/// 镜头到载具单位的距离低于该值时使用近景模型；高于退出阈值后回到远景模型。
/// 两个阈值之间留出回差，避免缩放时反复重建网格。
const NEAR_LOD_ENTER: f32 = 110.0;
const NEAR_LOD_EXIT: f32 = 138.0;
/// 徒步步兵体型远小于载具（单人 1.7m，12 人满编高模超 10 万三角形），
/// 在常规战术距（80~110m）仅占十余像素，拉近到 65m 内再切精细雕塑可省 4× 几何开销。
const INFANTRY_NEAR_LOD_ENTER: f32 = 65.0;
const INFANTRY_NEAR_LOD_EXIT: f32 = 80.0;
/// 远距步兵（>= 135m，单兵不足 ~14×5 像素）切换为超轻量风格化士兵（~48 面/人），
/// 相对 2,403 面/人的 `lod_` 雕塑再降 ~50× 三角形，彻底消除大地图远景步兵几何过载。
const INFANTRY_FAR_LOD_ENTER: f32 = 135.0;
const INFANTRY_FAR_LOD_EXIT: f32 = 112.0;

#[inline]
fn lod_is_near(foot: bool, was_near: bool, distance: f32, thermal_scale: f32) -> bool {
    let scale = if foot {
        thermal_scale.clamp(0.55, 1.0)
    } else {
        1.0
    };
    let (enter, exit) = if foot {
        (INFANTRY_NEAR_LOD_ENTER * scale, INFANTRY_NEAR_LOD_EXIT * scale)
    } else {
        (NEAR_LOD_ENTER, NEAR_LOD_EXIT)
    };
    if was_near {
        distance < exit
    } else {
        distance < enter
    }
}

#[inline]
fn lod_infantry_far(was_far: bool, distance: f32, thermal_scale: f32) -> bool {
    let scale = thermal_scale.clamp(0.55, 1.0);
    let enter = INFANTRY_FAR_LOD_ENTER * scale;
    let exit = INFANTRY_FAR_LOD_EXIT * scale;
    if was_far {
        distance >= exit
    } else {
        distance >= enter
    }
}

#[derive(Clone, Copy)]
enum UnitMat<'a> {
    Std(&'a Handle<StandardMaterial>),
    NightFast(&'a Handle<NightLitMaterial>),
}

#[inline]
fn select_unit_mat<'a>(
    assets: &'a WorldAssets,
    detail: ModelDetail,
    night: bool,
    shadows: bool,
) -> UnitMat<'a> {
    if night && !shadows {
        UnitMat::NightFast(assets.unit_night_fast_for(detail))
    } else {
        UnitMat::Std(assets.unit_material_for(detail, night))
    }
}

#[inline]
fn apply_unit_mat(commands: &mut Commands, entity: Entity, mat: UnitMat<'_>) {
    match mat {
        UnitMat::Std(h) => {
            commands
                .entity(entity)
                .remove::<MeshMaterial3d<NightLitMaterial>>()
                .insert(MeshMaterial3d(h.clone()));
        }
        UnitMat::NightFast(h) => {
            commands
                .entity(entity)
                .remove::<MeshMaterial3d<StandardMaterial>>()
                .insert(MeshMaterial3d(h.clone()));
        }
    }
}

/// 单位视图组件（父实体自身就是车体网格）。
#[derive(Component)]
pub struct UnitVisual {
    pub side: u8,
    pub label: String,
    pub model: String,
    pub air: bool,
    pub logical: Hex,
    pub heading: f32,
    pub target_heading: f32,
    pub turret_heading: f32,
    pub target_turret: f32,
    pub bob_phase: f32,
    pub spawn_t: f32,
    /// 当前模型对应的状态（变化时重建几何）。
    pub hp: i32,
    pub max_hp: i32,
    pub deployed: bool,
    pub(super) infantry: InfantryState,
    pub fire_pose_remaining: f32,
    pub fire_mode: WeaponMode,
    pub faction: u8,
    /// 当前兵模档位（变化时重建几何/材质）。
    pub detail: ModelDetail,
    /// 是否使用近景 LOD（仅优化档生效）。
    pub near: bool,
    pub foot: bool,
    /// 含 `UNIT_SCALE` 的模型总高，用于把兵牌放到车顶之上。
    pub height: f32,
    /// 空中悬浮高度（米）。
    pub hover: f32,
    /// 炮塔子实体（无炮塔单位为空）。
    pub turret: Option<Entity>,
    /// 当前是否应在画面上显示（游戏侧迷雾解析后下发）。
    pub visible: bool,
    /// 3D 兵模是否显示（兵牌与锚点不受影响）：楼房内步兵隐藏兵模。
    pub model_visible: bool,
    /// 是否位于屋顶（决定兵模与兵牌的抬升高度）。
    pub rooftop: bool,
    /// 步兵班支援武器外观键。
    pub squad_weapon: String,
    /// 模型模板版本号（预制模板加载/释放时重建）。
    pub template_version: u64,
    /// 当前是否绑定轻量黑夜材质（`night && !shadows`）。
    pub night_fast: bool,
}

/// 炮塔枢轴标记：子实体局部原点 = 座圈中心。
#[derive(Component)]
pub struct TurretPivot;

/// 路径移动补间。
#[derive(Component)]
pub struct MoveAnim {
    pub points: Vec<Vec3>,
    pub t: f32,
    pub dur: f32,
}

/// 旋翼（子实体）。
#[derive(Component)]
pub struct Rotor {
    pub speed: f32,
    pub phase: f32,
    pub axis: RotorAxis,
}

/// 残骸（临时）。
#[derive(Component)]
pub struct Wreck {
    pub ttl: f32,
}

#[derive(Default)]
pub struct UnitSyncState {
    revision: u64,
    scene_revision: u64,
    detail: Option<ModelDetail>,
    shadows: bool,
    night: bool,
    template_version: u64,
    last_lod_cam: Option<Vec3>,
    last_lod_scale: f32,
    had_foot_pose_anim: bool,
    initialized: bool,
}

/// 单位视图同步：增删改（对 ViewFrame 差分；静态帧零分配/零脏写入）。
#[allow(clippy::too_many_arguments)]
pub fn sync_units(
    mut commands: Commands,
    frame: Option<Res<ViewFrame>>,
    cfg: Res<EngineConfig>,
    root: Query<Entity, With<WorldRoot>>,
    terrain_cache: Res<TerrainCache>,
    mut meshes: ResMut<Assets<Mesh>>,
    assets: Res<WorldAssets>,
    registry: Res<ModelRegistry>,
    mut model_cache: ResMut<ModelCache>,
    camera: Query<&GlobalTransform, With<crate::camera::MainCamera>>,
    thermal: Option<Res<crate::app::ThermalGovernor>>,
    mut visuals: Query<(Entity, &mut UnitVisual, &mut Transform, Option<&MoveAnim>)>,
    mut state: Local<UnitSyncState>,
) {
    let _perf = crate::perf::span("world.units.sync_units");
    let Some(frame) = frame else {
        return;
    };
    let Ok(root) = root.single() else {
        return;
    };
    let view = &frame.view;
    let camera_pos = camera.single().ok().map(|t| t.translation());
    let thermal_scale = thermal.map(|t| t.lod_scale).unwrap_or(1.0);
    let detail = cfg.model_detail;
    let template_version = model_cache.templates_version();
    let use_cache = terrain_cache.scene_revision == view.scene_revision && terrain_cache.cols > 0;

    let same_frame = state.initialized
        && state.revision == view.revision
        && state.scene_revision == view.scene_revision
        && state.detail == Some(detail)
        && state.shadows == cfg.shadows
        && state.night == view.map.night
        && state.template_version == template_version
        && !state.had_foot_pose_anim
        && (view.units.is_empty() && view.air_units.is_empty() || !visuals.is_empty());

    if same_frame {
        // 检查是否有步兵正在播放移动/开火姿态（需要逐帧切换步态模型）。
        let any_foot_anim = visuals
            .iter()
            .any(|(_, v, _, anim)| v.foot && (anim.is_some() || v.fire_pose_remaining > 0.0));
        if !any_foot_anim {
            // 高模档不切换距离 LOD，静态帧直接返回（零开销）；优化/低模档支持步兵远距 LOD。
            let lod_active = detail != ModelDetail::High && crate::config::far_lod_enabled();
            if !lod_active {
                return;
            }
            // 优化/低模档仅当相机移动超过 2 米或温控 LOD 缩放变化时做一次轻量级距离检查；
            // 区分「已缓存模板/远距程序化切换」（极低开销，每帧最多 8 个）与「未缓存高模现拼」（每帧最多 1 个），
            // 避免快速拉近镜头时在同一帧内构建多个 12 人步兵高模造成 >16.67ms 卡顿尖峰。
            const MAX_CACHED_LOD_SWAPS: usize = 8;
            const MAX_UNCACHED_LOD_BUILDS: usize = 1;
            let cam_moved = match (camera_pos, state.last_lod_cam) {
                (Some(a), Some(b)) => a.distance_squared(b) > 4.0,
                (None, None) => false,
                _ => true,
            };
            let scale_changed = (thermal_scale - state.last_lod_scale).abs() > 0.03;
            if !cam_moved && !scale_changed {
                return;
            }
            let material = select_unit_mat(&assets, detail, view.map.night, cfg.shadows);
            let mut cached_swaps = 0usize;
            let mut uncached_builds = 0usize;
            let mut budget_hit = false;
            for (e, mut vis, tf, _) in &mut visuals {
                let v = vis.as_ref();
                if detail == ModelDetail::Low && !v.foot {
                    continue;
                }
                if !model_cache.has_lod(&v.model, v.faction, &registry) {
                    continue;
                }
                let distance = camera_pos
                    .map(|c| c.distance(tf.as_ref().translation))
                    .unwrap_or(f32::INFINITY);
                let near = if detail.is_optimized() {
                    lod_is_near(v.foot, v.near, distance, thermal_scale)
                } else {
                    false
                };
                let far = v.foot && !near && lod_infantry_far(v.infantry.far, distance, thermal_scale);
                if near != v.near || far != v.infantry.far {
                    let mut next_infantry = v.infantry;
                    next_infantry.far = far;
                    let is_fast = far
                        || model_cache.is_lod_cached(
                            &registry,
                            &v.model,
                            v.side,
                            v.hp,
                            v.deployed,
                            v.faction,
                            detail,
                            near,
                            next_infantry,
                        );
                    if is_fast {
                        if cached_swaps >= MAX_CACHED_LOD_SWAPS {
                            budget_hit = true;
                            continue;
                        }
                        cached_swaps += 1;
                    } else {
                        if uncached_builds >= MAX_UNCACHED_LOD_BUILDS {
                            budget_hit = true;
                            continue;
                        }
                        uncached_builds += 1;
                    }
                    let model_name = v.model.clone();
                    let side = v.side;
                    let hp = v.hp;
                    let deployed = v.deployed;
                    let faction = v.faction;
                    let squad_weapon = v.squad_weapon.clone();
                    let model = model_cache.get_lod(
                        &registry,
                        &model_name,
                        side,
                        hp,
                        deployed,
                        faction,
                        detail,
                        near,
                        next_infantry,
                        &squad_weapon,
                        &mut meshes,
                    );
                    commands.entity(e).despawn_related::<Children>();
                    commands.entity(e).insert(Mesh3d(model.body.clone()));
                    apply_unit_mat(&mut commands, e, material);
                    let turret = spawn_model_children(&mut commands, e, &model, &assets, material);
                    let vm = vis.as_mut();
                    vm.near = near;
                    vm.infantry = next_infantry;
                    vm.foot = model.foot;
                    vm.height = model.height;
                    vm.turret = turret;
                }
            }
            if !budget_hit {
                state.last_lod_cam = camera_pos;
                state.last_lod_scale = thermal_scale;
            }
            return;
        }
    }

    let mut seen: HashSet<(u8, String)> = HashSet::with_capacity(view.units.len() + view.air_units.len());
    let mut existing: HashMap<(u8, String), Entity> = visuals
        .iter()
        .map(|(e, v, _, _)| ((v.side, v.label.clone()), e))
        .collect();

    // 地面层 + 空中层
    for (u, air) in view
        .units
        .values()
        .map(|u| (u, false))
        .chain(view.air_units.values().map(|u| (u, true)))
    {
        seen.insert((u.side, u.label.clone()));
        update_or_spawn(
            &mut commands,
            root,
            &mut existing,
            &mut visuals,
            &mut meshes,
            &assets,
            &registry,
            &mut model_cache,
            &cfg,
            &view.map,
            use_cache.then_some(&*terrain_cache),
            camera_pos,
            thermal_scale,
            u,
            air,
        );
    }
    // 消失的单位直接移除（旧版“待弹着点再消失”的播放延迟由游戏侧
    // 通过连续视图表达：单位保留在视图里直到游戏想让它消失）。
    for (e, v, _, _) in &visuals {
        if !seen.contains(&(v.side, v.label.clone())) {
            commands.entity(e).despawn();
        }
    }

    state.revision = view.revision;
    state.scene_revision = view.scene_revision;
    state.detail = Some(detail);
    state.shadows = cfg.shadows;
    state.night = view.map.night;
    state.template_version = template_version;
    state.last_lod_cam = camera_pos;
    state.last_lod_scale = thermal_scale;
    state.had_foot_pose_anim = visuals
        .iter()
        .any(|(_, v, _, anim)| v.foot && (anim.is_some() || v.fire_pose_remaining > 0.0));
    state.initialized = true;
}

/// 生成炮塔 / 旋翼子实体。返回炮塔实体。
fn spawn_model_children(
    commands: &mut Commands,
    parent: Entity,
    model: &crate::registry::UnitModel,
    assets: &WorldAssets,
    material: UnitMat<'_>,
) -> Option<Entity> {
    let mut turret_entity = None;
    if let Some(turret) = &model.turret {
        let e = commands
            .spawn((
                Mesh3d(turret.clone()),
                Transform::from_translation(model.turret_pivot),
                TurretPivot,
                ChildOf(parent),
            ))
            .id();
        apply_unit_mat(commands, e, material);
        turret_entity = Some(e);
    }
    for rotor in &model.rotors {
        let base = match rotor.axis {
            RotorAxis::Z => Quat::from_rotation_z(std::f32::consts::FRAC_PI_2),
            RotorAxis::X => Quat::from_rotation_x(std::f32::consts::FRAC_PI_2),
            RotorAxis::Y => Quat::IDENTITY,
        };
        let e = commands
            .spawn((
                Mesh3d(rotor.blades.clone()),
                Transform::from_translation(rotor.offset)
                    .with_rotation(base * Quat::from_rotation_y(rotor.phase)),
                Rotor {
                    speed: rotor.speed,
                    phase: rotor.phase,
                    axis: rotor.axis,
                },
                ChildOf(parent),
            ))
            .id();
        apply_unit_mat(commands, e, material);
        if let Some(disc) = &rotor.disc {
            commands.spawn((
                Mesh3d(disc.clone()),
                MeshMaterial3d(assets.rotor_disc.clone()),
                Transform::default(),
                bevy::pbr::NotShadowCaster,
                ChildOf(e),
            ));
        }
    }
    turret_entity
}

#[allow(clippy::too_many_arguments)]
fn update_or_spawn(
    commands: &mut Commands,
    root: Entity,
    existing: &mut HashMap<(u8, String), Entity>,
    visuals: &mut Query<(Entity, &mut UnitVisual, &mut Transform, Option<&MoveAnim>)>,
    meshes: &mut Assets<Mesh>,
    assets: &WorldAssets,
    registry: &ModelRegistry,
    cache: &mut ModelCache,
    cfg: &EngineConfig,
    map: &MapView,
    terrain_cache: Option<&TerrainCache>,
    camera_pos: Option<Vec3>,
    thermal_scale: f32,
    u: &UnitView,
    air: bool,
) {
    let key = (u.side, u.label.clone());
    let faction = u.faction;
    let detail = cfg.model_detail;
    let resting = if u.foot {
        InfantryState {
            coarse: false,
            far: false,
            mode: WeaponMode::selected(u.missile_mode, u.aa_mode),
            motion: if u.suppressed {
                Motion::Cover
            } else if u.rooftop {
                Motion::Rooftop
            } else {
                Motion::Ready
            },
        }
    } else {
        InfantryState::default()
    };
    let logical_pos = u.pos;
    // 楼房内的步兵不渲染士兵形象（兵牌仍按锚点正常显示）。
    let is_building = terrain_cache
        .map(|c| c.is_building(u.pos))
        .unwrap_or_else(|| map.buildings.contains(&u.pos));
    let inside_building = !air && u.foot && !u.rooftop && is_building;
    let show = u.visible;
    let show_model = show && !inside_building;
    let pos = unit_position_at_cached(map, terrain_cache, u, logical_pos, air, 0.0);
    let distance = camera_pos.map(|c| c.distance(pos)).unwrap_or(f32::INFINITY);
    let has_lod = detail.is_optimized()
        && crate::config::far_lod_enabled()
        && cache.has_lod(&u.model, faction, registry);
    // 白天保持 unlit（原版/低模双面、优化档背面剔除）；
    // 黑夜无阴影时使用超轻量 `NightLitMaterial` 替代通用 PBR，有阴影时保留 PBR。
    let night_fast = map.night && !cfg.shadows;
    let material = select_unit_mat(assets, detail, map.night, cfg.shadows);
    let template_version = cache.templates_version();
    if let Some(e) = existing.get(&key).copied() {
        if let Ok((_, mut vis, mut tf, anim)) = visuals.get_mut(e) {
            let v = vis.as_ref();
            let model_vis_changed = v.model_visible != show_model;
            // 带回差的距离 LOD：拉近到 ENTER 以内切近景，拉远到 EXIT 以外切远景。
            let near = if has_lod {
                lod_is_near(u.foot, v.near, distance, thermal_scale)
            } else {
                detail != ModelDetail::Low
            };
            let foot_far_allowed =
                u.foot && detail != ModelDetail::High && crate::config::far_lod_enabled();
            let mut infantry = resting;
            if u.foot {
                infantry.far = foot_far_allowed
                    && !near
                    && lod_infantry_far(v.infantry.far, distance, thermal_scale);
                if let Some(movement) = anim {
                    infantry.motion = if (movement.t * 7.) as u32 % 2 == 0 {
                        Motion::StepLeft
                    } else {
                        Motion::StepRight
                    };
                } else if v.fire_pose_remaining > 0. {
                    infantry.motion = Motion::Aim;
                    infantry.mode = v.fire_mode;
                }
            }
            let needs_model = v.infantry != infantry
                || v.model != u.model
                || v.hp != u.hp
                || v.deployed != u.deployed
                || v.faction != faction
                || v.detail != detail
                || v.near != near
                || v.squad_weapon != u.squad_weapon
                || v.template_version != template_version
                || v.night_fast != night_fast;
            let old_logical = v.logical;
            let max_hp = u.max_hp.max(1);
            let meta_changed = model_vis_changed
                || v.logical != logical_pos
                || v.model != u.model
                || v.air != air
                || v.rooftop != u.rooftop
                || v.near != near
                || v.visible != show
                || v.max_hp != max_hp
                || (v.hover - u.hover).abs() > 1e-6
                || v.squad_weapon != u.squad_weapon;
            if model_vis_changed {
                commands.entity(e).insert(if show_model {
                    Visibility::Inherited
                } else {
                    Visibility::Hidden
                });
            }
            if meta_changed || needs_model {
                let vm = vis.as_mut();
                vm.model_visible = show_model;
                vm.logical = logical_pos;
                if vm.model != u.model {
                    vm.model = u.model.clone();
                }
                vm.air = air;
                vm.rooftop = u.rooftop;
                vm.near = near;
                vm.visible = show;
                vm.max_hp = max_hp;
                vm.hover = u.hover;
                if vm.squad_weapon != u.squad_weapon {
                    vm.squad_weapon = u.squad_weapon.clone();
                }
            }
            if needs_model {
                let model = cache.get_lod(
                    registry,
                    &u.model,
                    u.side,
                    u.hp,
                    u.deployed,
                    faction,
                    detail,
                    near,
                    infantry,
                    &u.squad_weapon,
                    meshes,
                );
                commands.entity(e).despawn_related::<Children>();
                commands.entity(e).insert(Mesh3d(model.body.clone()));
                apply_unit_mat(commands, e, material);
                if detail.is_optimized() && model.foot {
                    commands.entity(e).insert(bevy::pbr::NotShadowCaster);
                } else {
                    commands.entity(e).remove::<bevy::pbr::NotShadowCaster>();
                }
                let turret = spawn_model_children(commands, e, &model, assets, material);
                let vm = vis.as_mut();
                vm.infantry = infantry;
                vm.hp = u.hp;
                vm.deployed = u.deployed;
                vm.faction = faction;
                vm.detail = detail;
                vm.foot = model.foot;
                vm.height = model.height;
                vm.turret = turret;
                vm.template_version = template_version;
                vm.night_fast = night_fast;
            }
            if anim.is_none() {
                if old_logical != logical_pos {
                    // 视图位置差分 → 自动补间（替代旧版 VisualEvent::Move 驱动）。
                    start_move(
                        e,
                        &mut vis,
                        &mut tf,
                        map,
                        &[old_logical, logical_pos],
                        air,
                        commands,
                    );
                } else if (tf.as_ref().translation - pos).length_squared() > 1e-6 {
                    tf.translation = pos;
                }
            }
            return;
        }
        existing.remove(&key);
    }
    let near = if has_lod {
        lod_is_near(u.foot, false, distance, thermal_scale)
    } else {
        detail != ModelDetail::Low
    };
    let mut initial_infantry = resting;
    if u.foot && detail != ModelDetail::High && crate::config::far_lod_enabled() && !near {
        initial_infantry.far = lod_infantry_far(false, distance, thermal_scale);
    }
    let model = cache.get_lod(
        registry,
        &u.model,
        u.side,
        u.hp,
        u.deployed,
        faction,
        detail,
        near,
        initial_infantry,
        &u.squad_weapon,
        meshes,
    );
    let heading = if u.side == 0 { 0.0 } else { std::f32::consts::PI };
    let bob_phase = u.label.chars().next().map(|c| c as u32 as f32).unwrap_or(0.0) * 0.37;
    let e = commands
        .spawn((
            Mesh3d(model.body.clone()),
            Transform::from_translation(pos)
                .with_rotation(Quat::from_rotation_y(-heading))
                .with_scale(Vec3::splat(0.01)),
            if show_model {
                Visibility::Inherited
            } else {
                Visibility::Hidden
            },
            ChildOf(root),
        ))
        .id();
    apply_unit_mat(commands, e, material);
    // 优化档下徒步步兵不参与 4 级阴影贴图光栅化（地表为 unlit 烘焙光照，1.7m 士兵几乎无可见阴影但面数极高）。
    if detail.is_optimized() && model.foot {
        commands.entity(e).insert(bevy::pbr::NotShadowCaster);
    }
    let turret = spawn_model_children(commands, e, &model, assets, material);
    commands.entity(e).insert(UnitVisual {
        side: u.side,
        label: u.label.clone(),
        model: u.model.clone(),
        air,
        logical: logical_pos,
        heading,
        target_heading: heading,
        turret_heading: heading,
        target_turret: heading,
        bob_phase,
        spawn_t: 0.0,
        hp: u.hp,
        max_hp: u.max_hp.max(1),
        deployed: u.deployed,
        infantry: initial_infantry,
        fire_pose_remaining: 0.,
        fire_mode: resting.mode,
        faction,
        detail,
        near,
        foot: model.foot,
        height: model.height,
        hover: u.hover,
        turret,
        visible: show,
        model_visible: show_model,
        rooftop: u.rooftop,
        squad_weapon: u.squad_weapon.clone(),
        template_version,
        night_fast,
    });
    existing.insert(key, e);
}

/// 单位世界坐标（含地形高度/建筑抬升/空中悬浮）。
pub fn unit_position(map: &MapView, u: &UnitView, air: bool, phase: f32) -> Vec3 {
    unit_position_at(map, u, u.pos, air, phase)
}

/// 指定逻辑格的世界坐标（优先使用 TerrainCache O(1) 查表）。
fn unit_position_at_cached(
    map: &MapView,
    cache: Option<&TerrainCache>,
    u: &UnitView,
    hex: Hex,
    air: bool,
    phase: f32,
) -> Vec3 {
    let center = hexmap::axial_to_world(hex);
    let ground = cache
        .map(|c| c.tile_center_y(hex))
        .unwrap_or_else(|| tile_center_y(map, hex));
    if air {
        let hover = if u.hover > 0.0 { u.hover } else { 7.0 };
        Vec3::new(center.x, ground + hover + phase.sin() * 0.35, center.y)
    } else {
        let roof = if u.rooftop {
            if let Some(c) = cache {
                c.roof_y_at(hex).map(|ry| ry - ground).unwrap_or(0.0)
            } else if map.buildings.contains(&hex) {
                super::buildings::roof_y(map, hex) - ground
            } else {
                0.0
            }
        } else {
            0.0
        };
        Vec3::new(center.x, ground + roof + 0.02, center.y)
    }
}

/// 指定逻辑格的世界坐标。
fn unit_position_at(map: &MapView, u: &UnitView, hex: Hex, air: bool, phase: f32) -> Vec3 {
    unit_position_at_cached(map, None, u, hex, air, phase)
}

/// 出生缩放动画时长（秒）；超过后立即停止标脏 UnitVisual，避免空闲帧持续触发锚点重发。
const SPAWN_ANIM_DUR: f32 = 0.28;

/// 每帧更新悬浮、朝向、炮塔、出生缩放；路径移动补间也在这里。
/// 静止单位走只读快速路径，不触发 `Changed<UnitVisual>` / `Changed<Transform>`；
/// 视锥外的空中悬浮与旋翼跳过变换写入，减少无效的全局变换传播与兵牌重投影。
#[allow(clippy::too_many_arguments)]
pub fn animate_units(
    mut commands: Commands,
    time: Res<Time>,
    cfg: Res<EngineConfig>,
    mut q: Query<(
        Entity,
        &mut UnitVisual,
        &mut Transform,
        Option<&mut MoveAnim>,
        Option<&ViewVisibility>,
    )>,
    mut turrets: Query<&mut Transform, (With<TurretPivot>, Without<UnitVisual>)>,
) {
    let _perf = crate::perf::span("world.units.animate_units");
    let dt = time.delta_secs().min(0.1);
    let t = time.elapsed_secs();
    for (e, mut vis, mut tf, anim, view_vis) in &mut q {
        let v = vis.as_ref();
        let model_scale = cfg.model_scale(v.air, v.foot);
        let heading_diff = wrap_angle(v.target_heading - v.heading);
        let turret_diff = wrap_angle(v.target_turret - v.turret_heading);
        let scale_ok = (tf.as_ref().scale.x - model_scale).abs() < 1e-4;
        // 静止地面单位快速跳过；纯悬浮空中单位仅在视锥内更新 translation.y，不触发 Changed<UnitVisual>。
        let needs_vis_mut = anim.is_some()
            || v.fire_pose_remaining > 0.0
            || v.spawn_t < SPAWN_ANIM_DUR
            || heading_diff.abs() >= 1e-4
            || turret_diff.abs() >= 1e-4;
        if !needs_vis_mut {
            if v.air && v.visible && view_vis.is_none_or(|vv| vv.get()) {
                let bob = (t * 1.4 + v.bob_phase).sin() * 0.28;
                tf.translation.y += bob * dt * 2.0;
            }
            if !scale_ok {
                tf.scale = Vec3::splat(model_scale);
            }
            continue;
        }
        let vm = vis.as_mut();
        if vm.fire_pose_remaining > 0.0 {
            vm.fire_pose_remaining = (vm.fire_pose_remaining - dt).max(0.);
        }
        if vm.spawn_t < SPAWN_ANIM_DUR {
            vm.spawn_t = (vm.spawn_t + dt).min(SPAWN_ANIM_DUR);
        }
        let spawn_scale = (vm.spawn_t / SPAWN_ANIM_DUR).clamp(0.01, 1.0);
        let desired_scale = Vec3::splat(spawn_scale * model_scale);
        if let Some(mut anim) = anim {
            anim.t += dt;
            let k = (anim.t / anim.dur).clamp(0.0, 1.0);
            let (p, heading) = sample_path(&anim.points, k);
            tf.translation = p + Vec3::Y
                * (if vm.air {
                    (t * 3.0 + vm.bob_phase).sin() * 0.15
                } else {
                    0.0
                });
            vm.heading = heading;
            vm.target_heading = heading;
            vm.target_turret = heading;
            tf.rotation = Quat::from_rotation_y(-heading);
            tf.scale = desired_scale;
            if k >= 1.0 {
                commands.entity(e).remove::<MoveAnim>();
            }
        } else {
            // 平滑朝向
            if heading_diff.abs() >= 1e-4 {
                vm.heading = if heading_diff.abs() < 1e-3 {
                    vm.target_heading
                } else {
                    vm.heading + heading_diff * (dt * 9.0).min(1.0)
                };
                tf.rotation = Quat::from_rotation_y(-vm.heading);
            }
            if vm.air {
                let bob = (t * 1.4 + vm.bob_phase).sin() * 0.28;
                tf.translation.y += bob * dt * 2.0;
            }
            if (tf.as_ref().scale - desired_scale).length_squared() > 1e-8 {
                tf.scale = desired_scale;
            }
        }
        // 炮塔独立瞄准
        if turret_diff.abs() >= 1e-4 || heading_diff.abs() >= 1e-4 {
            if turret_diff.abs() >= 1e-4 {
                vm.turret_heading = if turret_diff.abs() < 1e-3 {
                    vm.target_turret
                } else {
                    vm.turret_heading + turret_diff * (dt * 6.0).min(1.0)
                };
            }
            if let Some(turret) = vm.turret {
                if let Ok(mut ttf) = turrets.get_mut(turret) {
                    let target_rot = Quat::from_rotation_y(-(vm.turret_heading - vm.heading));
                    if ttf.as_ref().rotation.angle_between(target_rot) > 1e-5 {
                        ttf.rotation = target_rot;
                    }
                }
            }
        }
    }
}

pub fn spin_rotors(
    time: Res<Time>,
    mut q: Query<(&mut Transform, &Rotor, Option<&ViewVisibility>)>,
) {
    let _perf = crate::perf::span("world.units.spin_rotors");
    let dt = time.delta_secs();
    for (mut tf, rotor, view_vis) in &mut q {
        if view_vis.is_none_or(|vv| vv.get()) {
            tf.rotate_local_y(rotor.speed * dt);
        }
    }
}

/// 残骸计时与下沉。
pub fn tick_wrecks(
    mut commands: Commands,
    time: Res<Time>,
    mut q: Query<(Entity, &mut Wreck, &mut Transform)>,
) {
    let _perf = crate::perf::span("world.units.tick_wrecks");
    let dt = time.delta_secs();
    for (e, mut w, mut tf) in &mut q {
        w.ttl -= dt;
        if w.ttl < 3.0 {
            tf.translation.y -= dt * 0.18;
            let s = (w.ttl / 3.0).clamp(0.0, 1.0);
            tf.scale = Vec3::splat(s.max(0.01));
        }
        if w.ttl <= 0.0 {
            commands.entity(e).despawn();
        }
    }
}

fn wrap_angle(mut a: f32) -> f32 {
    while a > std::f32::consts::PI {
        a -= std::f32::consts::TAU;
    }
    while a < -std::f32::consts::PI {
        a += std::f32::consts::TAU;
    }
    a
}

/// 在折线路径上按比例采样位置与朝向。
pub fn sample_path(points: &[Vec3], k: f32) -> (Vec3, f32) {
    if points.is_empty() {
        return (Vec3::ZERO, 0.0);
    }
    if points.len() == 1 {
        return (points[0], 0.0);
    }
    let segs = points.len() - 1;
    let f = (k * segs as f32).clamp(0.0, segs as f32 - 1e-4);
    let i = f.floor() as usize;
    let local = f - i as f32;
    let a = points[i];
    let b = points[(i + 1).min(points.len() - 1)];
    let smooth = local * local * (3.0 - 2.0 * local);
    let p = a.lerp(b, smooth);
    let d = b - a;
    let heading = d.z.atan2(d.x);
    (p, heading)
}

/// 开始一次路径移动（视图差分或特效事件驱动）。
pub fn start_move(
    entity: Entity,
    vis: &mut UnitVisual,
    tf: &mut Transform,
    map: &MapView,
    path: &[Hex],
    air: bool,
    commands: &mut Commands,
) {
    if path.len() < 2 {
        return;
    }
    let points: Vec<Vec3> = path
        .iter()
        .map(|h| {
            let center = hexmap::axial_to_world(*h);
            let y = tile_center_y(map, *h)
                + if air {
                    if vis.hover > 0.0 { vis.hover } else { 7.0 }
                } else if map.buildings.contains(h) && vis.rooftop {
                    super::buildings::roof_y(map, *h) - tile_center_y(map, *h) + 0.02
                } else {
                    0.02
                };
            Vec3::new(center.x, y, center.y)
        })
        .collect();
    let dur = (0.12 * (points.len() as f32 - 1.0) + 0.16).clamp(0.2, 1.6);
    tf.translation = points[0];
    commands.entity(entity).insert(MoveAnim {
        points,
        t: 0.0,
        dur,
    });
    vis.air = air;
}

pub(super) fn publish_marker_anchors(
    mut commands: Commands,
    units: Query<(Entity, &UnitVisual), Changed<UnitVisual>>,
) {
    for (entity, unit) in &units {
        commands
            .entity(entity)
            .insert(crate::presentation::MarkerAnchor {
                side: unit.side,
                label: unit.label.clone(),
                hp: unit.hp,
                max_hp: unit.max_hp,
                air: unit.air,
                foot: unit.foot,
                visible: unit.visible,
                height: unit.height,
            });
    }
}