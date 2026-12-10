//! 声明式 UI 套件（阶段 2b）：游戏下发 widget 树 JSON，引擎实例化 Bevy UI
//! 并回传动作事件。引擎不认识任何具体界面——战斗 HUD / 主菜单全部由
//! 脚本组合（旧版 Rust 硬编码 ui crate 的替代）。
//!
//! ## 宿主接线
//!
//! - 资源 [`UiFrame`]`{tree: Option<UiTree>, revision: u64}`：宿主把脚本
//!   下发的树写入 `tree` 并 bump `revision`；引擎按 id diff 重建
//!   （无 id 的子树整体重建）。`tree = None` 清空界面。
//! - 事件 [`UiAction`]`{id, kind, payload}`：按钮 Pressed 时发出，
//!   宿主 drains 后转发脚本层。
//! - 资源 [`PointerOverUi`]：指针是否落在 UI 上（同步写入
//!   [`crate::config::PointerState`]，供 input/camera 门控）。
//! - 资源 [`templates::UiTheme`] / [`templates::TemplateLibrary`]：
//!   主题与命名模板，游戏可覆盖/扩展。
//! - UI 相机复用阶段 2a 的 HUD 自举（[`crate::markers::ensure_ui_camera`]），
//!   UI 根挂在 [`crate::markers::HudRoot`] 下；MainMenu/InGame 都可用。
//!
//! ## 协议
//!
//! [`UiTree`]`{root: UiNode}`；[`UiNode`] 见类型文档。颜色统一为
//! sRGBA `[f32; 4]`，分量 **0..=255**（与旧主题 u8 常量逐值对应）。
//! 尺寸 [`UiVal`]：数字=px、`"50%"`=percent、`"auto"`=auto。

pub mod templates;

pub use templates::{ButtonKind, TemplateLibrary, UiTheme};

use crate::config::PointerState;
use crate::markers::{HudRoot, MarkerButton};
use bevy::prelude::*;
use bevy::ui::{CalculatedClip, FocusPolicy, UiStack};
use bevy::window::{PrimaryWindow, SystemCursorIcon};
use bevy::winit::cursor::CursorIcon;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// sRGBA 颜色，分量 0..=255。
pub type UiColor = [f32; 4];

/// 构造 sRGBA 颜色（0..=255）。
pub fn rgba(r: f32, g: f32, b: f32, a: f32) -> UiColor {
    [r, g, b, a]
}

/// 协议颜色 → Bevy Color。
pub fn to_bevy(c: UiColor) -> Color {
    Color::srgba(c[0] / 255.0, c[1] / 255.0, c[2] / 255.0, c[3] / 255.0)
}

/// 尺寸值：px / percent / auto。
///
/// JSON 形式：数字（px）、`"50%"`、`"12px"`、`"auto"`，
/// 或 `{"px": 12}` / `{"percent": 50}`。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum UiVal {
    Auto,
    Px(f32),
    Percent(f32),
}

impl UiVal {
    pub fn to_bevy(self) -> Val {
        match self {
            Self::Auto => Val::Auto,
            Self::Px(v) => Val::Px(v),
            Self::Percent(v) => Val::Percent(v),
        }
    }
}

impl Serialize for UiVal {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Auto => s.serialize_str("auto"),
            Self::Px(v) => s.serialize_f32(*v),
            Self::Percent(v) => s.serialize_str(&format!("{v}%")),
        }
    }
}

impl<'de> Deserialize<'de> for UiVal {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> serde::de::Visitor<'de> for V {
            type Value = UiVal;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("number (px), \"auto\", \"N%\" or {\"px\"|\"percent\": N}")
            }
            fn visit_f64<E: serde::de::Error>(self, v: f64) -> Result<UiVal, E> {
                Ok(UiVal::Px(v as f32))
            }
            fn visit_i64<E: serde::de::Error>(self, v: i64) -> Result<UiVal, E> {
                Ok(UiVal::Px(v as f32))
            }
            fn visit_u64<E: serde::de::Error>(self, v: u64) -> Result<UiVal, E> {
                Ok(UiVal::Px(v as f32))
            }
            fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<UiVal, E> {
                let t = v.trim();
                if t.eq_ignore_ascii_case("auto") {
                    return Ok(UiVal::Auto);
                }
                if let Some(n) = t.strip_suffix('%') {
                    return n
                        .trim()
                        .parse::<f32>()
                        .map(UiVal::Percent)
                        .map_err(E::custom);
                }
                let n = t.strip_suffix("px").unwrap_or(t);
                n.trim().parse::<f32>().map(UiVal::Px).map_err(E::custom)
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(self, mut map: A) -> Result<UiVal, A::Error> {
                let key: String = map
                    .next_key()?
                    .ok_or_else(|| serde::de::Error::custom("empty UiVal map"))?;
                let v: f32 = map.next_value()?;
                match key.as_str() {
                    "px" => Ok(UiVal::Px(v)),
                    "percent" => Ok(UiVal::Percent(v)),
                    other => Err(serde::de::Error::custom(format!("unknown UiVal key {other}"))),
                }
            }
        }
        d.deserialize_any(V)
    }
}

/// 四边距离（px）。JSON 可用单数字（四边同值）或 `{left,right,top,bottom}`。
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct UiEdges {
    pub left: f32,
    pub right: f32,
    pub top: f32,
    pub bottom: f32,
}

impl UiEdges {
    pub fn all(v: f32) -> Self {
        Self { left: v, right: v, top: v, bottom: v }
    }

    /// 水平/垂直（旧 layout.rs `padding: [h, v]` 语义）。
    pub fn axes(horizontal: f32, vertical: f32) -> Self {
        Self { left: horizontal, right: horizontal, top: vertical, bottom: vertical }
    }

    pub fn to_ui_rect(self) -> UiRect {
        UiRect {
            left: Val::Px(self.left),
            right: Val::Px(self.right),
            top: Val::Px(self.top),
            bottom: Val::Px(self.bottom),
        }
    }
}

impl<'de> Deserialize<'de> for UiEdges {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize, Default)]
        #[serde(default)]
        struct Fields {
            left: Option<f32>,
            right: Option<f32>,
            top: Option<f32>,
            bottom: Option<f32>,
            all: Option<f32>,
            horizontal: Option<f32>,
            vertical: Option<f32>,
        }
        struct V;
        impl<'de> serde::de::Visitor<'de> for V {
            type Value = UiEdges;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("number (all sides) or {left,right,top,bottom}")
            }
            fn visit_f64<E: serde::de::Error>(self, v: f64) -> Result<UiEdges, E> {
                Ok(UiEdges::all(v as f32))
            }
            fn visit_i64<E: serde::de::Error>(self, v: i64) -> Result<UiEdges, E> {
                Ok(UiEdges::all(v as f32))
            }
            fn visit_u64<E: serde::de::Error>(self, v: u64) -> Result<UiEdges, E> {
                Ok(UiEdges::all(v as f32))
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(self, map: A) -> Result<UiEdges, A::Error> {
                let f = Fields::deserialize(serde::de::value::MapAccessDeserializer::new(map))?;
                // 优先级：all → horizontal/vertical → 单边。
                let mut e = UiEdges::all(f.all.unwrap_or(0.0));
                if let Some(v) = f.horizontal {
                    e.left = v;
                    e.right = v;
                }
                if let Some(v) = f.vertical {
                    e.top = v;
                    e.bottom = v;
                }
                if let Some(v) = f.left {
                    e.left = v;
                }
                if let Some(v) = f.right {
                    e.right = v;
                }
                if let Some(v) = f.top {
                    e.top = v;
                }
                if let Some(v) = f.bottom {
                    e.bottom = v;
                }
                Ok(e)
            }
        }
        d.deserialize_any(V)
    }
}

/// 边框：宽度（四边，px）+ 颜色（缺省主题 border 色）。
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiBorder {
    pub width: f32,
    pub color: Option<UiColor>,
}

impl Default for UiBorder {
    fn default() -> Self {
        Self { width: 1.0, color: None }
    }
}

/// 单轴溢出行为。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OverflowKind {
    #[default]
    Visible,
    Clip,
    Scroll,
    Hidden,
}

impl OverflowKind {
    fn to_bevy(self) -> bevy::ui::OverflowAxis {
        match self {
            Self::Visible => bevy::ui::OverflowAxis::Visible,
            Self::Clip => bevy::ui::OverflowAxis::Clip,
            Self::Scroll => bevy::ui::OverflowAxis::Scroll,
            Self::Hidden => bevy::ui::OverflowAxis::Hidden,
        }
    }
}

/// 双轴溢出。JSON 可用单字符串（两轴同值）或 `{x, y}`。
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct UiOverflow {
    pub x: OverflowKind,
    pub y: OverflowKind,
}

impl<'de> Deserialize<'de> for UiOverflow {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize, Default)]
        #[serde(default)]
        struct Fields {
            x: OverflowKind,
            y: OverflowKind,
        }
        struct V;
        impl<'de> serde::de::Visitor<'de> for V {
            type Value = UiOverflow;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("\"visible\"|\"clip\"|\"scroll\"|\"hidden\" or {x, y}")
            }
            fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<UiOverflow, E> {
                let k: OverflowKind = serde::de::Deserialize::deserialize(
                    serde::de::value::StrDeserializer::new(v),
                )?;
                Ok(UiOverflow { x: k, y: k })
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(self, map: A) -> Result<UiOverflow, A::Error> {
                let f = Fields::deserialize(serde::de::value::MapAccessDeserializer::new(map))?;
                Ok(UiOverflow { x: f.x, y: f.y })
            }
        }
        d.deserialize_any(V)
    }
}

/// Flexbox 样式（全部可选；缺省即 Bevy Node 默认值）。
///
/// 字符串枚举（未知值回退默认并告警）：
/// - `display`: flex | none
/// - `position_type`: relative | absolute
/// - `flex_direction`: row | column | row_reverse | column_reverse
/// - `justify_content`: flex_start | flex_end | center | space_between |
///   space_around | space_evenly | stretch
/// - `align_items` / `align_self`: flex_start | flex_end | center | baseline | stretch
/// - `overflow`: visible | clip | scroll | hidden（或 `{x, y}`）
///
/// `opacity`（0..=1）乘入背景/边框/文字/图片颜色的 alpha。
/// `block: true` → FocusPolicy::Block + Interaction（拦截指针，模态面板用）。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct UiStyle {
    pub display: Option<String>,
    pub position_type: Option<String>,
    pub width: Option<UiVal>,
    pub height: Option<UiVal>,
    pub min_width: Option<UiVal>,
    pub min_height: Option<UiVal>,
    pub max_width: Option<UiVal>,
    pub max_height: Option<UiVal>,
    pub left: Option<UiVal>,
    pub right: Option<UiVal>,
    pub top: Option<UiVal>,
    pub bottom: Option<UiVal>,
    pub flex_direction: Option<String>,
    pub justify_content: Option<String>,
    pub align_items: Option<String>,
    pub align_self: Option<String>,
    pub flex_grow: Option<f32>,
    pub flex_shrink: Option<f32>,
    pub flex_basis: Option<UiVal>,
    /// no_wrap | wrap | wrap_reverse。
    pub flex_wrap: Option<String>,
    /// 双轴间距（px）；row_gap/column_gap 可单独覆盖。
    pub gap: Option<f32>,
    pub row_gap: Option<f32>,
    pub column_gap: Option<f32>,
    pub padding: UiEdges,
    pub margin: UiEdges,
    pub background: Option<UiColor>,
    pub border: Option<UiBorder>,
    pub radius: Option<f32>,
    pub z_index: Option<i32>,
    pub global_z_index: Option<i32>,
    pub opacity: Option<f32>,
    pub overflow: Option<UiOverflow>,
    pub block: Option<bool>,
}

/// 文本规格。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TextSpec {
    pub content: String,
    /// 缺省 14。
    pub font_size: Option<f32>,
    /// 缺省主题 text 色。
    pub color: Option<UiColor>,
    /// 需要 assets/fonts/NotoSansSC-Bold.otf；缺失时回退 Regular。
    pub bold: Option<bool>,
    /// left | center | right。
    pub align: Option<String>,
    /// 行高（px）。
    pub line_height: Option<f32>,
}

/// 按钮动作规格（Pressed 时原样回传为 [`UiAction`] 事件）。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UiActionSpec {
    pub id: String,
    pub kind: String,
    #[serde(default)]
    pub payload: serde_json::Value,
}

/// widget 类型。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UiKind {
    /// 布局容器。
    #[default]
    Node,
    /// 文本（text 规格）。
    Text,
    /// 按钮（Interaction → UiAction；悬停增亮 ×1.18、按下 ×1.35）。
    Button,
    /// 图片（image = asset 相对路径）。
    Image,
    /// 进度条（progress 0..=1；style.background = 填充色，轨道为主题 panel_light）。
    Progress,
    /// 滚动容器（默认 x=clip/y=scroll，滚轮几何命中滚动）。
    Scroll,
    /// 小地图（读 ViewFrame：地形配色 + 迷雾压暗 + 据点 + 双方单位点 + 支援落点）。
    /// 固定像素尺寸由 style.width/height 给（缺省 282×148）。
    Minimap,
}

/// widget 树节点。
///
/// `template` 引用命名模板（见 [`templates`]）；展开后其余字段按模板
/// 参数约定消费。带 `id` 的节点在 revision 之间按 id 复用（diff），
/// 无 id 的子树整体重建。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiNode {
    pub id: Option<String>,
    pub kind: UiKind,
    pub style: UiStyle,
    pub text: Option<TextSpec>,
    pub image: Option<String>,
    pub progress: Option<f32>,
    pub action: Option<UiActionSpec>,
    pub template: Option<String>,
    /// Luau 空表无法区分数组/对象：空 map 与 null 一律接受为空序列。
    #[serde(deserialize_with = "crate::view::lenient_vec", default)]
    pub children: Vec<UiNode>,
}

impl UiNode {
    /// 空布局节点。
    pub fn node() -> Self {
        Self::default()
    }

    /// 纯文本节点。
    pub fn text(content: impl Into<String>) -> Self {
        Self {
            kind: UiKind::Text,
            text: Some(TextSpec { content: content.into(), ..default() }),
            ..default()
        }
    }

    /// 引用命名模板。
    pub fn template(name: impl Into<String>) -> Self {
        Self { template: Some(name.into()), ..default() }
    }

    pub fn with_id(mut self, id: impl Into<String>) -> Self {
        self.id = Some(id.into());
        self
    }

    pub fn with_style(mut self, style: UiStyle) -> Self {
        self.style = style;
        self
    }

    pub fn with_text(mut self, text: TextSpec) -> Self {
        self.text = Some(text);
        self
    }

    pub fn with_children(mut self, children: Vec<UiNode>) -> Self {
        self.children = children;
        self
    }

    pub fn with_action(mut self, id: impl Into<String>, kind: impl Into<String>, payload: serde_json::Value) -> Self {
        self.action = Some(UiActionSpec { id: id.into(), kind: kind.into(), payload });
        self
    }
}

/// 一帧完整 UI 树（root 通常是全屏绝对定位容器）。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiTree {
    pub root: UiNode,
}

/// 宿主 → 引擎：UI 帧。revision 变化时按 id diff 重建。
#[derive(Resource, Default)]
pub struct UiFrame {
    pub tree: Option<UiTree>,
    pub revision: u64,
}

/// 引擎 → 宿主：按钮动作（宿主 drains 转发脚本层）。
#[derive(Event, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UiAction {
    pub id: String,
    pub kind: String,
    #[serde(default)]
    pub payload: serde_json::Value,
}

/// 指针是否落在 UI 上（UiKitPlugin 每帧更新；同步写入 PointerState，
/// 供 input/camera 门控，与 [`crate::input::InputBlocked`] 配合）。
#[derive(Resource, Default)]
pub struct PointerOverUi(pub bool);

/// UI 字体（Startup 加载 assets/fonts/NotoSansSC-Regular.otf）。
#[derive(Resource, Clone)]
pub struct UiFont {
    pub regular: Handle<Font>,
    pub bold: Option<Handle<Font>>,
}

/// UI 套件根（挂在 HudRoot 下，全屏；树 root 是其唯一子节点）。
#[derive(Component)]
pub struct UiKitRoot;

/// 已实例化节点的展开后规格（diff 依据）。
#[derive(Component)]
pub struct UiSpawned {
    pub spec: UiNode,
}

/// 按钮基础色（悬停/按下增亮后恢复；旧 `ButtonBase`）。
#[derive(Component, Clone, Copy)]
pub struct UiButtonBase(pub Color);

/// 按钮动作绑定（旧 `UiButton`）。
#[derive(Component, Clone)]
pub struct UiButtonAction {
    pub spec: UiActionSpec,
}

/// 进度条填充子节点（引擎管理，不参与用户 children diff）。
#[derive(Component)]
pub struct UiProgressFill;

/// 标记可阻塞鼠标或可滚动的 UI 面板，避免 `update_pointer_over_ui` 每帧全量扫描上千个纯布局/文本/兵牌子节点。
#[derive(Component)]
struct UiPointerBlocker;

/// 小地图 widget：记录上次烘焙时的 ViewFrame.revision 与内容哈希，仅态势真正变化时重烘。
#[derive(Component)]
pub struct UiMinimap {
    pub last_revision: u64,
    pub last_content_hash: Option<u64>,
}

/// UI 套件插件：加入 [`crate::app::EnginePlugin`]；MainMenu/InGame 都可用。
pub struct UiKitPlugin;

impl Plugin for UiKitPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<UiFrame>()
            .init_resource::<UiSyncState>()
            .init_resource::<UiTheme>()
            .init_resource::<TemplateLibrary>()
            .init_resource::<PointerOverUi>()
            .add_event::<UiAction>()
            .add_systems(Startup, load_ui_font)
            .add_systems(
                Update,
                (
                    ensure_ui_kit_root,
                    sync_ui_tree,
                    sync_minimap_widgets,
                    button_interaction,
                    update_pointer_over_ui,
                    sync_cursor_icon,
                    scroll_panels,
                )
                    .chain(),
            );
    }
}

fn load_ui_font(mut commands: Commands, assets: Res<AssetServer>, root: Option<Res<crate::config::AssetRoot>>) {
    let regular = assets.load("fonts/NotoSansSC-Regular.otf");
    let bold_path = "fonts/NotoSansSC-Bold.otf";
    let bold = root
        .map(|r| r.0.join(bold_path))
        .filter(|p| p.is_file())
        .map(|_| assets.load(bold_path));
    commands.insert_resource(UiFont { regular, bold });
}

/// HudRoot 出现时挂上 UI 套件根（兵牌根 GlobalZIndex(-1)，UI 在其上）。
fn ensure_ui_kit_root(mut commands: Commands, huds: Query<Entity, Added<HudRoot>>) {
    for hud in &huds {
        commands.spawn((
            UiKitRoot,
            Node {
                position_type: PositionType::Absolute,
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                ..default()
            },
            GlobalZIndex(0),
            ChildOf(hud),
        ));
    }
}

// ---------------------------------------------------------------------------
// diff（纯函数，可单测）
// ---------------------------------------------------------------------------

/// 节点可复用：双方都有 id 且相同、kind 相同。无 id 子树整体重建。
pub fn node_reusable(old: &UiNode, new: &UiNode) -> bool {
    old.id.is_some() && old.id == new.id && old.kind == new.kind
}

/// 子节点 diff 操作（按索引配对；id 变化/缺失 → 替换）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChildDiff {
    /// 复用旧实体（规格相同则整棵子树跳过）。
    Keep { old: usize, new: usize },
    ///  despawn 旧子树 + 重新生成。
    Replace { old: usize, new: usize },
    Drop { old: usize },
    Add { new: usize },
}

/// 计算子节点 diff 序列。
pub fn diff_children(old: &[UiNode], new: &[UiNode]) -> Vec<ChildDiff> {
    let mut ops = Vec::new();
    for i in 0..old.len().max(new.len()) {
        match (old.get(i), new.get(i)) {
            (Some(o), Some(n)) => {
                if node_reusable(o, n) {
                    ops.push(ChildDiff::Keep { old: i, new: i });
                } else {
                    ops.push(ChildDiff::Replace { old: i, new: i });
                }
            }
            (Some(_), None) => ops.push(ChildDiff::Drop { old: i }),
            (None, Some(_)) => ops.push(ChildDiff::Add { new: i }),
            (None, None) => {}
        }
    }
    ops
}

// ---------------------------------------------------------------------------
// 实例化
// ---------------------------------------------------------------------------

/// 实例化数据（从资源克隆；独占系统内递归重建用）。
struct SpawnData {
    theme: UiTheme,
    font: UiFont,
}

/// 最近一次已处理的 UiFrame.revision。
#[derive(Resource, Default)]
struct UiSyncState {
    last: Option<u64>,
}

/// revision 变化时按 id diff 重建 UI（独占系统：直接 World 递归增删改）。
fn sync_ui_tree(world: &mut World) {
    let _perf = crate::perf::span("ui.sync_ui_tree");
    let revision = world.resource::<UiFrame>().revision;
    if world.resource::<UiSyncState>().last == Some(revision) {
        return;
    }
    let Some(font) = world.get_resource::<UiFont>().cloned() else {
        return;
    };
    let kits: Vec<Entity> = world
        .query_filtered::<Entity, With<UiKitRoot>>()
        .iter(world)
        .collect();
    if kits.len() != 1 {
        return;
    }
    let kit = kits[0];
    let theme = world.resource::<UiTheme>().clone();
    let templates = world.resource::<TemplateLibrary>().clone();
    let tree = world.resource::<UiFrame>().tree.clone();
    let expanded = match tree {
        None => None,
        Some(tree) => match templates.expand(&tree.root, &theme) {
            Ok(node) => Some(node),
            Err(e) => {
                warn!("UiTree 模板展开失败（revision {revision}）：{e}");
                None
            }
        },
    };
    let data = SpawnData { theme, font };
    let new_children: Vec<UiNode> = expanded.into_iter().collect();
    reconcile(world, &data, kit, &new_children);
    world.resource_mut::<UiSyncState>().last = Some(revision);
}

/// 按 diff 序列重建/更新 parent 的子节点，并保持顺序。
fn reconcile(world: &mut World, data: &SpawnData, parent: Entity, new_children: &[UiNode]) {
    let current: Vec<Entity> = world
        .get::<Children>(parent)
        .map(|ch| ch.iter().collect())
        .unwrap_or_default();
    // 引擎管理的子节点（进度条填充）不参与用户 children diff，但保留顺序。
    let managed: Vec<Entity> = current
        .iter()
        .copied()
        .filter(|e| world.get::<UiSpawned>(*e).is_none())
        .collect();
    let old: Vec<(Entity, UiNode)> = current
        .iter()
        .copied()
        .filter_map(|e| world.get::<UiSpawned>(e).map(|s| (e, s.spec.clone())))
        .collect();
    let old_specs: Vec<UiNode> = old.iter().map(|(_, s)| s.clone()).collect();
    let mut ordered: Vec<Entity> = Vec::new();
    for op in diff_children(&old_specs, new_children) {
        match op {
            ChildDiff::Keep { old: i, new: j } => {
                let (e, spec) = &old[i];
                if spec != &new_children[j] {
                    apply_components(world, data, *e, &new_children[j]);
                    if new_children[j].kind == UiKind::Progress {
                        sync_progress(world, data, *e, &new_children[j]);
                    }
                    reconcile(world, data, *e, &new_children[j].children);
                }
                ordered.push(*e);
            }
            ChildDiff::Replace { old: i, new: j } => {
                world.despawn(old[i].0);
                ordered.push(spawn_node(world, data, parent, &new_children[j]));
            }
            ChildDiff::Drop { old: i } => {
                world.despawn(old[i].0);
            }
            ChildDiff::Add { new: j } => {
                ordered.push(spawn_node(world, data, parent, &new_children[j]));
            }
        }
    }
    let mut final_order = managed;
    final_order.extend(ordered.iter().copied());
    if current != final_order {
        world.entity_mut(parent).replace_children(&final_order);
    }
}

fn spawn_node(world: &mut World, data: &SpawnData, parent: Entity, node: &UiNode) -> Entity {
    let e = world
        .spawn((ChildOf(parent), UiSpawned { spec: node.clone() }))
        .id();
    apply_components(world, data, e, node);
    if node.kind == UiKind::Progress {
        sync_progress(world, data, e, node);
    }
    for child in &node.children {
        spawn_node(world, data, e, child);
    }
    e
}

/// 把展开后的节点规格写入实体组件（spawn 与更新共用）。
fn apply_components(world: &mut World, data: &SpawnData, entity: Entity, node: &UiNode) {
    let style = &node.style;
    let opacity = style.opacity.unwrap_or(1.0).clamp(0.0, 1.0);
    let interactive =
        node.kind == UiKind::Button || node.action.is_some() || style.block == Some(true);

    let mut bn = build_node(style, node.kind);
    if node.kind == UiKind::Progress {
        bn.overflow = bevy::ui::Overflow::clip();
    }
    // 背景：Progress 轨道固定主题 panel_light；填充色走 style.background。
    let bg = if node.kind == UiKind::Progress {
        Some(data.theme.panel_light)
    } else {
        style.background
    };
    let bg_color = bg
        .map(|c| to_bevy(with_opacity(c, opacity)))
        .unwrap_or(Color::NONE);
    let border_color = style
        .border
        .and_then(|b| b.color)
        .unwrap_or(data.theme.border);
    let border_color = to_bevy(with_opacity(border_color, opacity));
    let image = if node.kind == UiKind::Image {
        node.image
            .as_ref()
            .map(|p| world.resource::<AssetServer>().load(p))
    } else {
        None
    };
    // 小地图光栅需在借用实体前烘焙（Assets<Image> 与实体借用冲突）。
    let minimap = if node.kind == UiKind::Minimap {
        let (raster, rev, hash) = world
            .get_resource::<crate::ViewFrame>()
            .map(|f| {
                (
                    crate::map_images::build_minimap_image(&f.view),
                    f.view.revision,
                    Some(minimap_content_hash(&f.view)),
                )
            })
            .unwrap_or_else(|| (placeholder_minimap(), 0, None));
        let handle = world.resource_mut::<Assets<Image>>().add(raster);
        Some((handle, rev, hash))
    } else {
        None
    };

    let blocks_pointer = interactive || bn.overflow.y == bevy::ui::OverflowAxis::Scroll;
    let mut ec = world.entity_mut(entity);
    ec.insert(bn);
    if blocks_pointer {
        ec.insert(UiPointerBlocker);
    } else {
        ec.remove::<UiPointerBlocker>();
    }
    ec.insert(BackgroundColor(bg_color));
    ec.insert(BorderColor(border_color));
    ec.insert(BorderRadius::all(Val::Px(style.radius.unwrap_or(0.0))));
    if let Some(z) = style.z_index {
        ec.insert(ZIndex(z));
    }
    if let Some(z) = style.global_z_index {
        ec.insert(GlobalZIndex(z));
    }

    if interactive {
        ec.insert(FocusPolicy::Block);
        if ec.get::<Interaction>().is_none() {
            ec.insert(Interaction::default());
        }
        ec.insert(UiButtonBase(bg_color));
    } else {
        ec.insert(FocusPolicy::Pass);
        ec.remove::<(Button, Interaction, UiButtonBase, UiButtonAction)>();
    }
    if node.kind == UiKind::Button {
        ec.insert(Button);
    }
    match &node.action {
        Some(spec) if interactive => {
            ec.insert(UiButtonAction { spec: spec.clone() });
        }
        _ => {
            ec.remove::<UiButtonAction>();
        }
    }

    // 文本：Text 节点必带；其他 kind（如 Button）带 text 规格时也在本实体
    // 上渲染文字（Bevy 允许 Text 与 Node/Button 同实体）。
    if node.kind == UiKind::Text || node.text.is_some() {
        let t = node.text.clone().unwrap_or_default();
        let font = if t.bold == Some(true) {
            data.font.bold.clone().unwrap_or_else(|| data.font.regular.clone())
        } else {
            data.font.regular.clone()
        };
        let color = to_bevy(with_opacity(t.color.unwrap_or(data.theme.text), opacity));
        ec.insert((
            Text::new(t.content),
            TextFont {
                font,
                font_size: t.font_size.unwrap_or(14.0),
                line_height: t
                    .line_height
                    .map(bevy::text::LineHeight::Px)
                    .unwrap_or_default(),
                ..default()
            },
            TextColor(color),
            TextLayout::new_with_justify(justify_text(t.align.as_deref().unwrap_or("left"))),
        ));
    } else {
        ec.remove::<(Text, TextFont, TextColor, TextLayout)>();
    }
    if node.kind == UiKind::Image {
        if let Some(handle) = image {
            let mut image = bevy::ui::widget::ImageNode::new(handle);
            image.color = Color::srgba(1.0, 1.0, 1.0, opacity);
            ec.insert(image);
        }
    }
    if let Some((handle, rev, hash)) = minimap {
        ec.insert((
            bevy::ui::widget::ImageNode::new(handle),
            UiMinimap {
                last_revision: rev,
                last_content_hash: hash,
            },
        ));
    }
    ec.insert(UiSpawned { spec: node.clone() });
}

/// 进度条填充子节点（宽度 = progress × 100%）。
fn sync_progress(world: &mut World, data: &SpawnData, entity: Entity, node: &UiNode) {
    let p = node.progress.unwrap_or(0.0).clamp(0.0, 1.0);
    let opacity = node.style.opacity.unwrap_or(1.0).clamp(0.0, 1.0);
    let fill = node.style.background.unwrap_or(data.theme.accent);
    let fill_color = to_bevy(with_opacity(fill, opacity));
    let radius = node.style.radius.unwrap_or(0.0);
    let existing = world
        .get::<Children>(entity)
        .and_then(|ch| ch.iter().find(|c| world.get::<UiProgressFill>(*c).is_some()));
    let style = Node {
        width: Val::Percent(p * 100.0),
        height: Val::Percent(100.0),
        ..default()
    };
    if let Some(fill_entity) = existing {
        world.entity_mut(fill_entity).insert((
            style,
            BackgroundColor(fill_color),
            BorderRadius::all(Val::Px(radius)),
        ));
    } else {
        world.spawn((
            style,
            BackgroundColor(fill_color),
            BorderRadius::all(Val::Px(radius)),
            UiProgressFill,
            ChildOf(entity),
        ));
    }
}

/// 无 ViewFrame 时的小地图占位（深色底）。
fn placeholder_minimap() -> Image {
    Image::new_fill(
        bevy::render::render_resource::Extent3d {
            width: 282,
            height: 148,
            depth_or_array_layers: 1,
        },
        bevy::render::render_resource::TextureDimension::D2,
        &[8, 12, 16, 255],
        bevy::render::render_resource::TextureFormat::Rgba8UnormSrgb,
        bevy::asset::RenderAssetUsages::default(),
    )
}

fn minimap_content_hash(view: &crate::view::WorldView) -> u64 {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};
    let mut h = DefaultHasher::new();
    view.scene_revision.hash(&mut h);
    view.test_mode.hash(&mut h);
    view.fog.reveal_all.hash(&mut h);
    view.fog.terrain.len().hash(&mut h);
    for hex in &view.fog.terrain {
        hex.q.hash(&mut h);
        hex.r.hash(&mut h);
    }
    view.units.len().hash(&mut h);
    for (hex, u) in &view.units {
        hex.q.hash(&mut h);
        hex.r.hash(&mut h);
        u.side.hash(&mut h);
        u.visible.hash(&mut h);
    }
    view.air_units.len().hash(&mut h);
    for (hex, u) in &view.air_units {
        hex.q.hash(&mut h);
        hex.r.hash(&mut h);
        u.side.hash(&mut h);
        u.visible.hash(&mut h);
    }
    view.keypoints.len().hash(&mut h);
    for kp in &view.keypoints {
        kp.hex.q.hash(&mut h);
        kp.hex.r.hash(&mut h);
        kp.owner.hash(&mut h);
    }
    view.support_markers.len().hash(&mut h);
    for sm in &view.support_markers {
        sm.hex.q.hash(&mut h);
        sm.hex.r.hash(&mut h);
        sm.side.hash(&mut h);
    }
    h.finish()
}

/// ViewFrame.revision 变化时先比对小地图态势哈希，仅当单位/迷雾/据点/支援落点真正变化时才原位重绘纹理。
/// 指针停在可点击的声明式按钮或兵牌上时显示手形；离开后恢复默认。
/// 兵牌是 markers 自己的 Button + Interaction，声明式按钮则是 UiButtonAction。
fn sync_cursor_icon(
    mut commands: Commands,
    windows: Query<Entity, With<PrimaryWindow>>,
    icons: Query<&CursorIcon>,
    clickable: Query<
        (&Interaction, Option<&MarkerButton>),
        Or<(With<UiButtonAction>, With<MarkerButton>)>,
    >,
    changed_clickable: Query<
        (),
        (
            Or<(With<UiButtonAction>, With<MarkerButton>)>,
            Or<(Changed<Interaction>, Added<UiButtonAction>, Added<MarkerButton>)>,
        ),
    >,
    frame: Option<Res<crate::ViewFrame>>,
    mut last_marker_pick: Local<Option<bool>>,
) {
    // 招募/部署面板打开时兵牌不可选，也不再显示手形；声明式按钮仍可点击。
    let marker_pick = frame
        .map(|f| !f.view.interaction.unit_pick_disabled)
        .unwrap_or(true);
    if changed_clickable.is_empty() && *last_marker_pick == Some(marker_pick) {
        return;
    }
    *last_marker_pick = Some(marker_pick);
    let hovered = clickable.iter().any(|(i, marker)| {
        matches!(i, Interaction::Hovered | Interaction::Pressed)
            && (marker.is_none() || marker_pick)
    });
    let want = CursorIcon::System(if hovered {
        SystemCursorIcon::Pointer
    } else {
        SystemCursorIcon::Default
    });
    for entity in &windows {
        if icons.get(entity).map(|c| *c != want).unwrap_or(true) {
            commands.entity(entity).insert(want.clone());
        }
    }
}

fn sync_minimap_widgets(
    mut images: ResMut<Assets<Image>>,
    frame: Option<Res<crate::ViewFrame>>,
    mut q: Query<(&mut bevy::ui::widget::ImageNode, &mut UiMinimap)>,
    mut cache: Local<crate::map_images::MinimapCache>,
) {
    let Some(frame) = frame else {
        return;
    };
    let mut computed_hash: Option<u64> = None;
    for (mut node, mut mm) in &mut q {
        if mm.last_revision == frame.view.revision {
            continue;
        }
        mm.last_revision = frame.view.revision;
        let hash = *computed_hash.get_or_insert_with(|| minimap_content_hash(&frame.view));
        if mm.last_content_hash == Some(hash) {
            continue;
        }
        mm.last_content_hash = Some(hash);
        if let Some(img) = images.get_mut(&node.image) {
            if let Some(data) = img.data.as_mut() {
                cache.render_into(&frame.view, data);
                continue;
            }
        }
        node.image = images.add(crate::map_images::build_minimap_image(&frame.view));
    }
}

/// 协议样式 → Bevy Node。
fn build_node(style: &UiStyle, kind: UiKind) -> Node {
    let overflow = style.overflow.map(|o| bevy::ui::Overflow {
        x: o.x.to_bevy(),
        y: o.y.to_bevy(),
    });
    Node {
        display: match style.display.as_deref() {
            Some("none") => Display::None,
            _ => Display::Flex,
        },
        position_type: match style.position_type.as_deref() {
            Some("absolute") => PositionType::Absolute,
            _ => PositionType::Relative,
        },
        width: style
            .width
            .map(UiVal::to_bevy)
            .unwrap_or(if kind == UiKind::Minimap { Val::Px(282.0) } else { Val::Auto }),
        height: style
            .height
            .map(UiVal::to_bevy)
            .unwrap_or(if kind == UiKind::Minimap { Val::Px(148.0) } else { Val::Auto }),
        min_width: style.min_width.map(UiVal::to_bevy).unwrap_or(Val::Auto),
        min_height: style.min_height.map(UiVal::to_bevy).unwrap_or(Val::Auto),
        max_width: style.max_width.map(UiVal::to_bevy).unwrap_or(Val::Auto),
        max_height: style.max_height.map(UiVal::to_bevy).unwrap_or(Val::Auto),
        left: style.left.map(UiVal::to_bevy).unwrap_or(Val::Auto),
        right: style.right.map(UiVal::to_bevy).unwrap_or(Val::Auto),
        top: style.top.map(UiVal::to_bevy).unwrap_or(Val::Auto),
        bottom: style.bottom.map(UiVal::to_bevy).unwrap_or(Val::Auto),
        flex_direction: flex_direction(style.flex_direction.as_deref().unwrap_or("row")),
        justify_content: justify_content(style.justify_content.as_deref().unwrap_or("default")),
        align_items: align_items(style.align_items.as_deref().unwrap_or("default")),
        align_self: align_self(style.align_self.as_deref().unwrap_or("auto")),
        flex_grow: style.flex_grow.unwrap_or(0.0),
        flex_shrink: style.flex_shrink.unwrap_or(1.0),
        flex_basis: style.flex_basis.map(UiVal::to_bevy).unwrap_or(Val::Auto),
        flex_wrap: match style.flex_wrap.as_deref() {
            Some("wrap") => bevy::ui::FlexWrap::Wrap,
            Some("wrap_reverse") => bevy::ui::FlexWrap::WrapReverse,
            _ => bevy::ui::FlexWrap::NoWrap,
        },
        row_gap: Val::Px(style.row_gap.or(style.gap).unwrap_or(0.0)),
        column_gap: Val::Px(style.column_gap.or(style.gap).unwrap_or(0.0)),
        padding: style.padding.to_ui_rect(),
        margin: style.margin.to_ui_rect(),
        border: UiRect::all(Val::Px(style.border.map(|b| b.width).unwrap_or(0.0))),
        overflow: overflow.unwrap_or(match kind {
            UiKind::Scroll => bevy::ui::Overflow {
                x: bevy::ui::OverflowAxis::Clip,
                y: bevy::ui::OverflowAxis::Scroll,
            },
            _ => bevy::ui::Overflow::visible(),
        }),
        ..default()
    }
}

fn flex_direction(s: &str) -> FlexDirection {
    match s {
        "row" => FlexDirection::Row,
        "column" => FlexDirection::Column,
        "row_reverse" => FlexDirection::RowReverse,
        "column_reverse" => FlexDirection::ColumnReverse,
        other => {
            warn!("未知 flex_direction: {other}");
            FlexDirection::Row
        }
    }
}

fn justify_content(s: &str) -> JustifyContent {
    match s {
        "default" => JustifyContent::Default,
        "flex_start" | "start" => JustifyContent::FlexStart,
        "flex_end" | "end" => JustifyContent::FlexEnd,
        "center" => JustifyContent::Center,
        "space_between" => JustifyContent::SpaceBetween,
        "space_around" => JustifyContent::SpaceAround,
        "space_evenly" => JustifyContent::SpaceEvenly,
        "stretch" => JustifyContent::Stretch,
        other => {
            warn!("未知 justify_content: {other}");
            JustifyContent::Default
        }
    }
}

fn align_items(s: &str) -> AlignItems {
    match s {
        "default" => AlignItems::Default,
        "flex_start" | "start" => AlignItems::FlexStart,
        "flex_end" | "end" => AlignItems::FlexEnd,
        "center" => AlignItems::Center,
        "baseline" => AlignItems::Baseline,
        "stretch" => AlignItems::Stretch,
        other => {
            warn!("未知 align_items: {other}");
            AlignItems::Default
        }
    }
}

fn align_self(s: &str) -> AlignSelf {
    match s {
        "auto" => AlignSelf::Auto,
        "flex_start" | "start" => AlignSelf::FlexStart,
        "flex_end" | "end" => AlignSelf::FlexEnd,
        "center" => AlignSelf::Center,
        "baseline" => AlignSelf::Baseline,
        "stretch" => AlignSelf::Stretch,
        other => {
            warn!("未知 align_self: {other}");
            AlignSelf::Auto
        }
    }
}

fn justify_text(s: &str) -> JustifyText {
    match s {
        "center" => JustifyText::Center,
        "right" => JustifyText::Right,
        _ => JustifyText::Left,
    }
}

/// alpha 乘以 opacity（0..=1）。
pub fn with_opacity(c: UiColor, opacity: f32) -> UiColor {
    [c[0], c[1], c[2], c[3] * opacity]
}

/// 悬停/按下增亮（旧 button_interaction 逐值：×1.18 / ×1.35，clamp 1）。
pub fn brighten(base: Color, factor: f32) -> Color {
    let s = base.to_srgba();
    Color::srgba(
        (s.red * factor).min(1.0),
        (s.green * factor).min(1.0),
        (s.blue * factor).min(1.0),
        s.alpha,
    )
}

/// 按钮交互：Pressed 发 UiAction + 增亮 ×1.35；Hovered ×1.18；None 恢复。
fn button_interaction(
    mut q: Query<
        (&Interaction, &UiButtonAction, &mut BackgroundColor, Option<&UiButtonBase>),
        Changed<Interaction>,
    >,
    mut actions: EventWriter<UiAction>,
) {
    let _perf = crate::perf::span("ui.button_interaction");
    for (interaction, button, mut bg, base) in &mut q {
        match *interaction {
            Interaction::Pressed => {
                if let Some(base) = base {
                    bg.0 = brighten(base.0, 1.35);
                }
                actions.write(UiAction {
                    id: button.spec.id.clone(),
                    kind: button.spec.kind.clone(),
                    payload: button.spec.payload.clone(),
                });
            }
            Interaction::Hovered => {
                if let Some(base) = base {
                    bg.0 = brighten(base.0, 1.18);
                }
            }
            Interaction::None => {
                if let Some(base) = base {
                    bg.0 = base.0;
                }
            }
        }
    }
}

/// 判断物理像素坐标是否落在 UI 节点可见矩形（含裁剪区）内。
fn node_contains_physical_point(
    node: &ComputedNode,
    transform: &GlobalTransform,
    clip: Option<&CalculatedClip>,
    point: Vec2,
) -> bool {
    let size = node.size();
    if size.x <= 0.0 || size.y <= 0.0 {
        return false;
    }
    let rect = Rect::from_center_size(transform.translation().truncate(), size);
    let visible = clip.map(|c| rect.intersect(c.clip)).unwrap_or(rect);
    visible.contains(point)
}

#[derive(Default)]
struct PointerUiCache {
    last_cursor: Option<Vec2>,
    last_ui_rev: u64,
    initialized: bool,
}

/// 更新 PointerOverUi / PointerState（旧 update_pointer 逐值移植；空闲帧 O(1) 跳过，
/// 仅扫描带 `UiPointerBlocker` 的可阻塞/滚动面板，避免遍历上千个纯布局/文本/兵牌子节点）。
#[allow(clippy::too_many_arguments)]
fn update_pointer_over_ui(
    mut over_res: ResMut<PointerOverUi>,
    mut pointer: ResMut<PointerState>,
    ui_frame: Res<UiFrame>,
    windows: Query<&Window, With<PrimaryWindow>>,
    interactions: Query<&Interaction, With<Node>>,
    changed_interactions: Query<(), (With<Node>, Changed<Interaction>)>,
    panels: Query<
        (
            &Node,
            &ComputedNode,
            &GlobalTransform,
            Option<&InheritedVisibility>,
            Option<&CalculatedClip>,
            Option<&FocusPolicy>,
        ),
        With<UiPointerBlocker>,
    >,
    changed_panels: Query<
        (),
        (
            With<UiPointerBlocker>,
            Or<(Changed<Node>, Changed<ComputedNode>, Changed<GlobalTransform>)>,
        ),
    >,
    mut cache: Local<PointerUiCache>,
) {
    let _perf = crate::perf::span("ui.pointer");
    let cursor = windows
        .iter()
        .next()
        .and_then(|w| w.physical_cursor_position());
    if cache.initialized
        && cache.last_cursor == cursor
        && cache.last_ui_rev == ui_frame.revision
        && changed_interactions.is_empty()
        && changed_panels.is_empty()
    {
        return;
    }
    cache.initialized = true;
    cache.last_cursor = cursor;
    cache.last_ui_rev = ui_frame.revision;

    let mut over = interactions.iter().any(|i| !matches!(i, Interaction::None));
    if !over {
        if let Some(cursor) = cursor {
            over = panels
                .iter()
                .any(|(style, node, transform, vis, clip, focus)| {
                    if style.display == Display::None || vis.is_some_and(|v| !v.get()) {
                        return false;
                    }
                    let blocks = style.overflow.y == bevy::ui::OverflowAxis::Scroll
                        || matches!(focus, Some(FocusPolicy::Block));
                    blocks && node_contains_physical_point(node, transform, clip, cursor)
                });
        }
    }
    if over_res.as_ref().0 != over {
        over_res.0 = over;
    }
    if pointer.as_ref().over_ui != over {
        pointer.over_ui = over;
    }
}

/// 通用滚轮滚动（旧 scroll_panels 逐值移植）：按 UiStack 几何命中定位
/// 鼠标下最上层可见节点，沿 ChildOf 向上找最近可滚动祖先。
#[allow(clippy::too_many_arguments)]
fn scroll_panels(
    mut wheel: EventReader<bevy::input::mouse::MouseWheel>,
    windows: Query<&Window, With<PrimaryWindow>>,
    ui_stack: Option<Res<UiStack>>,
    ui_nodes: Query<(
        &ComputedNode,
        &GlobalTransform,
        Option<&Node>,
        Option<&InheritedVisibility>,
        Option<&CalculatedClip>,
        Option<&FocusPolicy>,
    )>,
    interactions: Query<(Entity, &Interaction)>,
    parents: Query<&ChildOf>,
    scrollable: Query<(Entity, Option<&Node>), With<ScrollPosition>>,
    mut offsets: Query<&mut ScrollPosition>,
) {
    let mut delta = 0.0;
    for ev in wheel.read() {
        delta += match ev.unit {
            bevy::input::mouse::MouseScrollUnit::Line => ev.y * 72.0,
            bevy::input::mouse::MouseScrollUnit::Pixel => ev.y * 2.5,
        };
    }
    if delta == 0.0 {
        return;
    }

    let is_scrollable_node = |entity: Entity| -> bool {
        scrollable
            .get(entity)
            .map(|(_, style)| style.is_none_or(|n| n.overflow.y == bevy::ui::OverflowAxis::Scroll))
            .unwrap_or(false)
    };

    let try_scroll = |entity: Entity,
                      ui_nodes: &Query<(
        &ComputedNode,
        &GlobalTransform,
        Option<&Node>,
        Option<&InheritedVisibility>,
        Option<&CalculatedClip>,
        Option<&FocusPolicy>,
    )>,
                      offsets: &mut Query<&mut ScrollPosition>|
     -> bool {
        if !is_scrollable_node(entity) {
            return false;
        }
        let Ok(mut offset) = offsets.get_mut(entity) else {
            return false;
        };
        let max = ui_nodes
            .get(entity)
            .map(|(node, ..)| {
                ((node.content_size().y - node.size().y) * node.inverse_scale_factor).max(0.0)
            })
            .unwrap_or(f32::MAX);
        if max <= 0.0 {
            return false;
        }
        offset.offset_y = (offset.offset_y - delta).clamp(0.0, max);
        true
    };

    if let (Some(ui_stack), Some(cursor)) = (
        ui_stack.as_deref(),
        windows
            .iter()
            .next()
            .and_then(|w| w.physical_cursor_position()),
    ) {
        for &entity in ui_stack.uinodes.iter().rev() {
            let Ok((node, transform, style, vis, clip, focus)) = ui_nodes.get(entity) else {
                continue;
            };
            if vis.is_some_and(|v| !v.get()) || style.is_some_and(|s| s.display == Display::None) {
                continue;
            }
            if !node_contains_physical_point(node, transform, clip, cursor) {
                continue;
            }
            let mut current = entity;
            loop {
                if try_scroll(current, &ui_nodes, &mut offsets) {
                    return;
                }
                let Ok(parent) = parents.get(current) else {
                    break;
                };
                current = parent.parent();
            }
            if matches!(focus, Some(FocusPolicy::Block)) {
                return;
            }
        }
        return;
    }

    // 无窗口/UiStack 的最小化测试环境回退路径。
    let mut targets: Vec<Entity> = Vec::new();
    for (entity, interaction) in interactions.iter() {
        if !matches!(interaction, Interaction::Hovered | Interaction::Pressed) {
            continue;
        }
        let mut current = entity;
        loop {
            if is_scrollable_node(current) {
                if !targets.contains(&current) {
                    targets.push(current);
                }
                break;
            }
            let Ok(parent) = parents.get(current) else {
                break;
            };
            current = parent.parent();
        }
    }
    for entity in targets {
        try_scroll(entity, &ui_nodes, &mut offsets);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ui_val_json_forms_roundtrip() {
        let cases = [
            ("12", UiVal::Px(12.0)),
            ("12.5", UiVal::Px(12.5)),
            ("\"auto\"", UiVal::Auto),
            ("\"50%\"", UiVal::Percent(50.0)),
            ("\"12px\"", UiVal::Px(12.0)),
            ("{\"px\": 7}", UiVal::Px(7.0)),
            ("{\"percent\": 66}", UiVal::Percent(66.0)),
        ];
        for (json, expected) in cases {
            let v: UiVal = serde_json::from_str(json).unwrap();
            assert_eq!(v, expected, "json={json}");
        }
        assert_eq!(serde_json::to_string(&UiVal::Px(3.0)).unwrap(), "3.0");
        assert_eq!(serde_json::to_string(&UiVal::Auto).unwrap(), "\"auto\"");
        assert_eq!(
            serde_json::to_string(&UiVal::Percent(50.0)).unwrap(),
            "\"50%\""
        );
        assert_eq!(UiVal::Percent(50.0).to_bevy(), Val::Percent(50.0));
        assert_eq!(UiVal::Auto.to_bevy(), Val::Auto);
    }

    #[test]
    fn ui_edges_shorthand_and_fields() {
        let e: UiEdges = serde_json::from_str("10").unwrap();
        assert_eq!(e, UiEdges::all(10.0));
        let e: UiEdges =
            serde_json::from_str(r#"{"left":1,"right":2,"top":3,"bottom":4}"#).unwrap();
        assert_eq!(e, UiEdges { left: 1.0, right: 2.0, top: 3.0, bottom: 4.0 });
        let e: UiEdges = serde_json::from_str(r#"{"horizontal":8,"vertical":3}"#).unwrap();
        assert_eq!(e, UiEdges::axes(8.0, 3.0));
        let e: UiEdges = serde_json::from_str(r#"{"all":5,"top":9}"#).unwrap();
        assert_eq!(e, UiEdges { left: 5.0, right: 5.0, top: 9.0, bottom: 5.0 });
    }

    #[test]
    fn overflow_json_forms() {
        let o: UiOverflow = serde_json::from_str("\"scroll\"").unwrap();
        assert_eq!(o, UiOverflow { x: OverflowKind::Scroll, y: OverflowKind::Scroll });
        let o: UiOverflow = serde_json::from_str(r#"{"x":"clip","y":"scroll"}"#).unwrap();
        assert_eq!(o.x, OverflowKind::Clip);
        assert_eq!(o.y, OverflowKind::Scroll);
    }

    #[test]
    fn full_tree_json_roundtrip() {
        let json = serde_json::json!({
            "root": {
                "id": "root",
                "kind": "node",
                "style": {
                    "position_type": "absolute",
                    "width": "100%", "height": "100%",
                    "flex_direction": "column",
                    "justify_content": "center", "align_items": "center",
                    "gap": 8, "padding": {"left": 1, "right": 2, "top": 3, "bottom": 4},
                    "margin": 5,
                    "background": [12, 18, 24, 235],
                    "border": {"width": 1, "color": [70, 92, 108, 160]},
                    "radius": 6, "z_index": 3, "opacity": 0.9,
                    "overflow": {"x": "clip", "y": "scroll"},
                    "block": true
                },
                "children": [
                    {"kind": "text", "text": {"content": "中文", "font_size": 16,
                        "color": [217, 226, 234, 255], "bold": true, "align": "center",
                        "line_height": 22.0}},
                    {"kind": "button", "id": "b",
                        "text": {"content": "按钮"},
                        "action": {"id": "b", "kind": "ui.click", "payload": {"x": 1}}},
                    {"kind": "image", "image": "buildings/preview.png",
                        "style": {"width": 160, "height": 100}},
                    {"kind": "progress", "progress": 0.45,
                        "style": {"background": [104, 196, 128, 255], "height": 8}},
                    {"kind": "scroll", "style": {"height": 120},
                        "children": [{"kind": "text", "text": {"content": "行"}}]},
                    {"template": "chip", "text": {"content": "标签"}}
                ]
            }
        });
        let tree: UiTree = serde_json::from_value(json.clone()).unwrap();
        let root = &tree.root;
        assert_eq!(root.style.background, Some([12.0, 18.0, 24.0, 235.0]));
        assert_eq!(root.style.padding, UiEdges { left: 1.0, right: 2.0, top: 3.0, bottom: 4.0 });
        assert_eq!(root.style.margin, UiEdges::all(5.0));
        assert_eq!(root.style.block, Some(true));
        assert_eq!(root.children[0].kind, UiKind::Text);
        assert_eq!(root.children[1].kind, UiKind::Button);
        assert_eq!(root.children[2].kind, UiKind::Image);
        assert_eq!(root.children[3].kind, UiKind::Progress);
        assert_eq!(root.children[4].kind, UiKind::Scroll);
        assert_eq!(root.children[5].template.as_deref(), Some("chip"));
        let action = root.children[1].action.as_ref().unwrap();
        assert_eq!(action.payload, serde_json::json!({"x": 1}));
        // 序列化回 JSON 再解析保持等价。
        let back = serde_json::to_value(&tree).unwrap();
        let tree2: UiTree = serde_json::from_value(back).unwrap();
        assert_eq!(tree, tree2);
    }

    #[test]
    fn defaults_parse_from_empty_object() {
        let node: UiNode = serde_json::from_str("{}").unwrap();
        assert_eq!(node.kind, UiKind::Node);
        assert_eq!(node, UiNode::default());
        let tree: UiTree = serde_json::from_str("{}").unwrap();
        assert_eq!(tree.root, UiNode::default());
    }

    #[test]
    fn minimap_kind_parses_and_defaults_size() {
        let node: UiNode =
            serde_json::from_str(r#"{"kind":"minimap","style":{"width":282,"height":148}}"#)
                .unwrap();
        assert_eq!(node.kind, UiKind::Minimap);
        let n = build_node(&node.style, UiKind::Minimap);
        assert_eq!(n.width, Val::Px(282.0));
        assert_eq!(n.height, Val::Px(148.0));
        // 缺省尺寸 282×148。
        let d = build_node(&UiStyle::default(), UiKind::Minimap);
        assert_eq!(d.width, Val::Px(282.0));
        assert_eq!(d.height, Val::Px(148.0));
    }

    #[test]
    fn reusable_requires_matching_id_and_kind() {
        let a = UiNode::node().with_id("x");
        let b = UiNode::node().with_id("x");
        assert!(node_reusable(&a, &b));
        let c = UiNode::node().with_id("y");
        assert!(!node_reusable(&a, &c));
        // 无 id → 整体重建。
        assert!(!node_reusable(&UiNode::node(), &UiNode::node()));
        assert!(!node_reusable(&a, &UiNode::node()));
        // kind 变化 → 重建。
        let mut text = UiNode::text("t").with_id("x");
        text.kind = UiKind::Text;
        assert!(!node_reusable(&a, &text));
    }

    #[test]
    fn diff_children_keep_replace_drop_add() {
        let old = vec![
            UiNode::node().with_id("a"),
            UiNode::node().with_id("b"),
            UiNode::node(), // 无 id
        ];
        let new = vec![
            UiNode::node().with_id("a"),
            UiNode::node().with_id("c"), // id 变化 → 替换
            UiNode::node(),              // 无 id → 替换
            UiNode::node().with_id("d"), // 新增
        ];
        assert_eq!(
            diff_children(&old, &new),
            vec![
                ChildDiff::Keep { old: 0, new: 0 },
                ChildDiff::Replace { old: 1, new: 1 },
                ChildDiff::Replace { old: 2, new: 2 },
                ChildDiff::Add { new: 3 },
            ]
        );
        // 缩短 → 尾部 Drop。
        assert_eq!(
            diff_children(&old, &new[..1]),
            vec![
                ChildDiff::Keep { old: 0, new: 0 },
                ChildDiff::Drop { old: 1 },
                ChildDiff::Drop { old: 2 },
            ]
        );
        assert!(diff_children(&[], &[]).is_empty());
    }

    #[test]
    fn brighten_matches_legacy_factors() {
        let base = Color::srgba(0.5, 0.4, 0.3, 0.8);
        let hover = brighten(base, 1.18).to_srgba();
        assert!((hover.red - 0.59).abs() < 1e-5);
        assert!((hover.green - 0.472).abs() < 1e-5);
        assert!((hover.blue - 0.354).abs() < 1e-5);
        assert_eq!(hover.alpha, 0.8);
        let pressed = brighten(base, 1.35).to_srgba();
        assert!((pressed.red - 0.675).abs() < 1e-5);
        // clamp 到 1。
        let hot = brighten(Color::srgb(0.9, 0.95, 1.0), 1.35).to_srgba();
        assert_eq!(hot.red, 1.0);
        assert_eq!(hot.green, 1.0);
        assert_eq!(hot.blue, 1.0);
    }

    #[test]
    fn opacity_multiplies_alpha_only() {
        let c = with_opacity([12.0, 18.0, 24.0, 235.0], 0.5);
        assert_eq!(c, [12.0, 18.0, 24.0, 117.5]);
        let bev = to_bevy([255.0, 128.0, 0.0, 255.0]).to_srgba();
        assert!((bev.red - 1.0).abs() < 1e-6);
        assert!((bev.green - 128.0 / 255.0).abs() < 1e-6);
        assert_eq!(bev.alpha, 1.0);
    }

    #[test]
    fn ui_action_event_serde_roundtrip() {
        let action = UiAction {
            id: "end_turn".into(),
            kind: "turn.end".into(),
            payload: serde_json::json!({"force": true, "n": 3}),
        };
        let json = serde_json::to_value(&action).unwrap();
        assert_eq!(json["id"], "end_turn");
        assert_eq!(json["kind"], "turn.end");
        let back: UiAction = serde_json::from_value(json).unwrap();
        assert_eq!(back, action);
        // payload 缺省为 null。
        let minimal: UiAction =
            serde_json::from_str(r#"{"id":"a","kind":"k"}"#).unwrap();
        assert_eq!(minimal.payload, serde_json::Value::Null);
    }

    #[test]
    fn build_node_maps_style_fields() {
        let style = UiStyle {
            display: Some("none".into()),
            position_type: Some("absolute".into()),
            width: Some(UiVal::Percent(100.0)),
            height: Some(UiVal::Px(64.0)),
            left: Some(UiVal::Px(16.0)),
            flex_direction: Some("column".into()),
            justify_content: Some("space_between".into()),
            align_items: Some("center".into()),
            gap: Some(3.0),
            padding: UiEdges::axes(16.0, 10.0),
            border: Some(UiBorder { width: 1.0, color: None }),
            overflow: Some(UiOverflow { x: OverflowKind::Clip, y: OverflowKind::Scroll }),
            ..default()
        };
        let n = build_node(&style, UiKind::Node);
        assert_eq!(n.display, Display::None);
        assert_eq!(n.position_type, PositionType::Absolute);
        assert_eq!(n.width, Val::Percent(100.0));
        assert_eq!(n.height, Val::Px(64.0));
        assert_eq!(n.left, Val::Px(16.0));
        assert_eq!(n.flex_direction, FlexDirection::Column);
        assert_eq!(n.justify_content, JustifyContent::SpaceBetween);
        assert_eq!(n.align_items, AlignItems::Center);
        assert_eq!(n.row_gap, Val::Px(3.0));
        assert_eq!(n.column_gap, Val::Px(3.0));
        assert_eq!(n.padding.left, Val::Px(16.0));
        assert_eq!(n.padding.top, Val::Px(10.0));
        assert_eq!(n.border, UiRect::all(Val::Px(1.0)));
        assert_eq!(n.overflow.y, bevy::ui::OverflowAxis::Scroll);
        assert_eq!(n.overflow.x, bevy::ui::OverflowAxis::Clip);
        // scroll kind 默认 x=clip/y=scroll。
        let s = build_node(&UiStyle::default(), UiKind::Scroll);
        assert_eq!(s.overflow.y, bevy::ui::OverflowAxis::Scroll);
        assert_eq!(s.overflow.x, bevy::ui::OverflowAxis::Clip);
    }
}