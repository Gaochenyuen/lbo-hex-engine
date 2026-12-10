//! 战场单位兵牌：剪影/武器徽章 + 顶部血条 + 压制圆点，屏幕投影跟随 3D 单位。
//!
//! 宿主可以提供自己的 `HudRoot`（UI 根节点）；没有时引擎自举一个全屏根。
//! 点击兵牌发出 [`crate::input::EngineInput::MarkerClick`]，由宿主解释。

use crate::config::EngineConfig;
use crate::input::EngineInput;
use crate::presentation::{BadgeRequest, ExternalMarkers, MainCamera, MarkerAnchor};
use crate::view::SideStyle;
use crate::ViewFrame;
use bevy::prelude::*;
use bevy::ui::widget::ImageNode;
use bevy::ui::FocusPolicy;
use bevy::window::PrimaryWindow;
use std::collections::{HashMap, HashSet};

/// 兵牌宽度（像素）。
const MARK_W: f32 = 54.0;
/// 兵牌图标高度。
const PLATE_H: f32 = 34.0;
/// 顶部血条（粗实线）高度。
const HP_LINE_H: f32 = 5.0;
/// 压制圆点行高度。
const PIP_ROW_H: f32 = 8.0;
/// 单个压制圆点直径。
const PIP_DOT: f32 = 5.0;
/// 单个兵牌最多显示的圆点数。
const MAX_PIPS: usize = 10;

/// HUD 根节点（宿主可自带；引擎在没有时自举）。
#[derive(Component)]
pub struct HudRoot;

#[derive(Component)]
pub struct MarkersRoot;

#[derive(Component)]
pub struct UnitMarker {
    pub side: u8,
    pub label: String,
    pub model: String,
    pub faction: u8,
    pub air: bool,
    pub foot: bool,
}

/// 兵牌顶部的血条；单位只在增删/改模型时重建兵牌，血量变化只更新宽度。
#[derive(Component)]
pub struct MarkerHpBar {
    side: u8,
    label: String,
}

/// 兵牌血量条上方的压制圆点容器：按实际压制数按需生成圆点，避免每单位常驻 10 个隐藏 UI 节点。
#[derive(Component)]
pub struct MarkerPipRow {
    side: u8,
    label: String,
    width: f32,
    height: f32,
    dot: f32,
    count: usize,
}

fn spawn_pips(parent: &mut ChildSpawnerCommands, count: usize, width: f32, height: f32, dot: f32) {
    let top = (height - dot) * 0.5;
    for slot in 0..count {
        let frac = (slot as f32 + 1.0) / (count as f32 + 1.0);
        parent.spawn((
            Node {
                position_type: PositionType::Absolute,
                width: Val::Px(dot),
                height: Val::Px(dot),
                left: Val::Px((width * frac - dot * 0.5).max(0.0)),
                top: Val::Px(top),
                ..default()
            },
            BackgroundColor(Color::srgb_u8(228, 62, 52)),
            BorderRadius::all(Val::Px(dot * 0.5)),
        ));
    }
}

/// 兵牌点击按钮（发出 MarkerClick 事件）。
#[derive(Component)]
pub struct MarkerButton {
    pub side: u8,
    pub label: String,
}

pub fn attach_roots(mut commands: Commands, roots: Query<Entity, Added<HudRoot>>) {
    for hud_root in &roots {
        spawn_markers_root(&mut commands, hud_root);
    }
}

/// 宿主没有提供 UI 相机时自举一个（与 3D 相机共享渲染目标与 MSAA）。
/// 旧版的 UI 相机由 UI 层创建；引擎独立使用时由此系统补上。
pub fn ensure_ui_camera(
    mut commands: Commands,
    cfg: Res<EngineConfig>,
    target: Res<crate::config::RenderTargetImage>,
    cameras: Query<(), With<Camera2d>>,
    markers: Query<(), With<MarkersRoot>>,
) {
    if !cameras.is_empty() || markers.is_empty() {
        return;
    }
    commands.spawn((
        Camera2d,
        bevy::ui::IsDefaultUiCamera,
        // 隔离到专属渲染层，避免 2D 正交视锥把整张地图的所有 3D 网格标记为可见并提取到渲染世界。
        bevy::render::view::RenderLayers::layer(31),
        Camera {
            hdr: false,
            order: 1,
            // 不清屏：3D 相机已经画过同一目标。
            clear_color: bevy::render::camera::ClearColorConfig::None,
            target: target
                .0
                .clone()
                .map(|h| bevy::render::camera::RenderTarget::Image(h.into()))
                .unwrap_or_default(),
            ..default()
        },
        crate::config::msaa_setting(cfg.msaa),
    ));
}

/// 宿主没有提供 HudRoot 时自举一个全屏 UI 根。
pub fn ensure_root(mut commands: Commands, huds: Query<(), With<HudRoot>>) {
    if huds.is_empty() {
        commands.spawn((
            HudRoot,
            Node {
                position_type: PositionType::Absolute,
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                ..default()
            },
        ));
        // MarkersRoot 由 attach_roots 在下一帧挂上，避免重复生成。
    }
}

fn spawn_markers_root(commands: &mut Commands, hud_root: Entity) {
    let root = commands
        .spawn((
            MarkersRoot,
            Node {
                position_type: PositionType::Absolute,
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                ..default()
            },
            GlobalZIndex(-1),
        ))
        .id();
    commands.entity(hud_root).add_child(root);
}

#[derive(Default)]
pub struct MarkerSyncState {
    global_key: (u64, u8, u16),
    roster_key: (u64, u64),
    needs_stat_refresh: bool,
    last_cam_matrix: Option<Mat4>,
    last_viewport: (u32, u32),
    last_proj_revision: u64,
    last_guide_revision: u64,
    last_model_scales: (u16, u16, u16),
    /// `(side, label) -> UnitMarker Entity` 索引，支持单单位移动时的 O(1) 增量重投影。
    marker_entities: HashMap<(u8, String), Entity>,
    /// 复用的屏幕投影缓冲，避免镜头移动时逐帧堆分配。
    projected_buf: Vec<crate::presentation::ScreenMarker>,
}

#[allow(clippy::too_many_arguments)]
pub fn sync_markers(
    mut commands: Commands,
    frame: Option<Res<ViewFrame>>,
    cfg: Res<EngineConfig>,
    mut marker_queries: ParamSet<(
        Query<Entity, With<MarkersRoot>>,
        Query<
            (Entity, &UnitMarker, &mut Node, &mut Visibility),
            (Without<MarkerHpBar>, Without<MarkerPipRow>),
        >,
        Query<(&MarkerHpBar, &mut Node), (Without<UnitMarker>, Without<MarkerPipRow>)>,
        Query<(Entity, &mut MarkerPipRow, &ChildOf), (Without<UnitMarker>, Without<MarkerHpBar>)>,
        Query<
            (&MarkerButton, &mut Node, &mut BackgroundColor, &mut BorderColor),
            (Without<UnitMarker>, Without<MarkerHpBar>, Without<MarkerPipRow>),
        >,
    )>,
    external: Option<Res<ExternalMarkers>>,
    visuals: Query<(&MarkerAnchor, &Transform)>,
    changed_anchors: Query<(), Changed<MarkerAnchor>>,
    changed_transforms: Query<(&MarkerAnchor, &Transform), Changed<Transform>>,
    camera: Query<(&Camera, &GlobalTransform), With<MainCamera>>,
    windows: Query<&Window, With<PrimaryWindow>>,
    headless: Option<Res<crate::config::HeadlessRender>>,
    mut state: Local<MarkerSyncState>,
) {
    let _perf = crate::perf::span("ui.markers.sync_markers");
    let Some(frame) = frame else {
        return;
    };
    let view = &frame.view;
    let Ok(root) = marker_queries.p0().single() else {
        return;
    };
    if !cfg.unit_markers {
        for (_, _, mut node, _) in &mut marker_queries.p1() {
            set_display(&mut node, Display::None);
        }
        // 重新打开标牌时强制重建，避免一直保持隐藏。
        state.global_key = (u64::MAX, u8::MAX, u16::MAX);
        state.last_cam_matrix = None;
        return;
    }
    let scale = cfg.marker_scale.clamp(0.6, 1.8);
    let mark_w = MARK_W * scale;
    let plate_h = PLATE_H * scale;
    let hp_h = (HP_LINE_H * scale).max(2.0);
    let pip_h = (PIP_ROW_H * scale).max(5.0);
    let pip_dot = (PIP_DOT * scale).max(3.0);
    let mark_h = plate_h + hp_h + pip_h;
    let scale_key = (scale * 100.0).round() as u16;
    // 只有场景、兵模档位或兵牌大小变化时才整体重建。
    let global_key = (view.scene_revision, cfg.model_detail as u8, scale_key);
    let rebuild_all = state.global_key != global_key;
    state.global_key = global_key;

    let roster_key = (view.revision, view.scene_revision);
    let roster_changed = rebuild_all || state.roster_key != roster_key;
    let mut spawned_any = false;
    // 本帧已排队删除的兵牌父实体。其子节点（血条/压制圆点）也会随父实体
    // 被递归删除，后面对子节点再发删除命令会触发 Bevy 的 entity 不存在 panic。
    let mut removed_markers: HashSet<Entity> = HashSet::new();

    if roster_changed {
        state.roster_key = roster_key;
        let mut existing: HashMap<(u8, String), (Entity, String, u8)> = marker_queries
            .p1()
            .iter()
            .map(|(e, m, _, _)| ((m.side, m.label.clone()), (e, m.model.clone(), m.faction)))
            .collect();
        if rebuild_all {
            for (_, (e, _, _)) in existing.drain() {
                removed_markers.insert(e);
                commands.entity(e).despawn();
            }
            state.marker_entities.clear();
        }

        let mut seen: HashSet<(u8, String)> = HashSet::with_capacity(view.units.len() + view.air_units.len());
        for u in view.units.values().chain(view.air_units.values()) {
            let k = (u.side, u.label.clone());
            if !seen.insert(k.clone()) {
                continue;
            }
            if let Some((entity, model, faction)) = existing.remove(&k) {
                if model == u.model && faction == u.faction {
                    state.marker_entities.insert(k, entity);
                    continue;
                }
                removed_markers.insert(entity);
                state.marker_entities.remove(&k);
                commands.entity(entity).despawn();
            }
            spawned_any = true;
            let team_color = crate::badges::side_color(&view.sides, u.side);
            let chip = commands
                .spawn((
                    UnitMarker {
                        side: u.side,
                        label: u.label.clone(),
                        model: u.model.clone(),
                        faction: u.faction,
                        air: u.air,
                        foot: u.foot,
                    },
                    Node {
                        position_type: PositionType::Absolute,
                        flex_direction: FlexDirection::Column,
                        align_items: AlignItems::Center,
                        row_gap: Val::Px(0.0),
                        ..default()
                    },
                    Visibility::Hidden,
                    ChildOf(root),
                ))
                .id();
            state.marker_entities.insert(k, chip);
            commands.entity(chip).with_children(|p| {
                // 压制圆点行：位于血条上方，按需生成实际数量的圆点。
                let pip_count = u.display_suppression.clamp(0, MAX_PIPS as i32) as usize;
                p.spawn((
                    MarkerPipRow {
                        side: u.side,
                        label: u.label.clone(),
                        width: mark_w,
                        height: pip_h,
                        dot: pip_dot,
                        count: pip_count,
                    },
                    Node {
                        width: Val::Px(mark_w),
                        height: Val::Px(pip_h),
                        position_type: PositionType::Relative,
                        flex_shrink: 0.0,
                        ..default()
                    },
                ))
                .with_children(|p| {
                    spawn_pips(p, pip_count, mark_w, pip_h, pip_dot);
                });
                // 顶部血条：一条按剩余 HP 比例绘制长度的粗实线。
                let max = u.max_hp.max(1);
                let ratio = (u.hp as f32 / max as f32).clamp(0.0, 1.0);
                p.spawn((
                    MarkerHpBar {
                        side: u.side,
                        label: u.label.clone(),
                    },
                    Node {
                        width: Val::Px(mark_w * ratio),
                        height: Val::Px(hp_h),
                        align_self: AlignSelf::FlexStart,
                        ..default()
                    },
                    BackgroundColor(team_color),
                ));
                // 剪影/徽章图标牌：点击兵牌本身选取单位。
                let plate_bg = Color::srgba(0.04, 0.055, 0.05, 0.88);
                p.spawn((
                    Button,
                    Interaction::default(),
                    FocusPolicy::Block,
                    MarkerButton {
                        side: u.side,
                        label: u.label.clone(),
                    },
                    Node {
                        width: Val::Px(mark_w),
                        height: Val::Px(plate_h),
                        justify_content: JustifyContent::Center,
                        align_items: AlignItems::Center,
                        border: UiRect::all(Val::Px(1.0)),
                        ..default()
                    },
                    BackgroundColor(plate_bg),
                    BorderRadius::all(Val::Px(5.0 * scale)),
                    BorderColor(team_color.with_alpha(0.72)),
                ))
                .with_children(|p| {
                    if external.is_some() {
                        p.spawn((
                            Text::new(u.label.clone()),
                            TextFont {
                                font_size: plate_h * 0.8,
                                ..default()
                            },
                            TextColor(team_color),
                        ));
                        return;
                    }
                    p.spawn((
                        ImageNode::default(),
                        BadgeRequest {
                            model: u.model.clone(),
                            side: u.side,
                            faction: u.faction,
                            detail: cfg.model_detail,
                        },
                        Node {
                            width: Val::Px((mark_w - 2.0).max(1.0)),
                            height: Val::Px((plate_h - 2.0).max(1.0)),
                            ..default()
                        },
                    ));
                });
            });
        }

        // 视图里消失的单位直接移除兵牌（播放延迟由游戏侧连续视图表达）。
        for (k, (e, _, _)) in existing.drain() {
            removed_markers.insert(e);
            state.marker_entities.remove(&k);
            commands.entity(e).despawn();
        }
        state.needs_stat_refresh = true;
    }

    let (view_w, view_h) = if let Ok(window) = windows.single() {
        (window.width(), window.height())
    } else if let Some(h) = headless.as_ref() {
        (h.width as f32, h.height as f32)
    } else {
        return;
    };
    let viewport_key = (view_w.round() as u32, view_h.round() as u32);
    let model_scales = (
        (cfg.air_scale * 100.0).round() as u16,
        (cfg.infantry_scale * 100.0).round() as u16,
        (cfg.ground_scale * 100.0).round() as u16,
    );

    let cam_info = if external.is_none() {
        let Ok((cam, gt)) = camera.single() else {
            return;
        };
        Some((cam, gt, gt.compute_matrix()))
    } else {
        None
    };

    let cam_changed = match (&cam_info, state.last_cam_matrix) {
        (Some((_, _, m)), Some(prev)) => *m != prev,
        (Some(_), None) => true,
        _ => true,
    };
    let anchors_meta_changed = !changed_anchors.is_empty();
    let transforms_changed = !changed_transforms.is_empty();
    let full_projection = rebuild_all
        || roster_changed
        || state.needs_stat_refresh
        || cam_changed
        || anchors_meta_changed
        || external.is_some()
        || state.last_viewport != viewport_key
        || state.last_proj_revision != view.revision
        || state.last_model_scales != model_scales;

    if !full_projection && !transforms_changed {
        return;
    }

    // 快速增量路径：镜头和单位属性都没变，仅少数单位移动/直升机悬浮 → 只重投影变更的几个单位，
    // 跳过全员投影、HashMap/HashSet 分配与血条/边框遍历。
    if !full_projection && transforms_changed {
        let (cam, transform, _) = cam_info.unwrap();
        let mut p1 = marker_queries.p1();
        for (anchor, tf) in &changed_transforms {
            let Some(&marker_entity) = state
                .marker_entities
                .get(&(anchor.side, anchor.label.clone()))
            else {
                continue;
            };
            let Ok((_, marker, mut node, mut vis)) = p1.get_mut(marker_entity) else {
                continue;
            };
            let Some(projected) = anchor.screen_marker(tf.translation, cam, transform, &cfg) else {
                set_display(&mut node, Display::None);
                set_visibility(&mut vis, Visibility::Hidden);
                continue;
            };
            let screen = Vec2::from_array(projected.screen);
            if screen.x < -80.0
                || screen.y < -40.0
                || screen.x > view_w + 80.0
                || screen.y > view_h + 40.0
            {
                set_display(&mut node, Display::None);
                set_visibility(&mut vis, Visibility::Hidden);
            } else {
                set_display(&mut node, Display::Flex);
                set_visibility(&mut vis, Visibility::Visible);
                let stag = (marker.label.chars().next().map(|c| c as u32).unwrap_or(0) % 4) as f32
                    * 9.0
                    * cfg.model_scale(marker.air, marker.foot);
                set_node_left(&mut node, screen.x - mark_w * 0.5);
                set_node_top(&mut node, screen.y - (mark_h + 5.0) - stag);
            }
        }
        return;
    }

    // 仅在视图版本变化或刚生成新兵牌时刷新压制圆点与引导高亮边框。
    let refresh_stats = roster_changed || state.needs_stat_refresh;
    let refresh_guide = rebuild_all
        || refresh_stats
        || state.last_guide_revision != view.revision;
    let refresh_hp = rebuild_all
        || refresh_stats
        || anchors_meta_changed
        || external.is_some();
    if !spawned_any {
        state.needs_stat_refresh = false;
    }

    state.last_viewport = viewport_key;
    state.last_proj_revision = view.revision;
    state.last_model_scales = model_scales;
    if refresh_guide {
        state.last_guide_revision = view.revision;
    }

    let anchors: &[crate::presentation::ScreenMarker] = if let Some(external) = &external {
        &external.0
    } else {
        let (cam, transform, mat) = cam_info.unwrap();
        state.last_cam_matrix = Some(mat);
        state.projected_buf.clear();
        state.projected_buf.extend(
            visuals
                .iter()
                .filter_map(|(v, tf)| v.screen_marker(tf.translation, cam, transform, &cfg)),
        );
        &state.projected_buf
    };

    let positions: HashMap<(u8, &str), &crate::presentation::ScreenMarker> = anchors
        .iter()
        .map(|m| ((m.side, m.label.as_str()), m))
        .collect();

    if refresh_guide {
        let guide: HashSet<(u8, &str)> = view
            .interaction
            .guide_markers
            .iter()
            .map(|m| (m.side, m.label.as_str()))
            .collect();
        for (button, mut node, mut bg, mut border) in &mut marker_queries.p4() {
            let on = guide.contains(&(button.side, button.label.as_str()));
            let border_width = Val::Px(if on { 3.0 } else { 1.0 });
            if node.as_ref().border.left != border_width {
                node.border = UiRect::all(border_width);
            }
            let desired_bg = if on {
                Color::srgba(0.16, 0.13, 0.06, 0.96)
            } else {
                Color::srgba(0.04, 0.055, 0.05, 0.88)
            };
            if bg.as_ref().0 != desired_bg {
                bg.0 = desired_bg;
            }
            let side_color = crate::badges::side_color(&view.sides, button.side);
            let desired_border = if on {
                Color::srgb_u8(255, 205, 90)
            } else {
                side_color.with_alpha(0.72)
            };
            if border.as_ref().0 != desired_border {
                border.0 = desired_border;
            }
        }
    }

    // 血条只依赖锚点的 HP，仅在锚点属性/名单变化时刷新，纯镜头平移/缩放完全跳过。
    if refresh_hp {
        for (bar, mut node) in &mut marker_queries.p2() {
            if let Some(anchor) = positions.get(&(bar.side, bar.label.as_str())) {
                let ratio = (anchor.hp as f32 / anchor.max_hp.max(1) as f32).clamp(0.0, 1.0);
                set_node_width(&mut node, mark_w * ratio);
            }
        }
    }

    if refresh_stats {
        // 压制圆点：仅在数量真正变化时重建子节点，静态/未变化零开销。
        let suppression: HashMap<(u8, &str), i32> = view
            .units
            .values()
            .chain(view.air_units.values())
            .map(|u| ((u.side, u.label.as_str()), u.display_suppression))
            .collect();
        for (entity, mut row, parent) in &mut marker_queries.p3() {
            // 父兵牌已在本帧排队删除：子圆点会随父实体一起消失，不要再单独删一次。
            if removed_markers.contains(&parent.parent()) {
                continue;
            }
            let count = suppression
                .get(&(row.as_ref().side, row.as_ref().label.as_str()))
                .copied()
                .unwrap_or(0)
                .clamp(0, MAX_PIPS as i32) as usize;
            if row.as_ref().count != count {
                let (w, h, dot) = (row.as_ref().width, row.as_ref().height, row.as_ref().dot);
                row.count = count;
                commands.entity(entity).despawn_related::<Children>();
                if count > 0 {
                    commands.entity(entity).with_children(|p| {
                        spawn_pips(p, count, w, h, dot);
                    });
                }
            }
        }
    }

    // 逐帧投影（仅在相机/单位/视图实际变化时执行；严格只读比较后再触发 DerefMut）。
    for (_, marker, mut node, mut vis) in &mut marker_queries.p1() {
        let Some(anchor) = positions.get(&(marker.side, marker.label.as_str())) else {
            set_display(&mut node, Display::None);
            set_visibility(&mut vis, Visibility::Hidden);
            continue;
        };
        let screen = Vec2::from_array(anchor.screen);
        if screen.x < -80.0
            || screen.y < -40.0
            || screen.x > view_w + 80.0
            || screen.y > view_h + 40.0
        {
            set_display(&mut node, Display::None);
            set_visibility(&mut vis, Visibility::Hidden);
        } else {
            set_display(&mut node, Display::Flex);
            set_visibility(&mut vis, Visibility::Visible);
            let stag = (marker.label.chars().next().map(|c| c as u32).unwrap_or(0) % 4) as f32
                * 9.0
                * cfg.model_scale(marker.air, marker.foot);
            set_node_left(&mut node, screen.x - mark_w * 0.5);
            // 血条 + 剪影图标整体挂在单位上方（不再显示字符序号）。
            set_node_top(&mut node, screen.y - (mark_h + 5.0) - stag);
        }
    }
}

/// 兵牌点击 → 通用输入事件（宿主转发给脚本层）。
pub fn marker_clicks(
    frame: Option<Res<ViewFrame>>,
    buttons: Query<(&Interaction, &MarkerButton), Changed<Interaction>>,
    mut out: EventWriter<EngineInput>,
) {
    if frame
        .map(|f| f.view.interaction.unit_pick_disabled)
        .unwrap_or(false)
    {
        return;
    }
    for (interaction, button) in &buttons {
        if *interaction == Interaction::Pressed {
            out.write(EngineInput::MarkerClick {
                side: button.side,
                label: button.label.clone(),
            });
        }
    }
}

/// 只在布局属性真正变化时写入（先通过 `as_ref()` 读取，避免触发 `Mut<Node>` 的 `DerefMut` 脏标记）。
#[inline]
fn set_display(node: &mut Mut<Node>, value: Display) {
    if node.as_ref().display != value {
        node.display = value;
    }
}

#[inline]
fn set_visibility(vis: &mut Mut<Visibility>, value: Visibility) {
    if *vis.as_ref() != value {
        **vis = value;
    }
}

#[inline]
fn px_differs(cur: Val, px: f32) -> bool {
    !matches!(cur, Val::Px(old) if (old - px).abs() < 0.5)
}

#[inline]
fn set_node_width(node: &mut Mut<Node>, px: f32) {
    if px_differs(node.as_ref().width, px) {
        node.width = Val::Px(px);
    }
}

#[inline]
fn set_node_left(node: &mut Mut<Node>, px: f32) {
    if px_differs(node.as_ref().left, px) {
        node.left = Val::Px(px);
    }
}

#[inline]
fn set_node_top(node: &mut Mut<Node>, px: f32) {
    if px_differs(node.as_ref().top, px) {
        node.top = Val::Px(px);
    }
}

/// 供测试/宿主使用的调色板辅助。
pub fn marker_color(sides: &[SideStyle], side: u8) -> Color {
    crate::badges::side_color(sides, side)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 列表变化时，兵牌父实体与其压制圆点子实体在同一条命令缓冲里被排队删除。
    /// 子实体不能再次 `despawn_related`，否则 Bevy 会在应用命令时报
    /// “entity does not exist”并中止对局。
    #[test]
    fn removing_marker_with_pips_does_not_double_despawn() {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .insert_resource(EngineConfig::default())
            .insert_resource(crate::config::HeadlessRender {
                width: 1600,
                height: 900,
                frames: 1,
                output: std::path::PathBuf::new(),
            })
            .insert_resource(ExternalMarkers::default())
            .insert_resource(ViewFrame {
                view: serde_json::from_value(serde_json::json!({
                    "revision": 2,
                    "scene_revision": 1,
                    "map": { "cols": 1, "rows": 1 },
                    "units": {}
                }))
                .unwrap(),
            })
            .add_systems(Update, sync_markers);

        let root = app.world_mut().spawn((MarkersRoot, Node::default())).id();
        let chip = app
            .world_mut()
            .spawn((
                UnitMarker {
                    side: 0,
                    label: "A".into(),
                    model: "Tank".into(),
                    faction: 0,
                    air: false,
                    foot: false,
                },
                Node::default(),
                Visibility::Hidden,
                ChildOf(root),
            ))
            .id();
        app.world_mut().spawn((
            MarkerPipRow {
                side: 0,
                label: "A".into(),
                width: 54.0,
                height: 8.0,
                dot: 5.0,
                count: 3,
            },
            Node::default(),
            ChildOf(chip),
        ));

        app.update();

        let mut query = app.world_mut().query::<&MarkerPipRow>();
        assert_eq!(query.iter(app.world()).count(), 0, "旧兵牌圆点应随父实体一起删除");
        let mut query = app.world_mut().query::<&UnitMarker>();
        assert_eq!(query.iter(app.world()).count(), 0, "消失单位的兵牌应被删除");
    }

    /// 攻击只改 HP、不改变单位名单时，血条也必须随后续锚点刷新；
    /// 不能把血条更新绑在 `roster_changed` 上，否则要等下一次点击/视图版本变化。
    #[test]
    fn hp_bar_refreshes_without_roster_change() {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .insert_resource(EngineConfig::default())
            .insert_resource(crate::config::HeadlessRender {
                width: 1600,
                height: 900,
                frames: 1,
                output: std::path::PathBuf::new(),
            })
            .insert_resource(ExternalMarkers(vec![crate::presentation::ScreenMarker {
                side: 0,
                label: "A".into(),
                screen: [100.0, 100.0],
                hp: 4,
                max_hp: 4,
            }]))
            .insert_resource(ViewFrame {
                view: serde_json::from_value(serde_json::json!({
                    "revision": 1,
                    "scene_revision": 1,
                    "map": { "cols": 1, "rows": 1 },
                    "units": {
                        "0,0": {
                            "model": "Tank", "side": 0, "pos": "0,0", "label": "A",
                            "hp": 4, "max_hp": 4
                        }
                    },
                    "interaction": {
                        "guide_markers": [{ "side": 0, "label": "A" }]
                    }
                }))
                .unwrap(),
            })
            .add_systems(Update, sync_markers);

        let root = app.world_mut().spawn((MarkersRoot, Node::default())).id();
        app.world_mut().spawn((
            UnitMarker {
                side: 0,
                label: "A".into(),
                model: "Tank".into(),
                faction: 0,
                air: false,
                foot: false,
            },
            Node::default(),
            Visibility::Hidden,
            ChildOf(root),
        ));
        app.update();
        let full_width = {
            let mut query = app.world_mut().query::<(&MarkerHpBar, &Node)>();
            let (_, node) = query.single(app.world()).unwrap();
            node.width
        };
        assert_eq!(full_width, Val::Px(MARK_W));
        // 第二帧清掉首帧生成时遗留的 `needs_stat_refresh`，进入稳定状态；
        // 新生成的兵牌按钮也在这时才能被引导高亮查询到。
        app.update();
        let mut query = app.world_mut().query::<(&MarkerButton, &BorderColor)>();
        let (_, border) = query.single(app.world()).unwrap();
        assert_eq!(border.0, Color::srgb_u8(255, 205, 90), "教程引导应高亮兵牌边框");

        // 只改锚点 HP，单位仍在、视图版本不变。
        app.world_mut().resource_mut::<ExternalMarkers>().0[0].hp = 1;
        app.update();

        let mut query = app.world_mut().query::<(&MarkerHpBar, &Node)>();
        let (_, node) = query.single(app.world()).unwrap();
        assert_eq!(node.width, Val::Px(MARK_W * 0.25), "血条应立即缩短到 1/4");
    }
}
