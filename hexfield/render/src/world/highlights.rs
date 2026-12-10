//! 战场高亮：可达格、攻击目标、不可攻击、间瞄目标、烟幕目标与视野分档；
//! 选中/悬停环与路径预览用真实网格绘制（避免 Gizmos 线伪影）。
//!
//! 全部集合来自 [`crate::view::InteractionView`]（游戏侧规则计算后下发）。

use super::assets::WorldAssets;
use super::mesh_kit::MeshBuilder;
use super::terrain::{tile_center_y, tile_water_y, TerrainCache};
use super::units::UnitVisual;
use super::WorldRoot;
use crate::hexmap::{self, HEX_RADIUS};
use crate::view::{Hex, MapView};
use crate::ViewFrame;
use bevy::prelude::*;

/// 视野分档色（与旧版 sight_style 精确一致）。
pub fn sight_color(band: u8) -> Color {
    match band {
        1 => Color::srgb_u8(46, 211, 192),
        2 => Color::srgb_u8(250, 212, 79),
        4 => Color::srgb_u8(255, 131, 66),
        _ => Color::WHITE,
    }
}

/// 高亮/悬停环所用的“地表上方”高度。
///
/// 水域格的地面是水底（H_WATER_BED），如果把高亮放在 `tile_center_y` 上，
/// 它会低于水面，透明水面排序时就会出现闪烁/时隐时现。这里对水域取水面
/// 与地面中较高者，再加一点偏移。
pub fn highlight_surface_y(map: &MapView, h: Hex) -> f32 {
    let center = tile_center_y(map, h);
    if map.buildings.contains(&h) {
        super::buildings::roof_y(map, h)
    } else if map.water.contains(&h) {
        center.max(tile_water_y(map, h))
    } else {
        center
    }
}

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

#[derive(Default, Resource)]
pub struct HighlightState {
    pub entities: Vec<(Entity, Handle<Mesh>)>,
    pub revision: u64,
    pub scene: u64,
    pub content_hash: Option<u64>,
    /// 战术支援整图目标底色（仅在 scene / support_targets / support_aim 变化时重建，悬停移动时不重建）。
    pub support_target_entities: Vec<(Entity, Handle<Mesh>)>,
    pub support_target_key: Option<(u64, u64, String)>,
    /// 战术支援悬停覆盖区与防空警示预览（仅在 hover/blast/aa 变化时重建少量格子）。
    pub support_entities: Vec<(Entity, Handle<Mesh>)>,
    pub support_key: Option<(u64, u64, Option<Hex>)>,
}

fn hash_hex_set<'a>(h: &mut DefaultHasher, iter: impl Iterator<Item = &'a Hex>) {
    let mut n = 0usize;
    for hex in iter {
        hex.q.hash(h);
        hex.r.hash(h);
        n += 1;
    }
    n.hash(h);
}

fn highlights_content_hash(view: &crate::view::WorldView) -> u64 {
    let mut h = DefaultHasher::new();
    view.scene_revision.hash(&mut h);
    let iv = &view.interaction;
    if let Some(sight) = &iv.unit_sight {
        1u8.hash(&mut h);
        sight.len().hash(&mut h);
        for (hex, band) in sight {
            hex.q.hash(&mut h);
            hex.r.hash(&mut h);
            band.hash(&mut h);
        }
        return h.finish();
    }
    0u8.hash(&mut h);
    iv.smoke_pending.hash(&mut h);
    hash_hex_set(&mut h, iv.reachable.iter());
    hash_hex_set(&mut h, iv.attackable.iter());
    hash_hex_set(&mut h, iv.blocked.iter());
    hash_hex_set(&mut h, iv.artillery_targets.iter());
    hash_hex_set(&mut h, iv.load_targets.iter());
    hash_hex_set(&mut h, iv.unload_targets.iter());
    hash_hex_set(&mut h, iv.supply_targets.iter());
    hash_hex_set(&mut h, iv.deploy_cells.iter());
    hash_hex_set(&mut h, iv.guide_cells.iter());
    h.finish()
}

#[derive(Component)]
pub struct SelectionRing;

#[derive(Component)]
pub struct HoverRing;

#[derive(Component)]
pub struct HoverHexOutline;

#[derive(Component)]
pub struct SelectionHexOutline;

/// 路径预览的可视实体（网格化，避免 Gizmos 线伪影）。
#[derive(Resource, Default)]
pub struct PathVisual {
    pub entity: Option<Entity>,
    pub key: u64,
}

/// 高亮网格重建（只在视图版本变化时做，悬停只更新路径/环）。
#[allow(clippy::too_many_arguments)]
pub fn sync_highlights(
    mut commands: Commands,
    frame: Option<Res<ViewFrame>>,
    root: Query<Entity, With<WorldRoot>>,
    assets: Res<WorldAssets>,
    terrain_cache: Res<TerrainCache>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut state: ResMut<HighlightState>,
) {
    let _perf = crate::perf::span("world.highlights.sync_highlights");
    let Some(frame) = frame else {
        return;
    };
    let view = &frame.view;
    let interaction = &view.interaction;
    let Ok(root) = root.single() else {
        return;
    };
    let use_cache = terrain_cache.scene_revision == view.scene_revision && terrain_cache.cols > 0;
    // 战术支援的目标底色/覆盖区预览自带缓存键：必须放在下面的提前返回之前，
    // 否则「只移动鼠标」时（主高亮不变）预览不会跟着悬停格更新。
    sync_support_highlights(
        &mut commands,
        view,
        root,
        &assets,
        use_cache.then_some(&*terrain_cache),
        &mut meshes,
        &mut state,
    );
    if state.revision == view.revision && state.scene == view.scene_revision {
        return;
    }
    state.revision = view.revision;
    let content_hash = highlights_content_hash(view);
    if state.scene == view.scene_revision && state.content_hash == Some(content_hash) {
        return;
    }
    for (e, handle) in state.entities.drain(..) {
        if let Ok(mut ec) = commands.get_entity(e) {
            ec.despawn();
        }
        meshes.remove(&handle);
    }
    state.scene = view.scene_revision;
    state.content_hash = Some(content_hash);
    let map = &view.map;
    if let Some(sight) = &interaction.unit_sight {
        let cells = sight.iter().map(|(&h, &band)| (h, sight_color(band)));
        let mesh = if use_cache {
            terrain_cache.build_colored_overlay_mesh(cells, 0.15)
        } else {
            super::terrain::build_colored_overlay_mesh(map, cells, 0.15)
        };
        let handle = meshes.add(mesh);
        let entity = commands
            .spawn((
                Mesh3d(handle.clone()),
                MeshMaterial3d(assets.overlay_sight.clone()),
                Transform::default(),
                bevy::pbr::NotShadowCaster,
                ChildOf(root),
            ))
            .id();
        state.entities.push((entity, handle));
        return;
    }
    let mut add_mesh = |commands: &mut Commands,
                        meshes: &mut Assets<Mesh>,
                        cells: &[Hex],
                        material: Handle<StandardMaterial>,
                        y_bonus: f32| {
        if cells.is_empty() {
            return;
        }
        let mesh = if use_cache {
            terrain_cache.build_overlay_mesh(cells, y_bonus)
        } else {
            crate::world::terrain::build_overlay_mesh(map, cells, y_bonus)
        };
        let handle = meshes.add(mesh);
        let e = commands
            .spawn((
                Mesh3d(handle.clone()),
                MeshMaterial3d(material),
                Transform::default(),
                bevy::pbr::NotShadowCaster,
                ChildOf(root),
            ))
            .id();
        state.entities.push((e, handle));
    };

    let mut reach: Vec<Hex> = interaction.reachable.iter().copied().collect();
    reach.sort_by_key(|h| (hexmap::axial_to_offset(*h).1, hexmap::axial_to_offset(*h).0));
    add_mesh(
        &mut commands,
        &mut meshes,
        &reach,
        assets.overlay_green.clone(),
        0.10,
    );
    let attackable: Vec<Hex> = interaction.attackable.iter().copied().collect();
    add_mesh(
        &mut commands,
        &mut meshes,
        &attackable,
        assets.overlay_red.clone(),
        0.13,
    );
    let blocked: Vec<Hex> = interaction.blocked.iter().copied().collect();
    add_mesh(
        &mut commands,
        &mut meshes,
        &blocked,
        assets.overlay_gray.clone(),
        0.10,
    );
    let artillery: Vec<Hex> = interaction.artillery_targets.iter().copied().collect();
    add_mesh(
        &mut commands,
        &mut meshes,
        &artillery,
        if interaction.smoke_pending {
            assets.overlay_cyan.clone()
        } else {
            assets.overlay_gold.clone()
        },
        0.12,
    );
    let load: Vec<Hex> = interaction.load_targets.iter().copied().collect();
    add_mesh(
        &mut commands,
        &mut meshes,
        &load,
        assets.overlay_cyan.clone(),
        0.14,
    );
    let unload: Vec<Hex> = interaction.unload_targets.iter().copied().collect();
    add_mesh(
        &mut commands,
        &mut meshes,
        &unload,
        assets.overlay_cyan.clone(),
        0.14,
    );
    let supply: Vec<Hex> = interaction.supply_targets.iter().copied().collect();
    add_mesh(
        &mut commands,
        &mut meshes,
        &supply,
        assets.overlay_deploy.clone(),
        0.15,
    );
    let deploy: Vec<Hex> = interaction.deploy_cells.iter().copied().collect();
    add_mesh(
        &mut commands,
        &mut meshes,
        &deploy,
        assets.overlay_deploy.clone(),
        0.15,
    );
    let guide: Vec<Hex> = interaction.guide_cells.iter().copied().collect();
    if !guide.is_empty() {
        add_mesh(
            &mut commands,
            &mut meshes,
            &guide,
            assets.overlay_gold.clone(),
            0.20,
        );
        // 额外绘制金色加粗六边形边框，使引导目标格在各类高亮之上依然一眼可见。
        let mut mb = MeshBuilder::new();
        let outer = HEX_RADIUS * 0.96;
        let inner = HEX_RADIUS * 0.80;
        for &h in &guide {
            let c = hexmap::axial_to_world(h);
            let y = if use_cache {
                terrain_cache.highlight_surface_y(h)
            } else {
                highlight_surface_y(map, h)
            } + 0.28;
            for i in 0..6 {
                let a0 = (i as f32 * 60.0 - 30.0).to_radians();
                let a1 = (((i + 1) % 6) as f32 * 60.0 - 30.0).to_radians();
                let p0o = Vec3::new(c.x + a0.cos() * outer, y, c.y + a0.sin() * outer);
                let p1o = Vec3::new(c.x + a1.cos() * outer, y, c.y + a1.sin() * outer);
                let p1i = Vec3::new(c.x + a1.cos() * inner, y, c.y + a1.sin() * inner);
                let p0i = Vec3::new(c.x + a0.cos() * inner, y, c.y + a0.sin() * inner);
                mb.quad([p0o, p1o, p1i, p0i], Vec3::Y, Color::WHITE);
            }
        }
        let handle = meshes.add(mb.build());
        let e = commands
            .spawn((
                Mesh3d(handle.clone()),
                MeshMaterial3d(assets.ring_gold.clone()),
                Transform::default(),
                bevy::pbr::NotShadowCaster,
                ChildOf(root),
            ))
            .id();
        state.entities.push((e, handle));
    }
}

/// 战术支援目标选择：整张地图铺一层淡色，悬停格显示本次呼叫的火力覆盖区。
///
/// 整图目标底色（support_targets）与悬停覆盖区（support_blast / support_aa）分开缓存：
/// 鼠标移动时仅重建悬停覆盖区（通常 7~15 格），不再重扫整张大地图。
#[allow(clippy::too_many_arguments)]
fn sync_support_highlights(
    commands: &mut Commands,
    view: &crate::view::WorldView,
    root: Entity,
    assets: &WorldAssets,
    terrain_cache: Option<&TerrainCache>,
    meshes: &mut Assets<Mesh>,
    state: &mut HighlightState,
) {
    let interaction = &view.interaction;
    let active_aim = if interaction.unit_sight.is_none() {
        interaction.support_aim.as_deref()
    } else {
        None
    };
    let map = &view.map;
    let build_mesh = |cells: &[Hex], y: f32| -> Mesh {
        if let Some(cache) = terrain_cache {
            cache.build_overlay_mesh(cells, y)
        } else {
            crate::world::terrain::build_overlay_mesh(map, cells, y)
        }
    };

    // 1. 整图目标底色（不随 hover / revision 变化，按目标集合内容哈希缓存）
    let target_key = active_aim.map(|aim| {
        let mut h = DefaultHasher::new();
        hash_hex_set(&mut h, interaction.support_targets.iter());
        (view.scene_revision, h.finish(), aim.to_owned())
    });
    if state.support_target_key != target_key {
        state.support_target_key = target_key.clone();
        for (e, handle) in state.support_target_entities.drain(..) {
            if let Ok(mut ec) = commands.get_entity(e) {
                ec.despawn();
            }
            meshes.remove(&handle);
        }
        if target_key.is_some() && !interaction.support_targets.is_empty() {
            let targets: Vec<Hex> = interaction.support_targets.iter().copied().collect();
            let mesh = build_mesh(&targets, 0.09);
            let handle = meshes.add(mesh);
            let e = commands
                .spawn((
                    Mesh3d(handle.clone()),
                    MeshMaterial3d(assets.overlay_support.clone()),
                    Transform::default(),
                    bevy::pbr::NotShadowCaster,
                    ChildOf(root),
                ))
                .id();
            state.support_target_entities.push((e, handle));
        }
    }

    // 2. 悬停覆盖区 + 敌方防空威胁（仅少量格子）
    let hover_key = active_aim.map(|_| {
        let mut h = DefaultHasher::new();
        hash_hex_set(&mut h, interaction.support_blast.iter());
        hash_hex_set(&mut h, interaction.support_aa.iter());
        (view.scene_revision, h.finish(), interaction.hover)
    });
    if state.support_key == hover_key {
        return;
    }
    state.support_key = hover_key;
    for (e, handle) in state.support_entities.drain(..) {
        if let Ok(mut ec) = commands.get_entity(e) {
            ec.despawn();
        }
        meshes.remove(&handle);
    }
    if hover_key.is_none() {
        return;
    }
    let mut add =
        |commands: &mut Commands, cells: &[Hex], material: Handle<StandardMaterial>, y: f32| {
            if cells.is_empty() {
                return;
            }
            let mesh = build_mesh(cells, y);
            let handle = meshes.add(mesh);
            let e = commands
                .spawn((
                    Mesh3d(handle.clone()),
                    MeshMaterial3d(material),
                    Transform::default(),
                    bevy::pbr::NotShadowCaster,
                    ChildOf(root),
                ))
                .id();
            state.support_entities.push((e, handle));
        };
    let blast: Vec<Hex> = interaction.support_blast.iter().copied().collect();
    add(
        commands,
        &blast,
        assets.overlay_support_blast.clone(),
        0.14,
    );
    // 够得着这个落点的敌方防空武器（只标玩家看得见的）：压在覆盖预览之上。
    let aa: Vec<Hex> = interaction.support_aa.iter().copied().collect();
    add(
        commands,
        &aa,
        assets.overlay_support_aa.clone(),
        0.18,
    );
}

#[inline]
fn set_vis_if_changed(vis: &mut Mut<Visibility>, desired: Visibility) {
    if *vis.as_ref() != desired {
        **vis = desired;
    }
}

#[inline]
fn set_tf_if_changed(tf: &mut Mut<Transform>, translation: Vec3, scale: Vec3) {
    let cur = tf.as_ref();
    if (cur.translation - translation).length_squared() > 1e-8
        || (cur.scale - scale).length_squared() > 1e-8
    {
        tf.translation = translation;
        tf.scale = scale;
    }
}

#[derive(Default)]
pub struct RingSyncCache {
    selected_entity: Option<(u8, String, Entity)>,
    last_had_sel: bool,
    last_hover: Option<Hex>,
    last_scene: u64,
    initialized: bool,
}

/// 选中/悬停环跟随单位/格子（仅在位置/可见性变化时写入组件，避免静态帧触发变更检测）。
#[allow(clippy::too_many_arguments)]
pub fn update_rings(
    time: Res<Time>,
    frame: Option<Res<ViewFrame>>,
    terrain_cache: Res<TerrainCache>,
    local_hover: Res<crate::input::HoverHex>,
    visuals: Query<(Entity, &UnitVisual, &Transform), With<UnitVisual>>,
    mut selection: Query<
        (&mut Transform, &mut Visibility, Option<&ViewVisibility>),
        (With<SelectionRing>, Without<HoverRing>, Without<UnitVisual>),
    >,
    mut hover: Query<
        (&mut Transform, &mut Visibility),
        (With<HoverRing>, Without<SelectionRing>, Without<UnitVisual>),
    >,
    mut hover_hex: Query<
        (&mut Transform, &mut Visibility),
        (
            With<HoverHexOutline>,
            Without<SelectionRing>,
            Without<HoverRing>,
            Without<SelectionHexOutline>,
            Without<UnitVisual>,
        ),
    >,
    mut selection_hex: Query<
        (&mut Transform, &mut Visibility),
        (
            With<SelectionHexOutline>,
            Without<SelectionRing>,
            Without<HoverRing>,
            Without<HoverHexOutline>,
            Without<UnitVisual>,
        ),
    >,
    mut cache: Local<RingSyncCache>,
) {
    let _perf = crate::perf::span("world.highlights.update_rings");
    let Some(frame) = frame else {
        return;
    };
    let view = &frame.view;
    let interaction = &view.interaction;
    let sel_vis = interaction.selected.as_ref();
    let hover_target = local_hover.0.or(interaction.hover);
    if cache.initialized
        && cache.last_scene == view.scene_revision
        && sel_vis.is_none()
        && !cache.last_had_sel
        && cache.last_hover == hover_target
    {
        return;
    }
    cache.initialized = true;
    cache.last_scene = view.scene_revision;
    cache.last_had_sel = sel_vis.is_some();
    cache.last_hover = hover_target;

    let use_cache = terrain_cache.scene_revision == view.scene_revision && terrain_cache.cols > 0;
    let surface_y = |h: Hex| {
        if use_cache {
            terrain_cache.highlight_surface_y(h)
        } else {
            highlight_surface_y(&view.map, h)
        }
    };
    let t = time.elapsed_secs();
    let sel_tf = sel_vis.and_then(|s| {
        if let Some((cs, ref cl, ce)) = cache.selected_entity {
            if cs == s.side && cl == &s.label {
                if let Ok((_, v, _)) = visuals.get(ce) {
                    if v.side == s.side && v.label == s.label {
                        let c = hexmap::axial_to_world(v.logical);
                        let y = surface_y(v.logical) + 0.18;
                        return Some((Vec3::new(c.x, y, c.y), v.air));
                    }
                }
            }
        }
        let found = visuals
            .iter()
            .find(|(_, v, _)| v.side == s.side && v.label == s.label);
        if let Some((e, v, _)) = found {
            cache.selected_entity = Some((s.side, s.label.clone(), e));
            let c = hexmap::axial_to_world(v.logical);
            let y = surface_y(v.logical) + 0.18;
            Some((Vec3::new(c.x, y, c.y), v.air))
        } else {
            cache.selected_entity = None;
            None
        }
    });
    for (mut tf, mut vis, view_vis) in &mut selection {
        if let Some((p, air)) = sel_tf {
            let was_vis = *vis.as_ref() == Visibility::Visible;
            set_vis_if_changed(&mut vis, Visibility::Visible);
            if !was_vis || view_vis.is_none_or(|vv| vv.get()) {
                let s = 1.0 + (t * 2.4).sin() * 0.05;
                set_tf_if_changed(&mut tf, p, Vec3::splat(if air { s * 0.95 } else { s }));
            }
        } else {
            set_vis_if_changed(&mut vis, Visibility::Hidden);
        }
    }
    for (mut tf, mut vis) in &mut selection_hex {
        if let Some((p, _air)) = sel_tf {
            set_vis_if_changed(&mut vis, Visibility::Visible);
            set_tf_if_changed(&mut tf, p, Vec3::splat(1.0));
        } else {
            set_vis_if_changed(&mut vis, Visibility::Hidden);
        }
    }
    // 悬停优先用本地拾取结果（无宿主往返延迟），回退到视图下发值。
    let hover_pos = hover_target.map(|h| {
        let c = hexmap::axial_to_world(h);
        let y = surface_y(h);
        (c, y)
    });
    for (mut tf, mut vis) in &mut hover {
        if let Some((c, y)) = hover_pos {
            set_vis_if_changed(&mut vis, Visibility::Visible);
            // ring_mesh 的半径约为 1，生成时缩放到 4.4；每帧不能重置为 1.0，
            // 否则悬停环会缩成格心一个白色小点（并看似随鼠标漂移）。
            set_tf_if_changed(&mut tf, Vec3::new(c.x, y + 0.2, c.y), Vec3::splat(4.4));
        } else {
            set_vis_if_changed(&mut vis, Visibility::Hidden);
        }
    }
    for (mut tf, mut vis) in &mut hover_hex {
        if let Some((c, y)) = hover_pos {
            set_vis_if_changed(&mut vis, Visibility::Visible);
            set_tf_if_changed(&mut tf, Vec3::new(c.x, y + 0.32, c.y), Vec3::splat(1.0));
        } else {
            set_vis_if_changed(&mut vis, Visibility::Hidden);
        }
    }
}

/// 幽灵标记与测距/LOS 检查器。
pub fn draw_gizmos(
    mut gizmos: Gizmos,
    frame: Option<Res<ViewFrame>>,
) {
    let _perf = crate::perf::span("world.highlights.draw_gizmos");
    let Some(frame) = frame else {
        return;
    };
    let view = &frame.view;
    let interaction = &view.interaction;
    if view.ghosts.is_empty() && (!interaction.ranger_mode || interaction.ranger_first.is_none()) {
        return;
    }
    let map = &view.map;
    // 悬停格描边由 HoverHexOutline 网格绘制；Gizmos 线在部分视角会留下白色小线段。
    // 敌方最后已知位置（幽灵）
    for ghost in &view.ghosts {
        if view.fog.enemy_units.contains(&ghost.hex) {
            continue;
        }
        let c = hexmap::axial_to_world(ghost.hex);
        let y = highlight_surface_y(map, ghost.hex) + 0.5;
        gizmos.circle(
            Isometry3d::new(
                Vec3::new(c.x, y, c.y),
                Quat::from_rotation_x(std::f32::consts::FRAC_PI_2),
            ),
            HEX_RADIUS * 0.55,
            Color::srgba(0.7, 0.74, 0.7, 0.35),
        );
    }
    // 测距/LOS 检查器：起点蓝色细柱、终点红色细柱、中间黄色连线。
    if interaction.ranger_mode {
        if let Some(first) = interaction.ranger_first {
            let start = ranger_pillar_pos(map, first);
            gizmos.line(start, start + Vec3::Y * 14.0, Color::srgb_u8(70, 150, 255));
            if let Some(end) = interaction.ranger_last.or(interaction.hover) {
                let end_pos = ranger_pillar_pos(map, end);
                gizmos.line(
                    end_pos,
                    end_pos + Vec3::Y * 14.0,
                    Color::srgb_u8(255, 72, 66),
                );
                gizmos.line(
                    start + Vec3::Y * 10.5,
                    end_pos + Vec3::Y * 10.5,
                    Color::srgb_u8(255, 214, 64),
                );
            }
        }
    }
}

fn ranger_pillar_pos(map: &MapView, h: Hex) -> Vec3 {
    let c = hexmap::axial_to_world(h);
    Vec3::new(c.x, highlight_surface_y(map, h) + 0.05, c.y)
}

/// 路径预览：用真实网格绘制折线和每格圆点，避免 Gizmos 线在部分视角下产生
/// 脱离路径的黄色/蓝色短线段。
pub fn sync_path_visual(
    mut commands: Commands,
    frame: Option<Res<ViewFrame>>,
    root: Query<Entity, With<WorldRoot>>,
    assets: Res<WorldAssets>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut state: ResMut<PathVisual>,
    mut last_key: Local<u64>,
) {
    let _perf = crate::perf::span("world.highlights.sync_path_visual");
    let Some(frame) = frame else {
        return;
    };
    let view = &frame.view;
    let interaction = &view.interaction;
    let Some(selected) = interaction.selected.as_ref() else {
        if let Some(e) = state.entity.take() {
            if let Ok(mut ec) = commands.get_entity(e) {
                ec.despawn();
            }
        }
        return;
    };
    let key = view.revision;
    // 路径为空时必须清掉旧网格，即使 revision 没有变化。
    if interaction.path_preview.len() < 2 || interaction.unit_sight.is_some() {
        if let Some(e) = state.entity.take() {
            if let Ok(mut ec) = commands.get_entity(e) {
                ec.despawn();
            }
        }
        *last_key = key;
        state.key = key;
        return;
    }
    if state.entity.is_some() && *last_key == key && state.key == key {
        return;
    }
    *last_key = key;
    state.key = key;
    if let Some(e) = state.entity.take() {
        if let Ok(mut ec) = commands.get_entity(e) {
            ec.despawn();
        }
    }
    let Ok(root) = root.single() else {
        return;
    };
    let map = &view.map;
    let base_y = highlight_surface_y(map, selected.pos) + 1.2;
    let mut mb = MeshBuilder::new();
    for pair in interaction.path_preview.windows(2) {
        let a = hexmap::axial_to_world(pair[0]);
        let b = hexmap::axial_to_world(pair[1]);
        let d = (b - a).normalize_or_zero();
        let perp = Vec2::new(-d.y, d.x) * 0.18;
        mb.quad(
            [
                Vec3::new(a.x - perp.x, base_y, a.y - perp.y),
                Vec3::new(b.x - perp.x, base_y, b.y - perp.y),
                Vec3::new(b.x + perp.x, base_y, b.y + perp.y),
                Vec3::new(a.x + perp.x, base_y, a.y + perp.y),
            ],
            Vec3::Y,
            Color::WHITE,
        );
    }
    for h in &interaction.path_preview {
        let p = hexmap::axial_to_world(*h);
        mb.hex_face(p, base_y + 0.02, 0.55, Color::WHITE);
    }
    let e = commands
        .spawn((
            Mesh3d(meshes.add(mb.build())),
            MeshMaterial3d(assets.ring_gold.clone()),
            Transform::default(),
            bevy::pbr::NotShadowCaster,
            ChildOf(root),
        ))
        .id();
    state.entity = Some(e);
}