//! 命名模板库：移植旧 `ui/src/widgets/layout.rs` 的 JSON 模板解释器思想与
//! `ui/src/interface/primitives.rs` 的视觉参数（menu.json / battle.json）。
//!
//! 模板是纯函数 `fn(&UiNode, &UiTheme) -> UiNode`：引用节点提供参数，
//! 展开成具体 widget 树后再交给实例化系统。主题常量逐值保留旧版。
//!
//! ## 参数约定（引用节点的字段如何喂给模板）
//!
//! - `text` → 第一文本槽（content / font_size / color，视模板而定）；
//! - `children[0]`（kind=="text"）→ 第二文本槽（battle_button 的 hint、
//!   stat_row 的 value），其余 children 追加为内容；
//! - `text.color` → chip / tag_chip / label / para 的强调色；
//!   battle_button 的 accent 优先取 `style.border.color`，其次 `text.color`；
//! - `style.width` → menu_button 宽度（默认 420）；
//!   `style.max_width` → para 最大宽度（默认 420）；
//! - `action` → 绑定到模板按钮；`id` → 模板根节点 id（内部节点派生
//!   `{id}/title` 等子 id，保证 diff 稳定）。
//!
//! 游戏可用 [`TemplateLibrary::register`] 覆盖同名模板或注册新模板。

use crate::ui::{
    rgba, TextSpec, UiBorder, UiColor, UiEdges, UiKind, UiNode, UiStyle, UiVal,
};
use bevy::prelude::*;
use std::collections::HashMap;
use std::sync::Arc;

/// 深色 UI 主题（旧 `ui/src/widgets/mod.rs::Theme` 逐值）。
/// 颜色为 sRGBA，分量 0..=255。
#[derive(Resource, Clone, Debug, PartialEq)]
pub struct UiTheme {
    /// 主背景（近黑蓝）。
    pub bg: UiColor,
    /// 面板背景（半透明）。
    pub panel: UiColor,
    /// 面板高亮背景。
    pub panel_light: UiColor,
    /// 细边框。
    pub border: UiColor,
    /// 强调色（蓝方/UI 主色）。
    pub accent: UiColor,
    /// 红方。
    pub red: UiColor,
    /// 金色（点数/提醒）。
    pub gold: UiColor,
    /// 绿色（可移动/成功）。
    pub green: UiColor,
    /// 主文字。
    pub text: UiColor,
    /// 次要文字。
    pub muted: UiColor,
    /// 危险/警告。
    pub warn: UiColor,
}

impl Default for UiTheme {
    fn default() -> Self {
        Self {
            bg: rgba(7.0, 10.0, 14.0, 255.0),
            panel: rgba(12.0, 18.0, 24.0, 235.0),
            panel_light: rgba(24.0, 34.0, 44.0, 240.0),
            border: rgba(70.0, 92.0, 108.0, 160.0),
            accent: rgba(86.0, 184.0, 232.0, 255.0),
            red: rgba(226.0, 96.0, 79.0, 255.0),
            gold: rgba(216.0, 178.0, 92.0, 255.0),
            green: rgba(104.0, 196.0, 128.0, 255.0),
            text: rgba(217.0, 226.0, 234.0, 255.0),
            muted: rgba(139.0, 152.0, 165.0, 255.0),
            warn: rgba(240.0, 168.0, 72.0, 255.0),
        }
    }
}

impl UiTheme {
    /// 按血量比例取颜色（旧 `hp_color`：≥0.66 绿 / ≥0.34 金 / 其余红）。
    pub fn hp_color(&self, ratio: f32) -> UiColor {
        if ratio >= 0.66 {
            self.green
        } else if ratio >= 0.34 {
            self.gold
        } else {
            self.red
        }
    }
}

/// 按钮变体（旧 `ButtonKind`）。背景/前景/边框取旧 layout.rs `Paint` 逐值。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ButtonKind {
    #[default]
    Normal,
    Primary,
    Danger,
    Ghost,
}

impl ButtonKind {
    /// 背景色（旧 `Paint::ButtonBg`）。
    pub fn background(self) -> UiColor {
        match self {
            Self::Primary => rgba(28.0, 104.0, 140.0, 250.0),
            Self::Normal => rgba(24.0, 38.0, 48.0, 245.0),
            Self::Danger => rgba(128.0, 46.0, 40.0, 245.0),
            Self::Ghost => rgba(0.0, 0.0, 0.0, 0.0),
        }
    }

    /// 前景色（旧 `Paint::ButtonFg`）。
    pub fn foreground(self, theme: &UiTheme) -> UiColor {
        match self {
            Self::Primary | Self::Danger => rgba(255.0, 255.0, 255.0, 255.0),
            Self::Ghost => theme.muted,
            Self::Normal => theme.text,
        }
    }

    /// 边框色（旧 `Paint::ButtonBorder`：theme.border α0.7；Ghost 全透明）。
    pub fn border(self, theme: &UiTheme) -> UiColor {
        match self {
            Self::Ghost => rgba(0.0, 0.0, 0.0, 0.0),
            _ => set_alpha(theme.border, 0.7),
        }
    }
}

/// 把颜色 alpha 设为 `a`（0..=1，旧 `Color::with_alpha` 语义）。
pub fn set_alpha(c: UiColor, a: f32) -> UiColor {
    [c[0], c[1], c[2], a * 255.0]
}

/// 模板函数：引用节点 + 主题 → 具体 widget 树（可再含模板引用）。
pub type TemplateFn = Arc<dyn Fn(&UiNode, &UiTheme) -> UiNode + Send + Sync>;

/// 命名模板库（资源）。默认内置旧版全部模板；游戏可覆盖/扩展。
#[derive(Resource, Clone)]
pub struct TemplateLibrary {
    templates: HashMap<String, TemplateFn>,
}

impl Default for TemplateLibrary {
    fn default() -> Self {
        Self::with_builtins()
    }
}

impl TemplateLibrary {
    /// 内置模板库（主题视觉参数逐值保留）。
    pub fn with_builtins() -> Self {
        let mut lib = Self {
            templates: HashMap::new(),
        };
        lib.register("full_screen_panel", full_screen_panel);
        lib.register("panel", full_screen_panel);
        lib.register("para", para);
        lib.register("paragraph", para);
        lib.register("stat_row", stat_row);
        lib.register("stat", stat_row);
        lib.register("tag_chip", tag_chip);
        lib.register("tag", tag_chip);
        lib.register("battle_button", battle_button);
        lib.register("chip", chip);
        lib.register("label", label);
        lib.register("divider", divider);
        for (name, kind) in [
            ("menu_button", ButtonKind::Normal),
            ("menu_button_primary", ButtonKind::Primary),
            ("menu_button_danger", ButtonKind::Danger),
            ("menu_button_ghost", ButtonKind::Ghost),
            ("button", ButtonKind::Normal),
            ("toolbar_button", ButtonKind::Normal),
            ("toolbar_button_primary", ButtonKind::Primary),
            ("toolbar_button_danger", ButtonKind::Danger),
            ("toolbar_button_ghost", ButtonKind::Ghost),
        ] {
            lib.register(name, move |node, theme| menu_like_button(node, theme, kind, name.starts_with("toolbar")));
        }
        lib
    }

    /// 注册/覆盖一个模板。
    pub fn register(
        &mut self,
        name: impl Into<String>,
        f: impl Fn(&UiNode, &UiTheme) -> UiNode + Send + Sync + 'static,
    ) {
        self.templates.insert(name.into(), Arc::new(f));
    }

    pub fn contains(&self, name: &str) -> bool {
        self.templates.contains_key(name)
    }

    pub fn names(&self) -> Vec<&str> {
        let mut names: Vec<&str> = self.templates.keys().map(|s| s.as_str()).collect();
        names.sort_unstable();
        names
    }

    /// 递归展开模板引用（纯函数，可单测）。未知模板/递归过深返回 Err。
    pub fn expand(&self, node: &UiNode, theme: &UiTheme) -> Result<UiNode, String> {
        self.expand_depth(node, theme, 0)
    }

    fn expand_depth(&self, node: &UiNode, theme: &UiTheme, depth: u32) -> Result<UiNode, String> {
        if depth > 32 {
            return Err("template recursion too deep (>32)".into());
        }
        let mut out = if let Some(name) = &node.template {
            let f = self
                .templates
                .get(name)
                .ok_or_else(|| format!("unknown template: {name}"))?;
            let mut n = f(node, theme);
            if n.id.is_none() {
                n.id = node.id.clone();
            }
            if n.action.is_none() && n.kind == UiKind::Button {
                n.action = node.action.clone();
            }
            // 模板输出可能仍引用其他模板（组合模板）→ 继续展开，深度受限。
            if n.template.is_some() {
                n = self.expand_depth(&n, theme, depth + 1)?;
            }
            n
        } else {
            node.clone()
        };
        out.children = out
            .children
            .iter()
            .map(|c| self.expand_depth(c, theme, depth + 1))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(out)
    }
}

// ---------------------------------------------------------------------------
// 参数提取辅助
// ---------------------------------------------------------------------------

fn empty_text() -> TextSpec {
    TextSpec::default()
}

/// 第一文本槽：引用节点的 `text`。
fn first_text(node: &UiNode) -> &TextSpec {
    node.text.as_ref().unwrap_or(&EMPTY_TEXT)
}

static EMPTY_TEXT: TextSpec = TextSpec {
    content: String::new(),
    font_size: None,
    color: None,
    bold: None,
    align: None,
    line_height: None,
};

/// 第二文本槽：第一个 kind=="text" 的子节点。
fn second_text(node: &UiNode) -> Option<&TextSpec> {
    node.children
        .iter()
        .find(|c| c.kind == UiKind::Text)
        .and_then(|c| c.text.as_ref())
}

/// 去掉被第二文本槽消费的首个 text 子节点后的剩余 children。
fn rest_children(node: &UiNode) -> Vec<UiNode> {
    let mut children = node.children.clone();
    if let Some(pos) = children.iter().position(|c| c.kind == UiKind::Text) {
        children.remove(pos);
    }
    children
}

/// 强调色：text.color，缺省 theme.accent。
fn accent_of(node: &UiNode, theme: &UiTheme) -> UiColor {
    first_text(node).color.unwrap_or(theme.accent)
}

/// 派生子 id（引用节点有 id 时），保证模板内部节点 diff 稳定。
fn derived_id(node: &UiNode, suffix: &str) -> Option<String> {
    node.id.as_ref().map(|id| format!("{id}/{suffix}"))
}

fn text_node(id: Option<String>, content: &str, size: f32, color: UiColor) -> UiNode {
    UiNode {
        id,
        kind: UiKind::Text,
        text: Some(TextSpec {
            content: content.into(),
            font_size: Some(size),
            color: Some(color),
            ..default()
        }),
        ..default()
    }
}

fn px(v: f32) -> Option<UiVal> {
    Some(UiVal::Px(v))
}

fn percent(v: f32) -> Option<UiVal> {
    Some(UiVal::Percent(v))
}

// ---------------------------------------------------------------------------
// 内置模板（视觉参数逐值取自旧 menu.json / battle.json / primitives.rs）
// ---------------------------------------------------------------------------

/// 全屏面板：绝对定位 100%×100%，列向，padding 22，gap 10，
/// 背景 #030507e6，拦截指针（旧 menu.json "panel"）。children 全部为内容。
pub fn full_screen_panel(node: &UiNode, _theme: &UiTheme) -> UiNode {
    UiNode {
        id: node.id.clone(),
        kind: UiKind::Node,
        style: UiStyle {
            position_type: Some("absolute".into()),
            width: percent(100.0),
            height: percent(100.0),
            flex_direction: Some("column".into()),
            padding: UiEdges::all(22.0),
            gap: Some(10.0),
            background: Some(rgba(3.0, 5.0, 7.0, 230.0)),
            block: Some(true),
            ..default()
        },
        children: node.children.clone(),
        ..default()
    }
}

/// 段落：宽 100%、最大宽 420（可用 style.max_width 覆盖），
/// 字号默认 12、颜色默认 accent（旧 menu.json "paragraph" + primitives::para）。
pub fn para(node: &UiNode, theme: &UiTheme) -> UiNode {
    let t = first_text(node);
    let mut style = node.style.clone();
    if style.width.is_none() {
        style.width = percent(100.0);
    }
    if style.max_width.is_none() {
        style.max_width = Some(UiVal::Px(420.0));
    }
    UiNode {
        id: node.id.clone(),
        kind: UiKind::Text,
        style,
        text: Some(TextSpec {
            content: t.content.clone(),
            font_size: Some(t.font_size.unwrap_or(12.0)),
            color: Some(t.color.unwrap_or(theme.accent)),
            bold: t.bold,
            align: t.align.clone(),
            line_height: t.line_height,
        }),
        ..default()
    }
}

/// 键值行：宽 100% 两端对齐，gap 10；键 11.5 muted，值 11.5 text、
/// 最大宽 66%（旧 menu.json "stat"）。text=键，首个 text 子节点=值。
pub fn stat_row(node: &UiNode, theme: &UiTheme) -> UiNode {
    let key = first_text(node);
    let value = second_text(node).cloned().unwrap_or_else(empty_text);
    UiNode {
        id: node.id.clone(),
        kind: UiKind::Node,
        style: UiStyle {
            width: percent(100.0),
            justify_content: Some("space_between".into()),
            align_items: Some("flex_start".into()),
            gap: Some(10.0),
            ..default()
        },
        children: vec![
            text_node(derived_id(node, "key"), &key.content, 11.5, theme.muted),
            UiNode {
                id: derived_id(node, "value_box"),
                kind: UiKind::Node,
                style: UiStyle {
                    max_width: percent(66.0),
                    ..default()
                },
                children: vec![text_node(
                    derived_id(node, "value"),
                    &value.content,
                    11.5,
                    theme.text,
                )],
                ..default()
            },
        ],
        ..default()
    }
}

/// 标签芯片：padding 7/2，边框 1 accent α0.38，背景 accent α0.12，
/// 圆角 3，文字 10.5 accent（旧 menu.json "tag"）。text.color=accent。
pub fn tag_chip(node: &UiNode, theme: &UiTheme) -> UiNode {
    let accent = accent_of(node, theme);
    let t = first_text(node);
    UiNode {
        id: node.id.clone(),
        kind: UiKind::Node,
        style: UiStyle {
            padding: UiEdges::axes(7.0, 2.0),
            border: Some(UiBorder {
                width: 1.0,
                color: Some(set_alpha(accent, 0.38)),
            }),
            background: Some(set_alpha(accent, 0.12)),
            radius: Some(3.0),
            ..default()
        },
        children: vec![text_node(
            derived_id(node, "text"),
            &t.content,
            10.5,
            accent,
        )],
        ..default()
    }
}

/// 菜单按钮（旧 menu.json "button"）：宽 420（style.width 覆盖）、
/// 下边距 7、padding 16/10、边框 1 button_border、圆角 4、文字 15。
/// toolbar 变体（旧 battle.json "toolbar_button"）：padding 8/4、
/// 圆角 3、文字 12、宽度自适应。
fn menu_like_button(node: &UiNode, theme: &UiTheme, kind: ButtonKind, toolbar: bool) -> UiNode {
    let t = first_text(node);
    let (padding, radius, size) = if toolbar {
        (UiEdges::axes(8.0, 4.0), 3.0, 12.0)
    } else {
        (UiEdges::axes(16.0, 10.0), 4.0, 15.0)
    };
    // 文本必须是子 Text 节点而不是同一实体上的 Text：同实体 Text 由 Bevy
    // 直接铺在按钮左上角，align_items/justify_content 不会把它居中。
    let mut children = Vec::new();
    if !t.content.is_empty() {
        let mut label = text_node(
            derived_id(node, "label"),
            &t.content,
            size,
            kind.foreground(theme),
        );
        if let Some(spec) = label.text.as_mut() {
            spec.align = Some("center".into());
        }
        children.push(label);
    }
    children.extend(node.children.clone());
    UiNode {
        id: node.id.clone(),
        kind: UiKind::Button,
        style: UiStyle {
            width: if toolbar {
                node.style.width
            } else {
                Some(node.style.width.unwrap_or(UiVal::Px(420.0)))
            },
            margin: if toolbar {
                UiEdges::default()
            } else {
                UiEdges {
                    bottom: 7.0,
                    ..default()
                }
            },
            padding,
            border: Some(UiBorder {
                width: 1.0,
                color: Some(kind.border(theme)),
            }),
            background: Some(kind.background()),
            radius: Some(radius),
            justify_content: Some("center".into()),
            align_items: Some("center".into()),
            ..default()
        },
        text: None,
        action: node.action.clone(),
        children,
        ..default()
    }
}

/// 战斗大按钮（旧 battle.json "button" + primitives::battle_button）：
/// 186×64、列向居中、gap 3、边框 1 accent α0.72、背景 #101b24f5、圆角 6；
/// 标题 20 text 色、提示 10.5 accent。text=标题，首个 text 子节点=提示；
/// accent 优先 style.border.color，其次 text.color。
pub fn battle_button(node: &UiNode, theme: &UiTheme) -> UiNode {
    let accent = node
        .style
        .border
        .and_then(|b| b.color)
        .or_else(|| first_text(node).color)
        .unwrap_or(theme.accent);
    let title = first_text(node);
    let hint = second_text(node).cloned().unwrap_or_else(empty_text);
    let mut children = vec![
        text_node(derived_id(node, "title"), &title.content, 20.0, theme.text),
        text_node(derived_id(node, "hint"), &hint.content, 10.5, accent),
    ];
    children.extend(rest_children(node));
    UiNode {
        id: node.id.clone(),
        kind: UiKind::Button,
        style: UiStyle {
            width: Some(node.style.width.unwrap_or(UiVal::Px(186.0))),
            height: Some(node.style.height.unwrap_or(UiVal::Px(64.0))),
            flex_direction: Some("column".into()),
            justify_content: Some("center".into()),
            align_items: Some("center".into()),
            gap: Some(3.0),
            border: Some(UiBorder {
                width: 1.0,
                color: Some(set_alpha(accent, 0.72)),
            }),
            background: Some(rgba(16.0, 27.0, 36.0, 245.0)),
            radius: Some(6.0),
            ..default()
        },
        action: node.action.clone(),
        children,
        ..default()
    }
}

/// 状态芯片（旧 battle.json "chip" + primitives::chip）：padding 8/3，
/// 边框 1 accent α0.35，背景 accent α0.12，圆角 3，文字 12 accent。
pub fn chip(node: &UiNode, theme: &UiTheme) -> UiNode {
    let accent = accent_of(node, theme);
    let t = first_text(node);
    UiNode {
        id: node.id.clone(),
        kind: UiKind::Node,
        style: UiStyle {
            padding: UiEdges::axes(8.0, 3.0),
            border: Some(UiBorder {
                width: 1.0,
                color: Some(set_alpha(accent, 0.35)),
            }),
            background: Some(set_alpha(accent, 0.12)),
            radius: Some(3.0),
            ..default()
        },
        children: vec![text_node(derived_id(node, "text"), &t.content, 12.0, accent)],
        ..default()
    }
}

/// 纯文字标签（旧 battle.json "label" + primitives::text_only）：
/// 字号默认 12（text.font_size 覆盖）、颜色默认 accent（text.color 覆盖）。
pub fn label(node: &UiNode, theme: &UiTheme) -> UiNode {
    let t = first_text(node);
    UiNode {
        id: node.id.clone(),
        kind: UiKind::Text,
        style: node.style.clone(),
        text: Some(TextSpec {
            content: t.content.clone(),
            font_size: Some(t.font_size.unwrap_or(12.0)),
            color: Some(t.color.unwrap_or(theme.accent)),
            bold: t.bold,
            align: t.align.clone(),
            line_height: t.line_height,
        }),
        ..default()
    }
}

/// 分隔线（旧 widgets/mod.rs::divider）：宽 100%、高 1、上下边距 5、
/// 颜色 theme.border α0.45。
pub fn divider(_node: &UiNode, theme: &UiTheme) -> UiNode {
    UiNode {
        kind: UiKind::Node,
        style: UiStyle {
            width: percent(100.0),
            height: px(1.0),
            margin: UiEdges {
                top: 5.0,
                bottom: 5.0,
                ..default()
            },
            background: Some(set_alpha(theme.border, 0.45)),
            ..default()
        },
        ..default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::{UiActionSpec, UiTree};

    fn theme() -> UiTheme {
        UiTheme::default()
    }

    /// alpha 换算（0..1 × 255）存在 f32 舍入，用容差比较。
    fn approx(a: UiColor, b: UiColor) -> bool {
        a.iter().zip(b.iter()).all(|(x, y)| (x - y).abs() < 0.01)
    }

    fn lib() -> TemplateLibrary {
        TemplateLibrary::with_builtins()
    }

    fn ref_node(template: &str) -> UiNode {
        UiNode {
            template: Some(template.into()),
            ..default()
        }
    }

    #[test]
    fn theme_constants_match_legacy() {
        let t = theme();
        assert_eq!(t.bg, [7.0, 10.0, 14.0, 255.0]);
        assert_eq!(t.panel, [12.0, 18.0, 24.0, 235.0]);
        assert_eq!(t.panel_light, [24.0, 34.0, 44.0, 240.0]);
        assert_eq!(t.border, [70.0, 92.0, 108.0, 160.0]);
        assert_eq!(t.accent, [86.0, 184.0, 232.0, 255.0]);
        assert_eq!(t.red, [226.0, 96.0, 79.0, 255.0]);
        assert_eq!(t.gold, [216.0, 178.0, 92.0, 255.0]);
        assert_eq!(t.green, [104.0, 196.0, 128.0, 255.0]);
        assert_eq!(t.text, [217.0, 226.0, 234.0, 255.0]);
        assert_eq!(t.muted, [139.0, 152.0, 165.0, 255.0]);
        assert_eq!(t.warn, [240.0, 168.0, 72.0, 255.0]);
        assert_eq!(t.hp_color(0.9), t.green);
        assert_eq!(t.hp_color(0.5), t.gold);
        assert_eq!(t.hp_color(0.1), t.red);
    }

    #[test]
    fn button_kind_paints_match_legacy_layout() {
        let t = theme();
        assert_eq!(ButtonKind::Normal.background(), [24.0, 38.0, 48.0, 245.0]);
        assert_eq!(ButtonKind::Primary.background(), [28.0, 104.0, 140.0, 250.0]);
        assert_eq!(ButtonKind::Danger.background(), [128.0, 46.0, 40.0, 245.0]);
        assert_eq!(ButtonKind::Ghost.background(), [0.0, 0.0, 0.0, 0.0]);
        assert_eq!(ButtonKind::Normal.foreground(&t), t.text);
        assert_eq!(ButtonKind::Primary.foreground(&t), [255.0, 255.0, 255.0, 255.0]);
        assert_eq!(ButtonKind::Ghost.foreground(&t), t.muted);
        // theme.border.with_alpha(0.7) → alpha 178.5
        assert!(approx(ButtonKind::Normal.border(&t), [70.0, 92.0, 108.0, 178.5]));
        assert_eq!(ButtonKind::Ghost.border(&t), [0.0, 0.0, 0.0, 0.0]);
    }

    #[test]
    fn battle_button_expands_with_legacy_visuals() {
        let node = UiNode {
            id: Some("end_turn".into()),
            template: Some("battle_button".into()),
            text: Some(TextSpec {
                content: "结束回合".into(),
                ..default()
            }),
            action: Some(UiActionSpec {
                id: "end_turn".into(),
                kind: "turn.end".into(),
                payload: serde_json::json!({"force": true}),
            }),
            children: vec![UiNode {
                kind: UiKind::Text,
                text: Some(TextSpec {
                    content: "Enter".into(),
                    ..default()
                }),
                ..default()
            }],
            ..default()
        };
        let out = lib().expand(&node, &theme()).unwrap();
        assert_eq!(out.kind, UiKind::Button);
        assert_eq!(out.id.as_deref(), Some("end_turn"));
        assert_eq!(out.style.width, Some(UiVal::Px(186.0)));
        assert_eq!(out.style.height, Some(UiVal::Px(64.0)));
        assert_eq!(out.style.background, Some([16.0, 27.0, 36.0, 245.0]));
        assert_eq!(out.style.radius, Some(6.0));
        assert_eq!(out.style.gap, Some(3.0));
        let border = out.style.border.unwrap();
        assert_eq!(border.width, 1.0);
        assert!(approx(border.color.unwrap(), [86.0, 184.0, 232.0, 183.6]));
        assert_eq!(out.children.len(), 2);
        let title = out.children[0].text.as_ref().unwrap();
        assert_eq!(title.content, "结束回合");
        assert_eq!(title.font_size, Some(20.0));
        assert_eq!(title.color, Some(theme().text));
        let hint = out.children[1].text.as_ref().unwrap();
        assert_eq!(hint.content, "Enter");
        assert_eq!(hint.font_size, Some(10.5));
        assert_eq!(hint.color, Some(theme().accent));
        assert_eq!(out.children[0].id.as_deref(), Some("end_turn/title"));
        assert_eq!(out.action.as_ref().unwrap().kind, "turn.end");
    }

    #[test]
    fn battle_button_accent_override_via_border_or_text_color() {
        let mut node = ref_node("battle_button");
        node.text = Some(TextSpec {
            content: "开火".into(),
            color: Some([226.0, 96.0, 79.0, 255.0]),
            ..default()
        });
        let out = lib().expand(&node, &theme()).unwrap();
        assert!(approx(
            out.style.border.unwrap().color.unwrap(),
            [226.0, 96.0, 79.0, 183.6]
        ));
        // style.border.color 优先于 text.color。
        node.style.border = Some(UiBorder {
            width: 1.0,
            color: Some([216.0, 178.0, 92.0, 255.0]),
        });
        let out = lib().expand(&node, &theme()).unwrap();
        assert!(approx(
            out.style.border.unwrap().color.unwrap(),
            [216.0, 178.0, 92.0, 183.6]
        ));
    }

    #[test]
    fn chip_and_tag_visuals_match_legacy() {
        let t = theme();
        let mut node = ref_node("chip");
        node.text = Some(TextSpec {
            content: "压制".into(),
            color: Some(t.red),
            ..default()
        });
        let out = lib().expand(&node, &t).unwrap();
        assert_eq!(out.style.padding, UiEdges::axes(8.0, 3.0));
        assert!(approx(out.style.background.unwrap(), [226.0, 96.0, 79.0, 30.6]));
        assert!(approx(
            out.style.border.unwrap().color.unwrap(),
            [226.0, 96.0, 79.0, 89.25]
        ));
        assert_eq!(out.style.radius, Some(3.0));
        let txt = out.children[0].text.as_ref().unwrap();
        assert_eq!(txt.font_size, Some(12.0));
        assert_eq!(txt.color, Some(t.red));

        let mut tag = ref_node("tag_chip");
        tag.text = Some(TextSpec {
            content: "装甲".into(),
            ..default()
        });
        let out = lib().expand(&tag, &t).unwrap();
        assert_eq!(out.style.padding, UiEdges::axes(7.0, 2.0));
        assert!(approx(out.style.background.unwrap(), [86.0, 184.0, 232.0, 30.6]));
        assert!(approx(
            out.style.border.unwrap().color.unwrap(),
            [86.0, 184.0, 232.0, 96.9]
        ));
        assert_eq!(out.children[0].text.as_ref().unwrap().font_size, Some(10.5));
    }

    #[test]
    fn stat_row_uses_key_from_text_and_value_from_child() {
        let node = UiNode {
            template: Some("stat_row".into()),
            text: Some(TextSpec {
                content: "兵力".into(),
                ..default()
            }),
            children: vec![UiNode {
                kind: UiKind::Text,
                text: Some(TextSpec {
                    content: "12/12".into(),
                    ..default()
                }),
                ..default()
            }],
            ..default()
        };
        let out = lib().expand(&node, &theme()).unwrap();
        assert_eq!(out.style.justify_content.as_deref(), Some("space_between"));
        assert_eq!(out.style.gap, Some(10.0));
        let key = out.children[0].text.as_ref().unwrap();
        assert_eq!(key.content, "兵力");
        assert_eq!(key.font_size, Some(11.5));
        assert_eq!(key.color, Some(theme().muted));
        let value_box = &out.children[1];
        assert_eq!(value_box.style.max_width, Some(UiVal::Percent(66.0)));
        let value = value_box.children[0].text.as_ref().unwrap();
        assert_eq!(value.content, "12/12");
        assert_eq!(value.color, Some(theme().text));
    }

    #[test]
    fn menu_button_variants_and_width_arg() {
        let t = theme();
        let mut node = ref_node("menu_button");
        node.text = Some(TextSpec {
            content: "开始战斗".into(),
            ..default()
        });
        node.style.width = Some(UiVal::Px(300.0));
        let out = lib().expand(&node, &t).unwrap();
        assert_eq!(out.kind, UiKind::Button);
        assert_eq!(out.style.width, Some(UiVal::Px(300.0)));
        assert_eq!(out.style.margin.bottom, 7.0);
        assert_eq!(out.style.padding, UiEdges::axes(16.0, 10.0));
        assert_eq!(out.style.radius, Some(4.0));
        assert_eq!(out.style.background, Some(ButtonKind::Normal.background()));
        assert_eq!(out.style.justify_content.as_deref(), Some("center"));
        let label = out.children[0].text.as_ref().unwrap();
        assert_eq!(label.content, "开始战斗");
        assert_eq!(label.font_size, Some(15.0));
        assert_eq!(label.align.as_deref(), Some("center"));

        let mut primary_node = ref_node("menu_button_primary");
        primary_node.text = Some(TextSpec { content: "主要".into(), ..default() });
        let primary = lib().expand(&primary_node, &t).unwrap();
        assert_eq!(primary.style.background, Some([28.0, 104.0, 140.0, 250.0]));
        assert_eq!(primary.children[0].text.as_ref().unwrap().color, Some([255.0, 255.0, 255.0, 255.0]));
        let mut ghost_node = ref_node("menu_button_ghost");
        ghost_node.text = Some(TextSpec { content: "幽灵".into(), ..default() });
        let ghost = lib().expand(&ghost_node, &t).unwrap();
        assert_eq!(ghost.style.background, Some([0.0, 0.0, 0.0, 0.0]));
        assert_eq!(ghost.children[0].text.as_ref().unwrap().color, Some(t.muted));

        let mut toolbar_node = ref_node("toolbar_button");
        toolbar_node.text = Some(TextSpec { content: "工具".into(), ..default() });
        let toolbar = lib().expand(&toolbar_node, &t).unwrap();
        assert_eq!(toolbar.style.padding, UiEdges::axes(8.0, 4.0));
        assert_eq!(toolbar.style.radius, Some(3.0));
        assert_eq!(toolbar.style.width, None);
        assert_eq!(toolbar.children[0].text.as_ref().unwrap().font_size, Some(12.0));
        assert_eq!(toolbar.style.margin.bottom, 0.0);
    }

    #[test]
    fn para_and_label_defaults_and_overrides() {
        let t = theme();
        let out = lib().expand(&ref_node("para"), &t).unwrap();
        assert_eq!(out.kind, UiKind::Text);
        assert_eq!(out.style.width, Some(UiVal::Percent(100.0)));
        assert_eq!(out.style.max_width, Some(UiVal::Px(420.0)));
        assert_eq!(out.text.as_ref().unwrap().font_size, Some(12.0));
        assert_eq!(out.text.as_ref().unwrap().color, Some(t.accent));

        let mut node = ref_node("label");
        node.text = Some(TextSpec {
            content: "回合 12".into(),
            font_size: Some(18.0),
            color: Some(t.gold),
            ..default()
        });
        let out = lib().expand(&node, &t).unwrap();
        assert_eq!(out.text.as_ref().unwrap().font_size, Some(18.0));
        assert_eq!(out.text.as_ref().unwrap().color, Some(t.gold));
    }

    #[test]
    fn full_screen_panel_blocks_pointer_and_passes_children() {
        let node = UiNode {
            template: Some("full_screen_panel".into()),
            children: vec![UiNode {
                kind: UiKind::Text,
                text: Some(TextSpec {
                    content: "内容".into(),
                    ..default()
                }),
                ..default()
            }],
            ..default()
        };
        let out = lib().expand(&node, &theme()).unwrap();
        assert_eq!(out.style.position_type.as_deref(), Some("absolute"));
        assert_eq!(out.style.width, Some(UiVal::Percent(100.0)));
        assert_eq!(out.style.height, Some(UiVal::Percent(100.0)));
        assert_eq!(out.style.padding, UiEdges::all(22.0));
        assert_eq!(out.style.gap, Some(10.0));
        assert_eq!(out.style.background, Some([3.0, 5.0, 7.0, 230.0]));
        assert_eq!(out.style.block, Some(true));
        assert_eq!(out.children.len(), 1);
    }

    #[test]
    fn register_overrides_builtin_and_extends() {
        let mut lib = lib();
        lib.register("chip", |node, _theme| UiNode {
            id: node.id.clone(),
            kind: UiKind::Text,
            text: Some(TextSpec {
                content: "custom".into(),
                ..default()
            }),
            ..default()
        });
        let out = lib.expand(&ref_node("chip"), &theme()).unwrap();
        assert_eq!(out.kind, UiKind::Text);
        assert_eq!(out.text.as_ref().unwrap().content, "custom");

        lib.register("my_widget", |node, theme| UiNode {
            template: Some("chip".into()),
            text: node.text.clone(),
            style: UiStyle {
                background: Some(theme.panel),
                ..default()
            },
            ..default()
        });
        // 自定义模板内部引用被覆盖的 chip → 递归展开。
        let mut node = ref_node("my_widget");
        node.text = Some(TextSpec {
            content: "嵌套".into(),
            ..default()
        });
        let out = lib.expand(&node, &theme()).unwrap();
        assert_eq!(out.kind, UiKind::Text);
        assert_eq!(out.text.as_ref().unwrap().content, "custom");
    }

    #[test]
    fn unknown_template_errors_and_recursion_is_bounded() {
        let errs = lib();
        let err = errs.expand(&ref_node("nope"), &theme()).unwrap_err();
        assert!(err.contains("nope"));

        let mut lib = lib();
        lib.register("loop", |_node, _theme| UiNode {
            template: Some("loop".into()),
            ..default()
        });
        assert!(lib.expand(&ref_node("loop"), &theme()).is_err());
    }

    #[test]
    fn expansion_keeps_plain_nodes_and_propagates_id_action() {
        let plain = lib();
        let node = UiNode {
            id: Some("root".into()),
            kind: UiKind::Node,
            children: vec![ref_node("divider")],
            ..default()
        };
        let out = plain.expand(&node, &theme()).unwrap();
        assert_eq!(out.id.as_deref(), Some("root"));
        assert_eq!(out.children[0].style.height, Some(UiVal::Px(1.0)));
        assert!(approx(
            out.children[0].style.background.unwrap(),
            [70.0, 92.0, 108.0, 114.75]
        ));
        // 模板根缺 id/action 时从引用节点补齐。
        let mut lib = lib();
        lib.register("bare", |_n, _t| UiNode {
            kind: UiKind::Button,
            ..default()
        });
        let mut node = ref_node("bare");
        node.id = Some("b".into());
        node.action = Some(UiActionSpec {
            id: "b".into(),
            kind: "k".into(),
            payload: serde_json::Value::Null,
        });
        let out = lib.expand(&node, &theme()).unwrap();
        assert_eq!(out.id.as_deref(), Some("b"));
        assert_eq!(out.action.as_ref().unwrap().id, "b");
    }

    #[test]
    fn tree_json_roundtrip_with_templates() {
        let json = serde_json::json!({
            "root": {
                "id": "root",
                "kind": "node",
                "style": {"flex_direction": "column", "gap": 8, "padding": 12},
                "children": [
                    {"template": "label", "text": {"content": "你好", "font_size": 16}},
                    {"template": "battle_button", "id": "go",
                     "text": {"content": "出击"},
                     "action": {"id": "go", "kind": "deploy", "payload": {"n": 1}},
                     "children": [{"kind": "text", "text": {"content": "D"}}]}
                ]
            }
        });
        let tree: UiTree = serde_json::from_value(json).unwrap();
        let out = lib().expand(&tree.root, &theme()).unwrap();
        assert_eq!(out.children.len(), 2);
        assert_eq!(out.children[0].kind, UiKind::Text);
        assert_eq!(out.children[1].kind, UiKind::Button);
        assert_eq!(out.children[1].children[1].text.as_ref().unwrap().content, "D");
    }
}