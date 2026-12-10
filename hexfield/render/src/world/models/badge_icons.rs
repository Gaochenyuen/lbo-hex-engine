//! 内置军事模型的兵牌徽章/武器剪影（feature `military-models`）。
//!
//! 绘制坐标与旧版 badges.rs 逐值一致；通过 [`register_badge_icons`]
//! 注册进通用 [`crate::badges::BadgeIcons`]。

use crate::badges::{rot, quad, BadgeIcons, Canvas, Pt, WHITE};
use bevy::prelude::*;

/* ------------------------------------------------------------------ */
/* 步兵徽章 / 武器                                                     */
/* ------------------------------------------------------------------ */

pub fn draw_badge(canvas: &mut Canvas, kind: &str, color: [f32; 4]) {
    match kind {
        // 步兵班：盾牌中央一枚“人”字形军衔符号。
        "InfantrySquad" => {
            draw_shield(canvas, color);
            canvas.stroke(&[Pt::new(64.0, 26.0), Pt::new(48.0, 56.0)], 5.2, WHITE);
            canvas.stroke(&[Pt::new(64.0, 26.0), Pt::new(80.0, 56.0)], 5.2, WHITE);
        }
        // 机械化步兵班：盾牌中央齿轮，表示乘车作战的机械化步兵。
        "MechInfantry" => {
            draw_shield(canvas, color);
            draw_gear(canvas, Vec2::new(64.0, 42.0), 11.5, 8, WHITE);
            canvas.fill_circle(64.0, 42.0, 4.0, color);
        }
        // 武器班：盾牌中央实心三角形，与步兵班的“人”字徽记区分。
        "WeaponsSquad" => {
            draw_shield(canvas, color);
            canvas.fill_poly(
                &[
                    Pt::new(64.0, 25.0),
                    Pt::new(81.0, 56.0),
                    Pt::new(47.0, 56.0),
                ],
                WHITE,
            );
        }
        _ => {
            canvas.fill_poly(
                &[
                    Pt::new(64.0, 4.0),
                    Pt::new(94.0, 39.0),
                    Pt::new(64.0, 74.0),
                    Pt::new(34.0, 39.0),
                ],
                color,
            );
            canvas.fill_poly(
                &[
                    Pt::new(71.0, 14.0),
                    Pt::new(53.0, 41.0),
                    Pt::new(63.0, 41.0),
                    Pt::new(56.0, 64.0),
                    Pt::new(76.0, 34.0),
                    Pt::new(66.0, 34.0),
                ],
                WHITE,
            );
        }
    }
}

pub fn draw_gear(canvas: &mut Canvas, center: Vec2, radius: f32, teeth: usize, color: [f32; 4]) {
    canvas.fill_circle(center.x, center.y, radius, color);
    let tooth = radius * 0.38;
    for i in 0..teeth {
        let a = i as f32 / teeth as f32 * std::f32::consts::TAU;
        let dir = Vec2::new(a.cos(), a.sin());
        let side = Vec2::new(-dir.y, dir.x);
        let c = center + dir * (radius + tooth * 0.45);
        let h = tooth * 0.42;
        let w = tooth * 0.30;
        let pts = [
            Pt(c + side * w - dir * h),
            Pt(c - side * w - dir * h),
            Pt(c - side * w + dir * h),
            Pt(c + side * w + dir * h),
        ];
        canvas.fill_poly(&pts, color);
    }
}

pub fn draw_shield(canvas: &mut Canvas, color: [f32; 4]) {
    let mut pts = vec![Pt::new(37.0, 8.0), Pt::new(91.0, 8.0), Pt::new(91.0, 45.0)];
    pts.extend(quad(
        Vec2::new(91.0, 45.0),
        Vec2::new(82.0, 63.0),
        Vec2::new(64.0, 73.0),
        8,
    ));
    pts.extend(quad(
        Vec2::new(64.0, 73.0),
        Vec2::new(46.0, 63.0),
        Vec2::new(37.0, 45.0),
        8,
    ));
    canvas.fill_poly(&pts, color);
}

pub fn draw_headquarters(canvas: &mut Canvas, color: [f32; 4]) {
    canvas.stroke(&[Pt::new(46.0, 65.0), Pt::new(46.0, 9.0)], 5.0, color);
    let mut flag = vec![Pt::new(48.0, 11.0)];
    flag.extend(quad(
        Vec2::new(48.0, 11.0),
        Vec2::new(66.0, 1.0),
        Vec2::new(86.0, 13.0),
        8,
    ));
    flag.extend(quad(
        Vec2::new(86.0, 13.0),
        Vec2::new(66.0, 24.0),
        Vec2::new(48.0, 21.0),
        8,
    ));
    canvas.fill_poly(&flag, color);
    canvas.fill_poly(
        &[
            Pt::new(66.0, 9.0),
            Pt::new(70.0, 17.0),
            Pt::new(78.0, 17.0),
            Pt::new(72.0, 22.0),
            Pt::new(74.0, 30.0),
            Pt::new(66.0, 25.0),
            Pt::new(58.0, 30.0),
            Pt::new(60.0, 22.0),
            Pt::new(54.0, 17.0),
            Pt::new(62.0, 17.0),
        ],
        WHITE,
    );
}

pub fn tube(canvas: &mut Canvas, x: f32, y: f32, len: f32, th: f32, color: [f32; 4]) {
    canvas.round_rect(x, y - th * 0.5, len, th, th * 0.5, color);
}

pub fn draw_weapon(canvas: &mut Canvas, kind: &str, color: [f32; 4]) {
    match kind {
        "AaInfantry" => draw_stinger(canvas, color),
        "Atgm" => draw_tow(canvas, color),
        "Javelin" => draw_javelin(canvas, color),
        "Sniper" => draw_sniper(canvas, color),
        "HmgGunner" => draw_hmg(canvas, color),
        "Grenadier" => draw_grenade(canvas, color),
        "WeaponsSquad" => draw_hmg(canvas, color),
        "MortarSquad" => draw_mortar(canvas, color),
        _ => draw_rifle(canvas, color),
    }
}

pub fn draw_stinger(canvas: &mut Canvas, color: [f32; 4]) {
    let cx = 64.0;
    let cy = 50.0;
    let angle = -std::f32::consts::FRAC_PI_6;
    let map = |x: f32, y: f32| {
        Pt::new(
            cx + x * angle.cos() - y * angle.sin(),
            cy + x * angle.sin() + y * angle.cos(),
        )
    };
    let mut rect = Vec::new();
    for (x, y) in [(-40.0, -6.0), (33.0, -6.0), (33.0, 6.0), (-40.0, 6.0)] {
        rect.push(map(x, y));
    }
    canvas.fill_poly(&rect, color);
    canvas.fill_poly(&[map(33.0, -6.0), map(48.0, 0.0), map(33.0, 6.0)], color);
    canvas.fill_poly(
        &[
            map(-6.0, -18.0),
            map(12.0, -18.0),
            map(12.0, -9.0),
            map(-6.0, -9.0),
        ],
        color,
    );
    canvas.fill_poly(
        &[
            map(-10.0, 6.0),
            map(-10.0, 20.0),
            map(-3.0, 20.0),
            map(-3.0, 6.0),
        ],
        color,
    );
    canvas.fill_poly(
        &[map(6.0, -27.0), map(19.0, -24.0), map(12.0, -18.0)],
        color,
    );
}

pub fn draw_tow(canvas: &mut Canvas, color: [f32; 4]) {
    tube(canvas, 23.0, 32.0, 78.0, 10.0, color);
    canvas.round_rect(42.0, 19.0, 20.0, 13.0, 3.0, color);
    canvas.stroke(&[Pt::new(58.0, 38.0), Pt::new(42.0, 68.0)], 4.0, color);
    canvas.stroke(&[Pt::new(58.0, 38.0), Pt::new(76.0, 68.0)], 4.0, color);
    canvas.stroke(&[Pt::new(58.0, 38.0), Pt::new(58.0, 64.0)], 4.0, color);
    canvas.round_rect(94.0, 27.0, 12.0, 9.0, 2.0, color);
}

pub fn draw_javelin(canvas: &mut Canvas, color: [f32; 4]) {
    tube(canvas, 19.0, 36.0, 70.0, 9.0, color);
    canvas.fill_poly(
        &[
            Pt::new(89.0, 31.0),
            Pt::new(104.0, 36.0),
            Pt::new(89.0, 41.0),
        ],
        color,
    );
    canvas.round_rect(46.0, 16.0, 24.0, 15.0, 3.0, color);
    canvas.fill_poly(
        &[
            Pt::new(50.0, 41.0),
            Pt::new(50.0, 57.0),
            Pt::new(59.0, 57.0),
            Pt::new(59.0, 41.0),
        ],
        color,
    );
    canvas.fill_poly(
        &[
            Pt::new(72.0, 40.0),
            Pt::new(66.0, 63.0),
            Pt::new(76.0, 40.0),
        ],
        color,
    );
}

pub fn draw_sniper(canvas: &mut Canvas, color: [f32; 4]) {
    canvas.fill_poly(
        &[
            Pt::new(14.0, 50.0),
            Pt::new(34.0, 42.0),
            Pt::new(39.0, 57.0),
            Pt::new(30.0, 62.0),
            Pt::new(16.0, 58.0),
        ],
        color,
    );
    tube(canvas, 35.0, 42.0, 30.0, 7.0, color);
    tube(canvas, 63.0, 38.0, 45.0, 3.2, color);
    canvas.round_rect(49.0, 25.0, 22.0, 8.0, 3.0, color);
    canvas.round_rect(37.0, 54.0, 8.0, 13.0, 2.0, color);
    canvas.stroke(&[Pt::new(78.0, 41.0), Pt::new(68.0, 66.0)], 3.0, color);
    canvas.stroke(&[Pt::new(78.0, 41.0), Pt::new(88.0, 66.0)], 3.0, color);
}

pub fn draw_hmg(canvas: &mut Canvas, color: [f32; 4]) {
    canvas.round_rect(38.0, 30.0, 34.0, 15.0, 3.0, color);
    tube(canvas, 70.0, 37.0, 43.0, 5.0, color);
    canvas.round_rect(24.0, 34.0, 17.0, 20.0, 2.0, color);
    canvas.stroke(&[Pt::new(56.0, 45.0), Pt::new(42.0, 68.0)], 4.0, color);
    canvas.stroke(&[Pt::new(56.0, 45.0), Pt::new(72.0, 68.0)], 4.0, color);
    canvas.stroke(&[Pt::new(56.0, 45.0), Pt::new(56.0, 65.0)], 4.0, color);
    canvas.stroke(
        &[
            Pt::new(52.0, 26.0),
            Pt::new(52.0, 30.0),
            Pt::new(62.0, 30.0),
        ],
        4.0,
        color,
    );
}

pub fn draw_grenade(canvas: &mut Canvas, color: [f32; 4]) {
    canvas.fill_circle(50.0, 29.0, 14.0, color);
    canvas.round_rect(42.0, 37.0, 25.0, 12.0, 4.0, color);
    tube(canvas, 66.0, 40.0, 20.0, 10.0, color);
    canvas.fill_poly(
        &[
            Pt::new(86.0, 35.0),
            Pt::new(98.0, 31.0),
            Pt::new(98.0, 49.0),
            Pt::new(86.0, 45.0),
        ],
        color,
    );
    canvas.fill_poly(
        &[
            Pt::new(44.0, 49.0),
            Pt::new(38.0, 66.0),
            Pt::new(48.0, 66.0),
            Pt::new(52.0, 49.0),
        ],
        color,
    );
    canvas.stroke(&[Pt::new(70.0, 45.0), Pt::new(60.0, 68.0)], 4.0, color);
    canvas.stroke(&[Pt::new(70.0, 45.0), Pt::new(82.0, 68.0)], 4.0, color);
}

/// 迫击炮侧视剪影：座板、近乎垂直的炮管、两脚架与瞄准具。
pub fn draw_mortar(canvas: &mut Canvas, color: [f32; 4]) {
    // 座板
    canvas.round_rect(30.0, 64.0, 62.0, 9.0, 3.5, color);
    canvas.round_rect(40.0, 61.0, 44.0, 7.0, 2.5, color);
    // 炮管（向后下方倾斜，炮口朝右上）
    canvas.stroke(&[Pt::new(53.0, 62.0), Pt::new(83.0, 16.0)], 8.4, color);
    canvas.stroke(&[Pt::new(80.0, 21.0), Pt::new(87.0, 8.0)], 10.5, color);
    // 两脚架
    canvas.stroke(&[Pt::new(70.0, 39.0), Pt::new(49.0, 64.0)], 4.2, color);
    canvas.stroke(&[Pt::new(70.0, 39.0), Pt::new(89.0, 64.0)], 4.2, color);
    canvas.fill_circle(70.0, 39.0, 4.6, color);
    // 瞄准具与高低机
    canvas.round_rect(74.0, 27.0, 15.0, 8.0, 2.0, color);
    canvas.fill_circle(75.0, 48.0, 5.0, color);
    canvas.stroke(&[Pt::new(75.0, 53.0), Pt::new(75.0, 58.0)], 3.0, color);
    // 一旁待装的迫击炮弹
    canvas.fill_poly(
        &[
            Pt::new(101.0, 57.0),
            Pt::new(104.0, 48.0),
            Pt::new(107.0, 57.0),
            Pt::new(107.0, 65.0),
            Pt::new(101.0, 65.0),
        ],
        color,
    );
    canvas.round_rect(99.0, 65.0, 10.0, 4.0, 1.5, color);
}

pub fn draw_rifle(canvas: &mut Canvas, color: [f32; 4]) {
    tube(canvas, 20.0, 42.0, 84.0, 6.0, color);
    canvas.fill_poly(
        &[
            Pt::new(22.0, 45.0),
            Pt::new(14.0, 58.0),
            Pt::new(27.0, 58.0),
            Pt::new(32.0, 45.0),
        ],
        color,
    );
    canvas.round_rect(66.0, 32.0, 17.0, 7.0, 2.0, color);
}

pub fn draw_mq9_top(canvas: &mut Canvas, color: [f32; 4]) {
    let mut body = vec![Pt::new(20.0, 40.0)];
    body.extend(quad(
        Vec2::new(20.0, 40.0),
        Vec2::new(42.0, 35.0),
        Vec2::new(94.0, 35.0),
        8,
    ));
    body.extend(quad(
        Vec2::new(94.0, 35.0),
        Vec2::new(108.0, 35.0),
        Vec2::new(116.0, 40.0),
        5,
    ));
    body.extend(quad(
        Vec2::new(116.0, 40.0),
        Vec2::new(108.0, 45.0),
        Vec2::new(94.0, 45.0),
        5,
    ));
    body.extend(quad(
        Vec2::new(94.0, 45.0),
        Vec2::new(42.0, 45.0),
        Vec2::new(20.0, 40.0),
        8,
    ));
    canvas.fill_poly(&body, color);

    let wing = vec![
        Pt::new(53.0, 38.0),
        Pt::new(58.0, 5.0),
        Pt::new(61.0, 2.0),
        Pt::new(64.0, 5.0),
        Pt::new(70.0, 38.0),
        Pt::new(70.0, 42.0),
        Pt::new(64.0, 75.0),
        Pt::new(61.0, 78.0),
        Pt::new(58.0, 75.0),
        Pt::new(53.0, 42.0),
    ];
    canvas.fill_poly(&wing, color);
    canvas.fill_rect(56.0, 2.0, 3.0, 7.0, color);
    canvas.fill_rect(56.0, 71.0, 3.0, 7.0, color);
    for sgn in [1.0f32, -1.0] {
        canvas.fill_poly(
            &[
                Pt::new(36.0, 40.0),
                Pt::new(19.0, 40.0 + sgn * 20.0),
                Pt::new(24.0, 40.0 + sgn * 23.0),
                Pt::new(40.0, 40.0 + sgn * 4.0),
            ],
            color,
        );
    }
    // 尾部三叶推进桨
    for i in 0..3 {
        let angle = i as f32 * std::f32::consts::TAU / 3.0;
        let p = rot(Vec2::new(0.0, -5.0), angle);
        canvas.fill_ellipse_rot(12.0 + p.x, 40.0 + p.y, 1.4, 5.2, angle, color);
    }
    canvas.fill_circle(12.0, 40.0, 2.2, color);
    canvas.fill_ellipse_rot(50.0, 40.0, 9.0, 4.5, 0.0, color);
    canvas.fill_circle(102.0, 40.0, 5.2, color);
}

/// 把军事徽章注册进通用兵牌图标表。
pub fn register_badge_icons(icons: &mut BadgeIcons) {
    icons.drawers.insert("InfantrySquad".into(), |c, col| draw_badge(c, "InfantrySquad", col));
    icons.drawers.insert("MechInfantry".into(), |c, col| draw_badge(c, "MechInfantry", col));
    icons.drawers.insert("WeaponsSquad".into(), |c, col| draw_badge(c, "WeaponsSquad", col));
    icons.drawers.insert("SpecialForces".into(), |c, col| draw_badge(c, "SpecialForces", col));
    icons.drawers.insert("Headquarters".into(), draw_headquarters);
    icons.drawers.insert("Atgm".into(), |c, col| draw_weapon(c, "Atgm", col));
    icons.drawers.insert("Javelin".into(), |c, col| draw_weapon(c, "Javelin", col));
    icons.drawers.insert("Sniper".into(), |c, col| draw_weapon(c, "Sniper", col));
    icons.drawers.insert("AaInfantry".into(), |c, col| draw_weapon(c, "AaInfantry", col));
    icons.drawers.insert("HmgGunner".into(), |c, col| draw_weapon(c, "HmgGunner", col));
    icons.drawers.insert("Grenadier".into(), |c, col| draw_weapon(c, "Grenadier", col));
    icons.drawers.insert("MortarSquad".into(), |c, col| draw_weapon(c, "MortarSquad", col));
    icons.drawers.insert("Drone".into(), draw_mq9_top);
    for name in ["AttackHeli", "TransportHeli", "HeavyTransportHeli"] {
        icons.top_view.insert(name.into());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::badges::{BadgeAssets, side_color};
    use crate::config::ModelDetail;
    use crate::registry::{ModelCache, ModelRegistry};
    use crate::view::SideStyle;

    #[test]
    fn squad_badges_use_distinct_symbols() {
        let mut icons = BadgeIcons::default();
        register_badge_icons(&mut icons);
        let mut registry = ModelRegistry::default();
        super::super::register_military_models(
            &mut registry,
            std::sync::Arc::new(super::super::figures::FigureLibrary::load(
                &crate::config::resolve_assets_dir(&None),
            )),
        );
        let sides = SideStyle::default_palette();
        let mut meshes = Assets::<Mesh>::default();
        let mut images = Assets::<Image>::default();
        let mut models = ModelCache::default();
        let mut badges = BadgeAssets::default();
        let pixels = |name: &str, badges: &mut BadgeAssets, models: &mut ModelCache, meshes: &mut Assets<Mesh>, images: &mut Assets<Image>| -> Vec<[u8; 4]> {
            let h = badges.get(name, 0, 0, ModelDetail::Low, &sides, &icons, &registry, models, meshes, images);
            images.get(&h).unwrap().data.as_ref().unwrap().chunks_exact(4).map(|p| [p[0], p[1], p[2], p[3]]).collect()
        };
        let infantry = pixels("InfantrySquad", &mut badges, &mut models, &mut meshes, &mut images);
        let mech = pixels("MechInfantry", &mut badges, &mut models, &mut meshes, &mut images);
        let weapons = pixels("WeaponsSquad", &mut badges, &mut models, &mut meshes, &mut images);
        let mortar = pixels("MortarSquad", &mut badges, &mut models, &mut meshes, &mut images);
        let grenadier = pixels("Grenadier", &mut badges, &mut models, &mut meshes, &mut images);
        assert_ne!(infantry, mech, "步兵班与机械化步兵班共用徽记");
        assert_ne!(weapons, mech, "武器班与机械化步兵班共用徽记");
        assert_ne!(infantry, weapons, "步兵班与武器班徽记相同");
        assert_ne!(mortar, grenadier, "迫击炮班仍使用榴弹发射器剪影");
        let _ = side_color(&sides, 0);
    }
}
