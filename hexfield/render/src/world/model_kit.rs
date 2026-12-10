//! 兵模工具箱：与 `web3d/js/world/model_kit.js` 一一对应的几何图元、阵营配色
//! 与常用零件（负重轮、履带环、烟幕发射器、天线、舱盖、军徽、旋翼）。
//!
//! 坐标约定与 Web 版完全一致：单位 = 米，**+X 为车头/炮口方向**，+Y 向上，Z 左右。
//! 所有函数只把几何追加到 [`MeshBuilder`]，最终由模型组装层统一乘 `UNIT_SCALE`。

use super::mesh_kit::MeshBuilder;
use bevy::prelude::*;

/// 全局模型放大系数（与 Web 版 `models.js` 的 `UNIT_SCALE` 相同）。
pub const UNIT_SCALE: f32 = 1.3;

/* ------------------------------------------------------------------ */
/* 配色                                                                */
/* ------------------------------------------------------------------ */

/// Web 版 `PAL` 调色板（sRGB 十六进制）。
pub mod palette {
    pub const METAL: u32 = 0x383c3e;
    pub const METAL_LIGHT: u32 = 0x606466;
    pub const TRACK: u32 = 0x26282a;
    pub const TIRE: u32 = 0x1e1e20;
    pub const GLASS: u32 = 0x334047;
    pub const OLIVE: u32 = 0x6c7442;
    pub const OLIVE_DARK: u32 = 0x4a522e;
    pub const WHITE: u32 = 0xeef0ec;
    pub const CANVAS_TOP: u32 = 0x605c4a;
    pub const SAND: u32 = 0x968a6a;
    pub const CAMO: u32 = 0x586446;
    pub const CAMO_DARK: u32 = 0x404a34;
    pub const WOOD: u32 = 0x7e603a;
    pub const WOOD_TOP: u32 = 0x9c7a4c;
    pub const SOVIET_RED: u32 = 0xc63e32;
}

/// 阵营主色/暗色/受光面亮色。
#[derive(Clone, Copy)]
pub struct Shades {
    pub main: Color,
    pub dark: Color,
    pub light: Color,
}

/// 双方共用的现实军械涂装：中性灰绿，不再用蓝/红区分阵营。
///
/// 阵营区分完全交给屏幕空间兵牌（剪影颜色、边框与顶部血条）。
pub fn team_shades(_side: u8) -> Shades {
    Shades {
        main: rgb(0x6d7465),
        dark: rgb(0x4b5245),
        light: rgb(0x8b9280),
    }
}

/// sRGB 十六进制颜色。
pub fn rgb(hex: u32) -> Color {
    Color::srgb_u8(
        ((hex >> 16) & 0xff) as u8,
        ((hex >> 8) & 0xff) as u8,
        (hex & 0xff) as u8,
    )
}

/// 按 three.js `g()` 的顺序应用旋转：先 X、再 Y、最后 Z。
pub fn quat_xyz(rot_x: f32, rot_y: f32, rot_z: f32) -> Quat {
    Quat::from_rotation_z(rot_z) * Quat::from_rotation_y(rot_y) * Quat::from_rotation_x(rot_x)
}

/* ------------------------------------------------------------------ */
/* 几何图元                                                            */
/* ------------------------------------------------------------------ */

/// 前后两个矩形截面拉出的八面体（船形车首、楔形首上装甲、尾舱收口）。
#[allow(clippy::too_many_arguments)]
pub fn bow(
    mb: &mut MeshBuilder,
    x0: f32,
    x1: f32,
    w0: f32,
    w1: f32,
    top0: f32,
    top1: f32,
    bot0: f32,
    bot1: f32,
    color: Color,
) {
    let v = [
        Vec3::new(x0, top0, -w0),
        Vec3::new(x0, top0, w0),
        Vec3::new(x0, bot0, w0),
        Vec3::new(x0, bot0, -w0),
        Vec3::new(x1, top1, -w1),
        Vec3::new(x1, top1, w1),
        Vec3::new(x1, bot1, w1),
        Vec3::new(x1, bot1, -w1),
    ];
    let center = v.iter().copied().fold(Vec3::ZERO, |a, b| a + b) / 8.0;
    let idx = [
        [0, 1, 5],
        [0, 5, 4],
        [3, 7, 6],
        [3, 6, 2],
        [1, 2, 6],
        [1, 6, 5],
        [0, 4, 7],
        [0, 7, 3],
        [4, 5, 6],
        [4, 6, 7],
        [0, 3, 2],
        [0, 2, 1],
    ];
    for [a, b, c] in idx {
        mb.tri_auto([v[a], v[b], v[c]], center, color);
    }
}

/// 顶视轮廓沿高度拉伸成多面体（顶面可按 `k_top` 内收），用于棱角炮塔。
/// `pts` 为 `[x, z]` 序列；内部自动纠正环绕方向，保证面朝外。
pub fn taper_prism(
    mb: &mut MeshBuilder,
    pts: &[[f32; 2]],
    y0: f32,
    y1: f32,
    k_top: f32,
    color: Color,
) {
    let mut area = 0.0;
    for i in 0..pts.len() {
        let (x0, z0) = (pts[i][0], pts[i][1]);
        let (x1, z1) = (pts[(i + 1) % pts.len()][0], pts[(i + 1) % pts.len()][1]);
        area += x0 * z1 - x1 * z0;
    }
    let ring: Vec<[f32; 2]> = if area > 0.0 {
        pts.iter().rev().copied().collect()
    } else {
        pts.to_vec()
    };
    let n = ring.len() as f32;
    let cx = ring.iter().map(|p| p[0]).sum::<f32>() / n;
    let cz = ring.iter().map(|p| p[1]).sum::<f32>() / n;
    let center = Vec3::new(cx, (y0 + y1) * 0.5, cz);
    let bot = |p: &[f32; 2], y: f32| Vec3::new(p[0], y, p[1]);
    let top =
        |p: &[f32; 2], y: f32| Vec3::new(cx + (p[0] - cx) * k_top, y, cz + (p[1] - cz) * k_top);
    let top_center = Vec3::new(cx, y1, cz);
    let bot_center = Vec3::new(cx, y0, cz);
    for i in 0..ring.len() {
        let a = &ring[i];
        let b = &ring[(i + 1) % ring.len()];
        mb.tri_auto([bot(a, y0), bot(b, y0), top(b, y1)], center, color);
        mb.tri_auto([bot(a, y0), top(b, y1), top(a, y1)], center, color);
        mb.tri_auto([top_center, top(a, y1), top(b, y1)], center, color);
        mb.tri_auto([bot_center, bot(b, y0), bot(a, y0)], center, color);
    }
}

/// 标准装甲车横剖面（10 点闭环，`[y, z]` 序列，右半 + 左半镜像）。
#[allow(clippy::too_many_arguments)]
pub fn hull_section(
    w_bot: f32,
    w_max: f32,
    w_roof: f32,
    y_bot: f32,
    y_chine: f32,
    y_shoulder: f32,
    y_roof: f32,
) -> Vec<[f32; 2]> {
    let half = [
        [y_bot, 0.0],
        [y_bot, w_bot],
        [y_chine, w_max * 0.88],
        [y_shoulder, w_max],
        [y_roof, w_roof],
        [y_roof, 0.0],
    ];
    let mut out = half.to_vec();
    for i in (1..5).rev() {
        out.push([half[i][0], -half[i][1]]);
    }
    out
}

/// 剖面放样：把若干横剖面（`(x, pts)`，点数必须一致）沿 +X 连成壳体。
/// 法线由「背离形心」统一校正，调用方不必关心顶点环绕方向。
pub fn profile_hull(mb: &mut MeshBuilder, stations: &[(f32, Vec<[f32; 2]>)], color: Color) {
    if stations.len() < 2 {
        return;
    }
    let n = stations[0].1.len();
    let p = |x: f32, pt: &[f32; 2]| Vec3::new(x, pt[0], pt[1]);
    let mut center = Vec3::ZERO;
    let mut count = 0.0;
    for (x, pts) in stations {
        for pt in pts {
            center += Vec3::new(*x, pt[0], pt[1]);
            count += 1.0;
        }
    }
    if count > 0.0 {
        center /= count;
    }
    for s in 0..stations.len() - 1 {
        let (ax, a_pts) = &stations[s];
        let (bx, b_pts) = &stations[s + 1];
        for i in 0..n {
            let j = (i + 1) % n;
            mb.tri_auto(
                [p(*ax, &a_pts[i]), p(*ax, &a_pts[j]), p(*bx, &b_pts[j])],
                center,
                color,
            );
            mb.tri_auto(
                [p(*ax, &a_pts[i]), p(*bx, &b_pts[j]), p(*bx, &b_pts[i])],
                center,
                color,
            );
        }
    }
    let cap = |mb: &mut MeshBuilder, station: &(f32, Vec<[f32; 2]>)| {
        let (x, pts) = station;
        let mut cy = 0.0;
        let mut cz = 0.0;
        for pt in pts {
            cy += pt[0] / n as f32;
            cz += pt[1] / n as f32;
        }
        let c = Vec3::new(*x, cy, cz);
        for i in 0..n {
            let j = (i + 1) % n;
            mb.tri_auto([p(*x, &pts[i]), p(*x, &pts[j]), c], center, color);
        }
    };
    cap(mb, &stations[0]);
    cap(mb, &stations[stations.len() - 1]);
}

/// 压扁的圆柱（椭圆截面），轴向 Y：炮塔座圈、指挥塔、车轮都用它。
#[allow(clippy::too_many_arguments)]
pub fn oval(
    mb: &mut MeshBuilder,
    r_top: f32,
    r_bot: f32,
    h: f32,
    seg: usize,
    sx: f32,
    sz: f32,
    color: Color,
    center: Vec3,
) {
    mb.cylinder_scaled(center, r_top, r_bot, h, seg, sx, sz, color);
}

/// 车轮（负重轮/诱导轮）：轮盘 + 亮色轮毂。
#[allow(clippy::too_many_arguments)]
pub fn road_wheel(
    mb: &mut MeshBuilder,
    r: f32,
    w: f32,
    color: Color,
    hub_color: Color,
    x: f32,
    y: f32,
    z: f32,
) {
    let axle = Quat::from_rotation_x(std::f32::consts::FRAC_PI_2);
    mb.cylinder_axis(Vec3::new(x, y, z), r, r, w, 10, axle, color);
    mb.cylinder_axis(
        Vec3::new(x, y, z),
        r * 0.42,
        r * 0.42,
        w * 1.12,
        6,
        axle,
        hub_color,
    );
}

/// 主动轮：轮盘 + 一圈轮齿。
#[allow(clippy::too_many_arguments)]
pub fn sprocket(
    mb: &mut MeshBuilder,
    r: f32,
    w: f32,
    color: Color,
    teeth_color: Color,
    x: f32,
    y: f32,
    z: f32,
    teeth: usize,
) {
    let axle = Quat::from_rotation_x(std::f32::consts::FRAC_PI_2);
    mb.cylinder_axis(Vec3::new(x, y, z), r * 0.72, r * 0.72, w, 12, axle, color);
    for i in 0..teeth {
        let a = (i as f32 / teeth as f32) * std::f32::consts::TAU;
        let rot = Quat::from_rotation_z(a);
        let center = Vec3::new(x + a.cos() * r * 0.86, y + a.sin() * r * 0.86, z);
        mb.box_rot(center, Vec3::new(0.14, 0.12, w * 0.5), rot, teeth_color);
    }
}

/// 履带环：下支 + 上支 + 前后圆弧，中间留空以露出负重轮。
#[allow(clippy::too_many_arguments)]
pub fn track_loop(
    mb: &mut MeshBuilder,
    len: f32,
    w: f32,
    z: f32,
    y_bot: f32,
    r: f32,
    color: Color,
) {
    let half = len / 2.0 - r;
    let yc = y_bot + r;
    let axle = Quat::from_rotation_x(std::f32::consts::FRAC_PI_2);
    mb.box_(
        Vec3::new(0.0, y_bot + 0.07, z),
        Vec3::new(half * 2.0, 0.14, w),
        color,
    );
    mb.box_(
        Vec3::new(0.0, yc + r - 0.06, z),
        Vec3::new(half * 2.0, 0.13, w),
        color,
    );
    for sx in [-1.0, 1.0] {
        mb.cylinder_axis(Vec3::new(sx * half, yc, z), r, r, w, 14, axle, color);
    }
}

/// 烟幕弹发射器：`rows × cols` 管，射向由 `yaw` 给定（0 = 车头方向）。
#[allow(clippy::too_many_arguments)]
pub fn smoke_bank(
    mb: &mut MeshBuilder,
    color: Color,
    x: f32,
    y: f32,
    z: f32,
    yaw: f32,
    cols: usize,
    rows: usize,
    r: f32,
    len: f32,
) {
    let dx = yaw.cos();
    let dz = yaw.sin();
    let px = -yaw.sin();
    let pz = yaw.cos();
    let rot =
        Quat::from_rotation_y(-yaw) * Quat::from_rotation_z(-std::f32::consts::FRAC_PI_2 + 0.20);
    for i in 0..cols * rows {
        let col = (i % cols) as f32 - (cols as f32 - 1.0) / 2.0;
        let row = (i / cols) as f32 - (rows as f32 - 1.0) / 2.0;
        let center = Vec3::new(
            x + px * col * (r * 2.9) + dx * len * 0.42,
            y + row * (r * 2.7),
            z + pz * col * (r * 2.9) + dz * len * 0.42,
        );
        mb.cylinder_axis(center, r, r, len, 6, rot, color);
    }
}

/// 天线：细杆 + 底部绝缘座。
pub fn antenna(mb: &mut MeshBuilder, color: Color, x: f32, y: f32, z: f32, len: f32, tilt: f32) {
    mb.cylinder(
        Vec3::new(x, y + 0.06, z),
        0.055,
        0.12,
        6,
        rgb(palette::METAL),
    );
    let rot = Quat::from_rotation_z(tilt);
    mb.cylinder_axis(
        Vec3::new(x, y + 0.12 + len / 2.0, z),
        0.018,
        0.028,
        len,
        5,
        rot,
        color,
    );
}

/// 舱盖：圆盘 + 一圈潜望镜/铰链细节。
#[allow(clippy::too_many_arguments)]
pub fn hatch(
    mb: &mut MeshBuilder,
    r: f32,
    color: Color,
    rim_color: Color,
    x: f32,
    y: f32,
    z: f32,
    periscopes: usize,
) {
    mb.cylinder(Vec3::new(x, y + 0.035, z), r, 0.07, 14, rim_color);
    mb.cylinder(Vec3::new(x, y + 0.085, z), r * 0.78, 0.06, 14, color);
    for i in 0..periscopes {
        let a = -0.9 + (i as f32 - (periscopes as f32 - 1.0) / 2.0) * 0.55;
        mb.box_(
            Vec3::new(x + a.cos() * (r + 0.12), y + 0.06, z + a.sin() * (r + 0.12)),
            Vec3::new(0.10, 0.09, 0.14),
            rgb(palette::GLASS),
        );
    }
}

/// 平放在顶面的五角星涂装（与 three.js `starDecal` 的坐标变换一致）。
pub fn star_decal(
    mb: &mut MeshBuilder,
    radius: f32,
    color: Color,
    x: f32,
    y: f32,
    z: f32,
    rot_y: f32,
) {
    let mut pts = Vec::with_capacity(10);
    for i in 0..10 {
        let ang = -std::f32::consts::FRAC_PI_2 + i as f32 * std::f32::consts::PI / 5.0;
        let r = if i % 2 == 0 { radius } else { radius * 0.44 };
        // ShapeGeometry 在 XY 平面，rotateX(-π/2) 后为 (px, 0, -py)
        let local = Vec3::new(ang.cos() * r, 0.0, -ang.sin() * r);
        pts.push(Quat::from_rotation_y(rot_y) * local + Vec3::new(x, y, z));
    }
    let center = pts.iter().copied().fold(Vec3::ZERO, |a, b| a + b) / 10.0;
    for i in 0..10 {
        let j = (i + 1) % 10;
        mb.tri([center, pts[i], pts[j]], Vec3::Y, color);
    }
}

/// 苏/俄军徽：暗色描边 + 白圈 + 红星三层。
pub fn soviet_star(mb: &mut MeshBuilder, radius: f32, x: f32, y: f32, z: f32, rot_y: f32) {
    star_decal(mb, radius, rgb(palette::TRACK), x, y, z, rot_y);
    star_decal(
        mb,
        radius * 0.84,
        rgb(palette::WHITE),
        x,
        y + 0.02,
        z,
        rot_y,
    );
    star_decal(
        mb,
        radius * 0.6,
        rgb(palette::SOVIET_RED),
        x,
        y + 0.04,
        z,
        rot_y,
    );
}

/// 旋翼桨叶（不透明部分：桨毂 + 桨叶）。
pub fn rotor_blades(mb: &mut MeshBuilder, radius: f32, count: usize) {
    let metal = rgb(palette::METAL);
    let light = rgb(palette::METAL_LIGHT);
    mb.cylinder(Vec3::ZERO, radius * 0.055 + 0.08, 0.22, 8, metal);
    for i in 0..count {
        let ang = i as f32 / count as f32 * std::f32::consts::TAU;
        let rot = Quat::from_rotation_y(-ang);
        let center = rot * Vec3::new(radius / 2.0, 0.0, 0.0);
        mb.box_rot(
            center,
            Vec3::new(radius, 0.09, (radius * 0.1f32).max(0.42)),
            rot,
            light,
        );
    }
}

/// 旋翼盘（半透明，表现高速旋转的视觉残留）。
pub fn rotor_disc(mb: &mut MeshBuilder, radius: f32) {
    mb.cylinder(
        Vec3::new(0.0, -0.05, 0.0),
        radius * 0.99,
        0.02,
        26,
        rgb(palette::METAL_LIGHT),
    );
}

/// 完成一个模型部件：统一放大并生成 Mesh。
pub fn finish(mut mb: MeshBuilder) -> Mesh {
    mb.scale_positions(UNIT_SCALE);
    mb.build()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_teams_use_the_same_drab_palette() {
        let a = team_shades(0);
        let b = team_shades(1);
        assert_eq!(a.main, b.main);
        assert_eq!(a.dark, b.dark);
        assert_eq!(a.light, b.light);
    }
}
