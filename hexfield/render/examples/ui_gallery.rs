//! 无头 UI 视觉 QA（阶段 2b）：构造示例 widget 树离屏渲染 PNG。
//!
//! 覆盖：面板 / 段落 / 键值行 / 标签芯片 / 菜单按钮四变体 / 战斗大按钮 /
//! 工具栏按钮 / 状态芯片 / 进度条 / 滚动列表 / 中文文本 / 图片 widget /
//! 绝对定位 HUD 角标 / opacity / z_index，并在第 40 帧 bump revision
//! 演示按 id diff 更新（进度条与标签文本变化，实体复用）。
//!
//! 用法：
//! ```text
//! cargo run -p hexfield-render --example ui_gallery -- --out /tmp/hexfield/ui_gallery.png
//! ```
//! 软件渲染环境可尝试 `WGPU_BACKEND=gl`（lavapipe/llvmpipe）。

use bevy::prelude::*;
use hexfield_render::config::EngineConfig;
use hexfield_render::ui::{
    rgba, templates::UiTheme, TextSpec, UiActionSpec, UiBorder, UiEdges, UiFrame, UiKind, UiNode,
    UiStyle, UiTree, UiVal,
};
use std::path::PathBuf;

fn px(v: f32) -> Option<UiVal> {
    Some(UiVal::Px(v))
}

fn percent(v: f32) -> Option<UiVal> {
    Some(UiVal::Percent(v))
}

fn text(content: &str, size: f32, color: [f32; 4]) -> UiNode {
    UiNode {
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

fn row(gap: f32, children: Vec<UiNode>) -> UiNode {
    UiNode::node()
        .with_style(UiStyle {
            flex_direction: Some("row".into()),
            gap: Some(gap),
            align_items: Some("center".into()),
            ..default()
        })
        .with_children(children)
}

fn tpl_text(name: &str, content: &str, color: Option<[f32; 4]>, size: Option<f32>) -> UiNode {
    UiNode::template(name).with_text(TextSpec {
        content: content.into(),
        color,
        font_size: size,
        ..default()
    })
}

fn action(id: &str, kind: &str) -> UiActionSpec {
    UiActionSpec {
        id: id.into(),
        kind: kind.into(),
        payload: serde_json::json!({"source": "ui_gallery"}),
    }
}

fn menu_button(label: &str, template: &str, id: &str) -> UiNode {
    let mut node = UiNode::template(template)
        .with_id(id)
        .with_text(TextSpec { content: label.into(), ..default() })
        .with_style(UiStyle { width: px(96.0), ..default() });
    node.action = Some(action(id, "menu.click"));
    node
}

fn toolbar_button(label: &str, template: &str, id: &str) -> UiNode {
    let mut node = UiNode::template(template)
        .with_id(id)
        .with_text(TextSpec { content: label.into(), ..default() });
    node.action = Some(action(id, "toolbar.click"));
    node
}

fn battle_button(id: &str, title: &str, hint: &str, accent: [f32; 4]) -> UiNode {
    let mut node = UiNode::template("battle_button")
        .with_id(id)
        .with_text(TextSpec { content: title.into(), ..default() })
        .with_style(UiStyle {
            border: Some(UiBorder { width: 1.0, color: Some(accent) }),
            ..default()
        })
        .with_children(vec![text(hint, 10.5, accent)]);
    node.action = Some(action(id, "battle.click"));
    node
}

fn progress(id: &str, value: f32, fill: [f32; 4]) -> UiNode {
    UiNode {
        id: Some(id.into()),
        kind: UiKind::Progress,
        progress: Some(value),
        style: UiStyle {
            width: percent(100.0),
            height: px(8.0),
            radius: Some(4.0),
            background: Some(fill),
            ..default()
        },
        ..default()
    }
}

fn gallery_tree(t: &UiTheme) -> UiTree {
    // 左侧主面板：模板全家福。
    let panel = UiNode::node()
        .with_id("panel")
        .with_style(UiStyle {
            position_type: Some("absolute".into()),
            left: px(24.0),
            top: px(24.0),
            width: px(470.0),
            flex_direction: Some("column".into()),
            gap: Some(10.0),
            padding: UiEdges::all(22.0),
            background: Some(t.panel),
            border: Some(UiBorder { width: 1.0, color: Some(t.border) }),
            radius: Some(8.0),
            block: Some(true),
            ..default()
        })
        .with_children(vec![
            UiNode {
                kind: UiKind::Text,
                text: Some(TextSpec {
                    content: "六角战场 · 声明式 UI 套件".into(),
                    font_size: Some(22.0),
                    color: Some(t.text),
                    bold: Some(true),
                    ..default()
                }),
                ..default()
            },
            tpl_text("label", "阶段 2b · widget 树 JSON → Bevy UI → 动作事件", Some(t.muted), Some(12.0)),
            UiNode::template("divider"),
            tpl_text(
                "para",
                "引擎只负责实例化、按 id diff 与动作回传；界面结构全部由游戏脚本（Luau）组合。旧版 Rust 硬编码战斗 HUD 由命名模板库替代，主题视觉参数逐值保留。",
                Some(t.muted),
                Some(13.0),
            ),
            stat_row("兵力", "12 / 12"),
            stat_row("补给", "87%"),
            stat_row("回合", "12 · 蓝方行动"),
            row(6.0, vec![
                tpl_text("tag_chip", "装甲", Some(t.accent), None),
                tpl_text("tag_chip", "机械化", Some(t.gold), None),
                tpl_text("tag_chip", "空中支援", Some(t.green), None),
            ]),
            row(8.0, vec![
                menu_button("普通", "menu_button", "btn_normal"),
                menu_button("主要", "menu_button_primary", "btn_primary"),
                menu_button("危险", "menu_button_danger", "btn_danger"),
                menu_button("幽灵", "menu_button_ghost", "btn_ghost"),
            ]),
            row(10.0, vec![
                battle_button("end_turn", "结束回合", "Enter", t.gold),
                battle_button("fire_support", "火力支援", "G", t.red),
            ]),
            row(6.0, vec![
                toolbar_button("保存", "toolbar_button", "tb_save"),
                toolbar_button("读取", "toolbar_button", "tb_load"),
                toolbar_button("设置", "toolbar_button", "tb_settings"),
                toolbar_button("帮助", "toolbar_button", "tb_help"),
                toolbar_button("退出", "toolbar_button_danger", "tb_quit"),
            ]),
            row(6.0, vec![
                tpl_text("chip", "压制", Some(t.red), None),
                tpl_text("chip", "警戒", Some(t.gold), None),
                tpl_text("chip", "补给", Some(t.green), None),
                tpl_text("chip", "已移动", Some(t.accent), None),
            ]),
            text("血量 / 补给 / 士气（progress widget）", 12.0, t.muted),
            progress("bar_hp", 0.72, t.green),
            progress("bar_supply", 0.45, t.gold),
            progress("bar_morale", 0.9, t.accent),
            UiNode {
                id: Some("hp_label".into()),
                kind: UiKind::Text,
                text: Some(TextSpec {
                    content: "HP 72%".into(),
                    font_size: Some(11.5),
                    color: Some(t.muted),
                    ..default()
                }),
                ..default()
            },
            text("战报（scroll widget · 滚轮滚动）", 12.0, t.muted),
            UiNode {
                id: Some("log_scroll".into()),
                kind: UiKind::Scroll,
                style: UiStyle {
                    width: percent(100.0),
                    height: px(110.0),
                    flex_direction: Some("column".into()),
                    gap: Some(4.0),
                    padding: UiEdges::all(8.0),
                    background: Some(t.panel_light),
                    border: Some(UiBorder { width: 1.0, color: Some(t.border) }),
                    radius: Some(4.0),
                    ..default()
                },
                children: (1..=14)
                    .map(|i| {
                        text(
                            &format!("回合 {i} · 蓝方 Tank A 攻击红方 Infantry 3，命中，压制 +1"),
                            11.5,
                            if i % 2 == 0 { t.text } else { t.muted },
                        )
                        .with_style(UiStyle { width: percent(100.0), ..default() })
                    })
                    .collect(),
                ..default()
            },
        ]);

    // 右上角 HUD 角标（绝对定位）。
    let corner = UiNode::node()
        .with_id("hud_corner")
        .with_style(UiStyle {
            position_type: Some("absolute".into()),
            right: px(16.0),
            top: px(16.0),
            flex_direction: Some("column".into()),
            align_items: Some("flex_end".into()),
            gap: Some(6.0),
            ..default()
        })
        .with_children(vec![
            tpl_text("chip", "回合 12 · 蓝方", Some(t.accent), None),
            tpl_text("label", "FPS 60 · RTX 3090", Some(t.muted), Some(11.0)),
        ]);

    // 右下角图片 widget（asset 相对路径）。
    let image_corner = UiNode::node()
        .with_style(UiStyle {
            position_type: Some("absolute".into()),
            right: px(16.0),
            bottom: px(16.0),
            flex_direction: Some("column".into()),
            align_items: Some("flex_end".into()),
            gap: Some(6.0),
            ..default()
        })
        .with_children(vec![
            UiNode {
                kind: UiKind::Image,
                image: Some("buildings/preview.png".into()),
                style: UiStyle {
                    width: px(180.0),
                    height: px(112.0),
                    border: Some(UiBorder { width: 1.0, color: Some(t.border) }),
                    radius: Some(6.0),
                    ..default()
                },
                ..default()
            },
            tpl_text("label", "image widget · asset 相对路径", Some(t.muted), Some(10.5)),
        ]);

    // 左下角标 + 半透明悬浮徽章（opacity / z_index 演示，压住面板右缘）。
    let bottom_left = tpl_text(
        "label",
        "绝对定位角标 · 模板 / diff / 动作事件见 PORTING.md 阶段 2b",
        Some(t.muted),
        Some(11.0),
    )
    .with_style(UiStyle {
        position_type: Some("absolute".into()),
        left: px(24.0),
        bottom: px(16.0),
        ..default()
    });

    let opacity_badge = UiNode::node()
        .with_id("opacity_badge")
        .with_style(UiStyle {
            position_type: Some("absolute".into()),
            left: px(452.0),
            top: px(56.0),
            padding: UiEdges::axes(8.0, 4.0),
            background: Some(t.accent),
            radius: Some(4.0),
            opacity: Some(0.65),
            z_index: Some(5),
            ..default()
        })
        .with_children(vec![text("opacity 0.65 · z_index 5", 11.0, rgba(255.0, 255.0, 255.0, 255.0))]);

    UiTree {
        root: UiNode::node()
            .with_id("root")
            .with_style(UiStyle {
                position_type: Some("absolute".into()),
                width: percent(100.0),
                height: percent(100.0),
                ..default()
            })
            .with_children(vec![panel, corner, image_corner, bottom_left, opacity_badge]),
    }
}

fn stat_row(key: &str, value: &str) -> UiNode {
    UiNode::template("stat_row")
        .with_text(TextSpec { content: key.into(), ..default() })
        .with_children(vec![text(value, 11.5, [217.0, 226.0, 234.0, 255.0])])
}

/// 按 id 找节点（演示 diff 用）。
fn find_by_id_mut<'a>(node: &'a mut UiNode, id: &str) -> Option<&'a mut UiNode> {
    if node.id.as_deref() == Some(id) {
        return Some(node);
    }
    for child in &mut node.children {
        if let Some(found) = find_by_id_mut(child, id) {
            return Some(found);
        }
    }
    None
}

/// 第 40 帧 bump revision：改进度条数值/颜色与标签文本，验证按 id diff
/// 复用实体（无 id 子树才整体重建）。截图（第 90 帧）呈现更新后状态。
fn demo_revision(mut frame: ResMut<UiFrame>, mut frames: Local<u32>, mut done: Local<bool>) {
    *frames += 1;
    if *done || *frames < 40 {
        return;
    }
    *done = true;
    let t = UiTheme::default();
    if let Some(tree) = &mut frame.tree {
        if let Some(bar) = find_by_id_mut(&mut tree.root, "bar_hp") {
            bar.progress = Some(0.35);
            bar.style.background = Some(t.hp_color(0.35));
        }
        if let Some(label) = find_by_id_mut(&mut tree.root, "hp_label") {
            label.text = Some(TextSpec {
                content: "HP 35%（revision 2 · 按 id diff 更新）".into(),
                font_size: Some(11.5),
                color: Some(t.red),
                ..default()
            });
        }
    }
    frame.revision = 2;
    println!("[ui_gallery] revision 2：bar_hp 0.72→0.35（绿→红），hp_label 文本更新");
}

fn main() {
    let mut out = PathBuf::from("/tmp/hexfield/ui_gallery.png");
    let mut width = 1600u32;
    let mut height = 900u32;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--out" => out = PathBuf::from(args.next().expect("--out 需要路径")),
            "--width" => width = args.next().unwrap().parse().unwrap(),
            "--height" => height = args.next().unwrap().parse().unwrap(),
            other => eprintln!("未知参数：{other}"),
        }
    }
    if let Some(parent) = out.parent() {
        std::fs::create_dir_all(parent).expect("创建输出目录");
    }

    let mut cfg = EngineConfig::default();
    cfg.width = width;
    cfg.height = height;

    let tree = gallery_tree(&UiTheme::default());
    let (mut app, tick) = hexfield_render::headless::ui(tree, cfg, out.clone(), None);
    app.add_systems(Update, demo_revision);
    hexfield_render::headless::run(app, tick);
    println!("输出：{}", out.display());
}