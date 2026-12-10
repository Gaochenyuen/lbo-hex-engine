//! 侦察战车：M1127 Stryker RV 与 BRDM-3。
//!
//! 逐项移植自 `web3d/js/world/models_scout.js`：M1127 的 8×8 底盘、
//! 栅栏装甲与 LRAS3 传感器；BRDM-3 的折角两栖车体、防浪板与小型锥形炮塔。

use super::super::mesh_kit::MeshBuilder;
use super::super::model_kit::*;
use bevy::prelude::*;

fn b(mb: &mut MeshBuilder, w: f32, h: f32, d: f32, c: Color, x: f32, y: f32, z: f32) {
    mb.box_(Vec3::new(x, y, z), Vec3::new(w, h, d), c);
}

fn brot(mb: &mut MeshBuilder, w: f32, h: f32, d: f32, c: Color, x: f32, y: f32, z: f32, rot: Quat) {
    mb.box_rot(Vec3::new(x, y, z), Vec3::new(w, h, d), rot, c);
}

/// 栅栏（格栅）装甲。
#[allow(clippy::too_many_arguments)]
fn slat_cage(
    mb: &mut MeshBuilder,
    x0: f32,
    len: f32,
    z: f32,
    y0: f32,
    y1: f32,
    stand: f32,
    bars: usize,
    color: Color,
) {
    let step = len / (bars as f32 - 1.0);
    for i in 0..bars {
        b(
            mb,
            0.04,
            y1 - y0,
            0.04,
            color,
            x0 - i as f32 * step,
            (y0 + y1) / 2.0,
            z,
        );
    }
    for y in [y0, y1] {
        b(mb, len + 0.1, 0.04, 0.04, color, x0 - len / 2.0, y, z);
    }
    let arms = ((len / 1.6).round() as usize).max(2);
    for i in 0..=arms {
        b(
            mb,
            0.05,
            0.05,
            stand,
            color,
            x0 - (i as f32 * len) / arms as f32,
            y1 - 0.04,
            z + z.signum() * -stand / 2.0,
        );
    }
}

/// 轮式底盘：一侧 `n` 个车轮（含轮毂与中央充放气阀）。
#[allow(clippy::too_many_arguments)]
fn wheel_set(
    mb: &mut MeshBuilder,
    n: usize,
    r: f32,
    w: f32,
    z: f32,
    positions: &[f32],
    color: Color,
    hub_color: Color,
) {
    let metal = rgb(palette::METAL);
    let metal_light = rgb(palette::METAL_LIGHT);
    let axle = Quat::from_rotation_x(std::f32::consts::FRAC_PI_2);
    for i in 0..n {
        let x = positions[i];
        mb.cylinder_axis(Vec3::new(x, r, z), r, r, w, 14, axle, color);
        mb.cylinder_axis(
            Vec3::new(x, r, z),
            r * 0.99,
            r * 0.99,
            w * 1.02,
            14,
            axle,
            metal,
        );
        mb.cylinder_axis(
            Vec3::new(x, r, z),
            r * 0.46,
            r * 0.46,
            w * 1.06,
            8,
            axle,
            hub_color,
        );
        mb.cylinder_axis(
            Vec3::new(x, r, z),
            r * 0.17,
            r * 0.17,
            w * 1.14,
            6,
            axle,
            metal,
        );
        for k in 0..5 {
            let a = (k as f32 / 5.0) * std::f32::consts::TAU;
            b(
                mb,
                0.07,
                0.07,
                0.05,
                metal_light,
                x + a.cos() * r * 0.28,
                r + a.sin() * r * 0.28,
                z + z.signum() * w * 0.56,
            );
        }
    }
}

pub struct M1127;
impl M1127 {
    pub const HW: f32 = 1.36;
    pub const FLOOR: f32 = 0.60;
    pub const DECK: f32 = 2.52;
    pub const CAB: f32 = 2.32;
    pub const WHEEL_R: f32 = 0.58;
    pub const WHEEL_W: f32 = 0.46;
    pub const WHEEL_Z: f32 = 1.16;
    pub const NOSE: f32 = 3.60;
    pub const TAIL: f32 = -3.48;
    pub const RING_X: f32 = 1.55;
    pub const RING_Y: f32 = 2.38;
}

pub fn build_m1127_body(side: u8, mb: &mut MeshBuilder) {
    let c = team_shades(side);
    let hw = M1127::HW;
    let floor = M1127::FLOOR;
    let deck = M1127::DECK;
    let cab = M1127::CAB;
    let wheel_r = M1127::WHEEL_R;
    let wheel_w = M1127::WHEEL_W;
    let wheel_z = M1127::WHEEL_Z;
    let nose = M1127::NOSE;
    let tail = M1127::TAIL;
    let metal = rgb(palette::METAL);
    let metal_light = rgb(palette::METAL_LIGHT);
    let olive_dark = rgb(palette::OLIVE_DARK);

    // 车体：按横剖面放样，只在折线处设站位
    let sec = |k: f32, y_bot: f32, y_roof: f32| {
        hull_section(
            0.95 * k,
            1.36 * k,
            1.20 * k,
            y_bot,
            y_bot + 0.12 * (y_roof - y_bot),
            y_bot + 0.88 * (y_roof - y_bot),
            y_roof,
        )
    };
    let stations: Vec<(f32, Vec<[f32; 2]>)> = [
        (-3.45, 0.93, 0.62, 2.38),
        (-3.05, 0.99, 0.60, 2.56),
        (-1.00, 1.00, 0.60, 2.60),
        (1.30, 1.00, 0.60, 2.60),
        (1.45, 1.00, 0.60, 2.38),
        (2.55, 1.00, 0.60, 2.38),
        (3.30, 1.00, 1.12, 2.38),
        (3.60, 0.62, 1.35, 1.90),
    ]
    .iter()
    .map(|(x, k, yb, yr)| (*x, sec(*k, *yb, *yr)))
    .collect();
    profile_hull(mb, &stations, c.main);

    // 8×8 行走机构
    for sgn in [1.0f32, -1.0] {
        wheel_set(
            mb,
            4,
            wheel_r,
            wheel_w,
            sgn * wheel_z,
            &[2.10, 0.85, -1.25, -2.50],
            rgb(palette::TIRE),
            metal_light,
        );
        for x in [2.10, 0.85, -1.25, -2.50] {
            b(
                mb,
                1.10,
                0.10,
                0.50,
                c.dark,
                x,
                floor + 0.10,
                sgn * (wheel_z + 0.02),
            );
        }
        b(mb, 6.30, 0.08, 0.06, metal, -0.30, 1.05, sgn * (hw + 0.02));
    }

    // 车头绞盘、大灯护网、拖钩
    b(mb, 0.34, 0.26, 0.82, metal, 3.48, 1.62, 0.0);
    mb.cylinder_axis(
        Vec3::new(3.42, 1.62, 0.0),
        0.12,
        0.12,
        0.72,
        8,
        Quat::from_rotation_z(std::f32::consts::FRAC_PI_2),
        metal_light,
    );
    b(mb, 0.40, 0.05, 0.05, metal, 3.48, 1.40, 0.0);
    for sgn in [1.0f32, -1.0] {
        b(mb, 0.20, 0.18, 0.20, metal_light, 3.52, 1.74, sgn * 0.60);
        b(mb, 0.06, 0.28, 0.28, metal, 3.64, 1.74, sgn * 0.60);
        b(mb, 0.18, 0.14, 0.18, metal, nose - 0.12, 1.44, sgn * 0.44);
    }

    // 车顶舱盖与设备
    hatch(mb, 0.36, c.dark, c.main, 2.55, cab, -0.72, 3);
    brot(
        mb,
        0.62,
        0.05,
        0.62,
        c.dark,
        2.86,
        cab + 0.34,
        -0.72,
        Quat::from_rotation_z(0.85),
    );
    hatch(mb, 0.36, c.dark, c.main, 1.85, cab, 0.78, 3);
    for sgn in [1.0f32, -1.0] {
        hatch(mb, 0.40, c.dark, c.main, -1.55, deck, sgn * 0.62, 2);
    }
    b(mb, 1.20, 0.16, 0.90, c.dark, -0.30, deck + 0.08, 0.0);
    b(mb, 0.94, 0.24, 0.62, olive_dark, -2.60, deck + 0.12, 0.72);
    b(mb, 0.80, 0.20, 0.52, olive_dark, -2.60, deck + 0.10, -0.72);

    // 尾部跳板
    bow(
        mb,
        tail,
        tail - 0.24,
        hw - 0.06,
        hw - 0.18,
        deck - 0.20,
        1.55,
        floor + 0.06,
        0.88,
        c.main,
    );
    b(mb, 0.12, 0.72, 2.00, metal, tail - 0.16, 1.60, 0.0);
    for sgn in [1.0f32, -1.0] {
        b(
            mb,
            0.12,
            0.16,
            0.18,
            rgb(palette::GLASS),
            tail + 0.04,
            1.58,
            sgn * 1.18,
        );
    }

    // 栅栏装甲
    for sgn in [1.0f32, -1.0] {
        slat_cage(
            mb,
            0.70,
            4.00,
            sgn * (hw + 0.30),
            1.34,
            2.42,
            0.30,
            9,
            metal,
        );
    }
    for i in 0..11 {
        b(
            mb,
            0.04,
            0.96,
            0.04,
            metal,
            tail - 0.24,
            1.88,
            -1.10 + i as f32 * 0.225,
        );
    }
    for y in [1.40f32, 2.36] {
        b(mb, 0.04, 0.04, 2.24, metal, tail - 0.24, y, 0.0);
    }

    // 军徽
    star_decal(
        mb,
        0.42,
        rgb(palette::WHITE),
        -2.80,
        deck + 0.08,
        -0.98,
        std::f32::consts::FRAC_PI_2,
    );

    // LRAS3
    mb.cylinder(Vec3::new(-3.10, deck + 0.09, 0.0), 0.20, 0.18, 10, c.dark);
    mb.cylinder(Vec3::new(-3.10, deck + 0.46, 0.0), 0.085, 0.60, 8, metal);
    b(mb, 0.50, 0.40, 0.44, c.dark, -3.10, deck + 0.94, 0.0);
    b(
        mb,
        0.06,
        0.22,
        0.28,
        rgb(palette::GLASS),
        -2.86,
        deck + 0.96,
        0.0,
    );
    b(mb, 0.18, 0.10, 0.18, metal_light, -3.10, deck + 1.18, 0.0);

    // 双鞭状天线
    antenna(mb, metal, -1.15, deck, 1.16, 1.85, 0.10);
    antenna(mb, metal, -2.90, deck, 1.16, 1.55, 0.12);
}

pub fn build_m1127_turret(side: u8, mb: &mut MeshBuilder) {
    let c = team_shades(side);
    let metal = rgb(palette::METAL);
    let metal_light = rgb(palette::METAL_LIGHT);
    let glass = rgb(palette::GLASS);
    let olive_dark = rgb(palette::OLIVE_DARK);
    let h = 0.10f32;

    mb.cylinder(Vec3::new(0.0, h / 2.0, 0.0), 0.28, h + 0.14, 12, c.dark);
    b(mb, 0.46, 0.36, 0.40, metal, -0.06, h + 0.34, 0.0);
    b(mb, 0.24, 0.22, 0.26, metal_light, 0.02, h + 0.62, -0.16);
    b(mb, 0.05, 0.13, 0.17, glass, 0.14, h + 0.62, -0.16);
    b(mb, 0.68, 0.22, 0.22, metal, 0.44, h + 0.40, 0.06);
    mb.cylinder_axis(
        Vec3::new(1.22, h + 0.40, 0.06),
        0.045,
        0.045,
        0.95,
        8,
        Quat::from_rotation_z(std::f32::consts::FRAC_PI_2),
        metal,
    );
    b(mb, 0.28, 0.20, 0.20, olive_dark, 0.12, h + 0.38, 0.30);
    brot(
        mb,
        0.05,
        0.42,
        0.72,
        metal,
        -0.30,
        h + 0.44,
        -0.30,
        Quat::from_rotation_x(-0.35),
    );
}

pub struct Brdm;
impl Brdm {
    pub const HW: f32 = 1.05;
    pub const HW_ROOF: f32 = 0.72;
    pub const FLOOR: f32 = 0.42;
    pub const DECK: f32 = 1.97;
    pub const WHEEL_R: f32 = 0.60;
    pub const WHEEL_W: f32 = 0.40;
    pub const WHEEL_Z: f32 = 1.25;
    pub const NOSE: f32 = 3.99;
    pub const TAIL: f32 = -3.87;
    pub const RING_X: f32 = 1.55;
    pub const RING_Y: f32 = 1.97;
}

pub fn build_brdm3_body(side: u8, mb: &mut MeshBuilder) {
    let c = team_shades(side);
    let hw = Brdm::HW;
    let hw_roof = Brdm::HW_ROOF;
    let deck = Brdm::DECK;
    let wheel_r = Brdm::WHEEL_R;
    let wheel_w = Brdm::WHEEL_W;
    let wheel_z = Brdm::WHEEL_Z;
    let nose = Brdm::NOSE;
    let tail = Brdm::TAIL;
    let metal = rgb(palette::METAL);
    let metal_light = rgb(palette::METAL_LIGHT);
    let olive_dark = rgb(palette::OLIVE_DARK);

    let sec = |k: f32, y_bot: f32, y_roof: f32| {
        hull_section(
            0.72 * k,
            hw * 1.38 * k,
            hw_roof * k,
            y_bot,
            y_bot + 0.14 * (y_roof - y_bot),
            y_bot + 0.66 * (y_roof - y_bot),
            y_roof,
        )
    };
    let stations: Vec<(f32, Vec<[f32; 2]>)> = [
        (-3.87, 0.84, 0.56, 1.56),
        (-3.28, 0.86, 0.50, 1.74),
        (-2.20, 1.00, 0.42, 1.97),
        (0.73, 1.00, 0.42, 1.97),
        (2.10, 1.00, 0.42, 1.97),
        (3.05, 0.97, 0.42, 1.71),
        (3.99, 0.46, 0.95, 1.25),
    ]
    .iter()
    .map(|(x, k, yb, yr)| (*x, sec(*k, *yb, *yr)))
    .collect();
    profile_hull(mb, &stations, c.main);

    let side_z = 1.34f32;
    let shoulder_tilt = ((1.45f32 - 0.72) / (1.97f32 - 1.45)).atan();

    // 防浪板
    brot(
        mb,
        1.05,
        0.07,
        1.80,
        c.dark,
        3.58,
        1.52,
        0.0,
        Quat::from_rotation_z(0.14),
    );
    for sgn in [1.0f32, -1.0] {
        b(mb, 0.16, 0.14, 0.14, metal, 3.02, 1.58, sgn * 0.72);
        b(mb, 0.34, 0.10, 0.10, metal, 2.78, 1.66, sgn * 0.68);
    }

    // 8×8 行走机构
    for sgn in [1.0f32, -1.0] {
        wheel_set(
            mb,
            4,
            wheel_r,
            wheel_w,
            sgn * wheel_z,
            &[2.20, 0.73, -0.73, -2.20],
            rgb(palette::TIRE),
            metal_light,
        );
    }

    // 车侧舱门、观察窗、器材箱
    for sgn in [1.0f32, -1.0] {
        b(
            mb,
            1.16,
            0.86,
            0.06,
            c.main,
            -0.15,
            0.98,
            sgn * (side_z + 0.02),
        );
        for (dx, dy) in [
            (-0.60f32, 0.43f32),
            (0.50, 0.43),
            (-0.60, -0.43),
            (0.50, -0.43),
        ] {
            b(
                mb,
                0.06,
                0.06,
                0.10,
                metal,
                -0.15 + dx,
                0.98 + dy,
                sgn * (side_z + 0.05),
            );
        }
        b(
            mb,
            0.12,
            0.10,
            0.10,
            metal,
            0.42,
            0.98,
            sgn * (side_z + 0.06),
        );
        for i in 0..3 {
            b(
                mb,
                0.26,
                0.16,
                0.06,
                rgb(palette::GLASS),
                1.85 - i as f32 * 1.30,
                1.02,
                sgn * (side_z + 0.03),
            );
        }
        for (bx, bl) in [(-1.70f32, 1.10f32), (0.55, 0.80)] {
            brot(
                mb,
                bl,
                0.20,
                0.26,
                c.dark,
                bx,
                1.70,
                sgn * 1.08,
                Quat::from_rotation_x(sgn * shoulder_tilt),
            );
        }
    }

    // 驾驶员 / 车长平舱盖
    for sgn in [1.0f32, -1.0] {
        b(mb, 0.70, 0.06, 0.60, c.dark, 2.55, deck + 0.03, sgn * 0.52);
        for i in 0..3 {
            b(
                mb,
                0.09,
                0.08,
                0.10,
                rgb(palette::GLASS),
                2.88 - i as f32 * 0.13,
                deck + 0.08,
                sgn * 0.52,
            );
        }
    }

    // 载员舱顶 + 车尾器材筒
    for sgn in [1.0f32, -1.0] {
        hatch(mb, 0.46, c.dark, c.main, -1.55, deck, sgn * 0.52, 2);
    }
    mb.cylinder_axis(
        Vec3::new(-2.95, deck + 0.20, 0.62),
        0.20,
        0.20,
        1.30,
        10,
        Quat::from_rotation_z(std::f32::consts::FRAC_PI_2),
        olive_dark,
    );

    // 尾部动力舱 + 喷水推进
    for sgn in [1.0f32, -1.0] {
        b(mb, 1.10, 0.10, 0.60, metal, -3.20, deck + 0.05, sgn * 0.50);
        for i in 0..4 {
            b(
                mb,
                0.09,
                0.12,
                0.60,
                metal_light,
                -3.58 + i as f32 * 0.24,
                deck + 0.11,
                sgn * 0.50,
            );
        }
    }
    mb.cylinder(Vec3::new(tail - 0.10, 0.88, 0.0), 0.28, 0.26, 12, metal);
    b(mb, 0.10, 0.62, 0.62, c.dark, tail - 0.04, 0.88, 0.0);

    // 双鞭状天线 + 水线护条
    antenna(mb, metal, -1.05, deck, 0.80, 1.95, 0.22);
    antenna(mb, metal, -1.05, deck, -0.80, 1.95, -0.22);
    for sgn in [1.0f32, -1.0] {
        b(
            mb,
            6.30,
            0.08,
            0.06,
            metal,
            -0.20,
            1.12,
            sgn * (side_z + 0.02),
        );
    }

    // 车头灯 / 拖钩
    for sgn in [1.0f32, -1.0] {
        b(mb, 0.20, 0.18, 0.20, metal_light, 3.62, 1.16, sgn * 0.52);
        b(mb, 0.05, 0.26, 0.26, metal, 3.76, 1.16, sgn * 0.52);
        b(mb, 0.16, 0.12, 0.16, metal, nose - 0.24, 0.86, sgn * 0.40);
    }
}

pub fn build_brdm3_turret(side: u8, mb: &mut MeshBuilder) {
    let c = team_shades(side);
    let metal = rgb(palette::METAL);
    let metal_light = rgb(palette::METAL_LIGHT);
    let glass = rgb(palette::GLASS);
    let h = 0.44f32;
    oval(
        mb,
        0.50,
        0.72,
        h + 0.08,
        14,
        1.0,
        1.0,
        c.main,
        Vec3::new(0.0, (h - 0.08) / 2.0, 0.0),
    );
    mb.ellipsoid(
        Vec3::new(0.0, h, 0.0),
        Vec3::new(0.50, 0.20, 0.50),
        5,
        14,
        true,
        c.main,
    );

    b(mb, 0.42, 0.24, 0.24, c.dark, 0.50, h - 0.06, -0.12);
    mb.cylinder_axis(
        Vec3::new(1.55, h - 0.04, -0.12),
        0.045,
        0.05,
        1.70,
        8,
        Quat::from_rotation_z(std::f32::consts::FRAC_PI_2),
        metal,
    );
    mb.cylinder_axis(
        Vec3::new(2.52, h - 0.04, -0.12),
        0.075,
        0.075,
        0.30,
        8,
        Quat::from_rotation_z(std::f32::consts::FRAC_PI_2),
        metal_light,
    );
    mb.cylinder_axis(
        Vec3::new(1.00, h - 0.02, 0.14),
        0.028,
        0.028,
        0.80,
        6,
        Quat::from_rotation_z(std::f32::consts::FRAC_PI_2),
        metal,
    );

    mb.cylinder_axis(
        Vec3::new(0.58, h + 0.14, -0.44),
        0.13,
        0.13,
        0.24,
        8,
        Quat::from_rotation_z(std::f32::consts::FRAC_PI_2),
        metal,
    );
    mb.cylinder_axis(
        Vec3::new(0.71, h + 0.14, -0.44),
        0.12,
        0.12,
        0.05,
        8,
        Quat::from_rotation_z(std::f32::consts::FRAC_PI_2),
        glass,
    );
    for i in 0..3 {
        b(
            mb,
            0.07,
            0.10,
            0.10,
            glass,
            0.18 - i as f32 * 0.16,
            h + 0.18,
            0.40,
        );
    }
    for sgn in [1.0f32, -1.0] {
        smoke_bank(
            mb,
            metal,
            -0.26,
            h + 0.04,
            sgn * 0.54,
            sgn * 1.35,
            3,
            1,
            0.05,
            0.26,
        );
    }
}
