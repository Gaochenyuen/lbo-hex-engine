//! 步兵战车：M2A3 / M3A3 布莱德利、BMP-2、BMP-3。
//!
//! 逐项移植自 `web3d/js/world/models_ifv.js`：布莱德利前置主动轮、6 个射击孔、
//! 箱式 / 圆筒式双联 TOW；BMP 系列船形首、V 形防浪板、前置动力舱与
//! BMP-3 的 100 mm + 30 mm 同轴武器。

use super::super::mesh_kit::MeshBuilder;
use super::super::model_kit::*;
use bevy::prelude::*;

fn b(mb: &mut MeshBuilder, w: f32, h: f32, d: f32, c: Color, x: f32, y: f32, z: f32) {
    mb.box_(Vec3::new(x, y, z), Vec3::new(w, h, d), c);
}

fn brot(mb: &mut MeshBuilder, w: f32, h: f32, d: f32, c: Color, x: f32, y: f32, z: f32, rot: Quat) {
    mb.box_rot(Vec3::new(x, y, z), Vec3::new(w, h, d), rot, c);
}

fn cylx(
    mb: &mut MeshBuilder,
    rt: f32,
    rb: f32,
    h: f32,
    c: Color,
    x: f32,
    y: f32,
    z: f32,
    seg: usize,
) {
    mb.cylinder_axis(
        Vec3::new(x, y, z),
        rt,
        rb,
        h,
        seg,
        Quat::from_rotation_z(std::f32::consts::FRAC_PI_2),
        c,
    );
}

/// 履带总成：履带环 + 负重轮 + 托带轮 + 主动轮 / 诱导轮。
#[allow(clippy::too_many_arguments)]
fn drive_train(
    mb: &mut MeshBuilder,
    len: f32,
    w: f32,
    z: f32,
    y_bot: f32,
    r: f32,
    wheels: usize,
    rollers: usize,
    front_drive: bool,
    wheel_r: f32,
) {
    let track = rgb(palette::TRACK);
    let metal = rgb(palette::METAL);
    let metal_light = rgb(palette::METAL_LIGHT);
    track_loop(mb, len, w, z, y_bot, r, track);
    let half = len / 2.0 - r;
    for i in 0..wheels {
        let x = -half + 0.55 + (i as f32 * (2.0 * half - 1.1)) / (wheels as f32 - 1.0);
        road_wheel(mb, wheel_r, w * 0.86, metal, metal_light, x, y_bot + r, z);
    }
    let axle = Quat::from_rotation_x(std::f32::consts::FRAC_PI_2);
    for i in 0..rollers {
        let x = -half + 1.0 + (i as f32 * (2.0 * half - 2.0)) / (rollers.max(2) as f32 - 1.0);
        mb.cylinder_axis(
            Vec3::new(x, y_bot + r * 2.0 - 0.06, z),
            0.13,
            0.13,
            w * 0.5,
            8,
            axle,
            metal_light,
        );
    }
    let drive = if front_drive { half } else { -half };
    let idler = -drive;
    sprocket(mb, r, w * 0.8, metal, metal_light, drive, y_bot + r, z, 8);
    road_wheel(
        mb,
        r * 1.05,
        w * 0.82,
        metal,
        metal_light,
        idler,
        y_bot + r,
        z,
    );
}

/// 侧裙板：按分段挂一串薄板。
#[allow(clippy::too_many_arguments)]
fn skirt_run(
    mb: &mut MeshBuilder,
    x0: f32,
    seg: f32,
    n: usize,
    h: f32,
    y: f32,
    z: f32,
    thickness: f32,
    color: Color,
    flare: f32,
) {
    for i in 0..n {
        let rot = Quat::from_rotation_x(z.signum() * flare);
        mb.box_rot(
            Vec3::new(x0 - i as f32 * (seg + 0.05), y, z),
            Vec3::new(seg, h, thickness),
            rot,
            color,
        );
    }
}

/// M2 / M3 布莱德利固定尺寸。
pub struct M2;
impl M2 {
    pub const HW: f32 = 1.55;
    pub const FLOOR: f32 = 0.43;
    pub const DECK: f32 = 1.72;
    pub const TRACK_W: f32 = 0.56;
    pub const TRACK_Z: f32 = 1.26;
    pub const NOSE: f32 = 3.28;
    pub const TAIL: f32 = -3.28;
    pub const RING_X: f32 = 0.15;
    pub const RING_Y: f32 = 1.72;
}

/// 布莱德利车体。`ports` 是否有 6 个射击孔，`rear_antennas` 车尾双天线。
pub fn build_bradley_body(side: u8, mb: &mut MeshBuilder, ports: bool, rear_antennas: bool) {
    let c = team_shades(side);
    let hw = M2::HW;
    let floor = M2::FLOOR;
    let deck = M2::DECK;
    let track_w = M2::TRACK_W;
    let track_z = M2::TRACK_Z;
    let nose = M2::NOSE;
    let tail = M2::TAIL;
    let metal = rgb(palette::METAL);
    let metal_light = rgb(palette::METAL_LIGHT);
    let olive_dark = rgb(palette::OLIVE_DARK);

    // 车体
    b(mb, 5.6, 0.64, 2.20, c.main, -0.40, floor + 0.32, 0.0);
    b(mb, 6.56, 0.62, hw * 2.0, c.main, 0.0, deck - 0.31, 0.0);
    bow(mb, 2.60, nose, hw, 1.30, deck, 1.26, floor, 0.88, c.main);
    bow(
        mb,
        2.66,
        nose - 0.04,
        hw - 0.03,
        1.27,
        deck + 0.02,
        1.28,
        deck - 0.46,
        1.06,
        c.light,
    );
    bow(
        mb,
        2.80,
        nose - 0.12,
        hw - 0.12,
        1.18,
        deck + 0.10,
        1.34,
        deck - 0.30,
        1.14,
        c.dark,
    );

    // 行走机构
    for sgn in [1.0f32, -1.0] {
        drive_train(
            mb,
            6.6,
            track_w,
            sgn * track_z,
            0.40,
            0.30,
            6,
            3,
            true,
            0.30,
        );
    }
    for sgn in [1.0f32, -1.0] {
        skirt_run(
            mb,
            2.30,
            1.02,
            6,
            0.56,
            1.02,
            sgn * 1.68,
            0.12,
            c.dark,
            0.05,
        );
    }

    // 驾驶员舱盖 + 动力舱
    hatch(mb, 0.34, c.dark, c.main, 1.86, deck, -1.02, 3);
    b(mb, 1.70, 0.10, 1.24, c.dark, 1.60, deck + 0.05, 0.72);
    for i in 0..4 {
        b(
            mb,
            1.40,
            0.12,
            0.10,
            metal_light,
            1.60,
            deck + 0.11,
            0.34 + i as f32 * 0.26,
        );
    }
    b(mb, 0.60, 0.16, 0.70, metal, 2.55, deck + 0.08, 0.72);

    // 载员舱、尾门、跳板
    for sgn in [1.0f32, -1.0] {
        hatch(mb, 0.40, c.dark, c.main, -1.95, deck, sgn * 0.62, 2);
    }
    b(mb, 2.20, 0.10, 0.80, c.dark, -1.35, deck + 0.05, 0.0);
    bow(
        mb,
        tail,
        tail - 0.26,
        hw - 0.12,
        hw - 0.24,
        deck - 0.12,
        1.06,
        floor + 0.05,
        0.60,
        c.main,
    );
    b(mb, 0.10, 0.52, 2.40, metal, tail - 0.20, 1.16, 0.0);

    // 射击孔
    if ports {
        for sgn in [1.0f32, -1.0] {
            for x in [-0.60, -1.90] {
                b(mb, 0.30, 0.16, 0.10, metal, x, 1.34, sgn * (hw + 0.06));
            }
        }
        for sgn in [1.0f32, -1.0] {
            b(mb, 0.10, 0.16, 0.30, metal, tail - 0.24, 1.02, sgn * 0.62);
        }
    }

    // 车首拖车钩、大灯、备附件箱
    for sgn in [1.0f32, -1.0] {
        b(mb, 0.24, 0.20, 0.22, metal_light, 2.96, 1.42, sgn * 1.06);
        b(mb, 0.16, 0.12, 0.18, metal, nose - 0.12, 1.00, sgn * 0.58);
        b(
            mb,
            0.60,
            0.22,
            0.40,
            olive_dark,
            0.70,
            deck + 0.12,
            sgn * 1.30,
        );
    }
    star_decal(
        mb,
        0.40,
        rgb(palette::WHITE),
        -2.85,
        deck + 0.07,
        0.95,
        std::f32::consts::FRAC_PI_2,
    );

    if rear_antennas {
        antenna(mb, metal, tail + 0.20, deck, -1.15, 1.25, -0.12);
        antenna(mb, metal, tail + 0.20, deck, 1.15, 1.25, 0.12);
    }
}

/// 布莱德利双人炮塔。`tube_tow` 为 true 时使用 M3 圆筒式 TOW。
pub fn build_bradley_turret(side: u8, mb: &mut MeshBuilder, tube_tow: bool) {
    let c = team_shades(side);
    let metal = rgb(palette::METAL);
    let glass = rgb(palette::GLASS);
    let olive_dark = rgb(palette::OLIVE_DARK);
    let h = 0.74f32;
    let outline = [
        [1.08, 0.00],
        [0.92, 0.62],
        [0.36, 0.90],
        [-0.78, 0.88],
        [-1.00, 0.60],
        [-1.00, -0.60],
        [-0.78, -0.88],
        [0.36, -0.90],
        [0.92, -0.62],
    ];
    taper_prism(mb, &outline, 0.05, h, 0.90, c.main);
    for sgn in [1.0f32, -1.0] {
        b(mb, 1.56, 0.32, 0.10, c.light, -0.12, 0.42, sgn * 0.90);
    }

    // 25 mm M242 + 并列机枪
    b(mb, 0.70, 0.38, 0.38, c.dark, 0.76, h - 0.14, 0.40);
    cylx(mb, 0.055, 0.06, 1.90, metal, 1.78, h - 0.12, 0.40, 8);
    cylx(
        mb,
        0.075,
        0.075,
        0.22,
        rgb(palette::METAL_LIGHT),
        2.80,
        h - 0.12,
        0.40,
        8,
    );
    cylx(mb, 0.032, 0.032, 0.70, metal, 1.34, h - 0.08, 0.10, 6);

    // 双联 TOW
    if tube_tow {
        let elev = 0.10f32;
        mb.cylinder_axis(
            Vec3::new(-0.30, 0.74, -1.10),
            0.30,
            0.30,
            0.52,
            12,
            Quat::from_rotation_z(std::f32::consts::FRAC_PI_2),
            c.light,
        );
        for dz in [-0.15f32, 0.15] {
            let rot = Quat::from_rotation_z(std::f32::consts::FRAC_PI_2 + elev);
            mb.cylinder_axis(
                Vec3::new(0.35, 0.74 + elev.sin() * 0.5, -1.10 + dz),
                0.105,
                0.105,
                1.30,
                8,
                rot,
                olive_dark,
            );
            cylx(mb, 0.11, 0.11, 0.06, metal, 0.98, 0.80, -1.10 + dz, 8);
        }
        b(mb, 0.34, 0.34, 0.42, metal, -0.55, 0.52, -1.10);
    } else {
        b(mb, 1.28, 0.50, 0.46, olive_dark, -0.18, 0.72, -1.06);
        for dz in [-0.11f32, 0.11] {
            cylx(mb, 0.10, 0.10, 0.08, metal, 0.48, 0.72, -1.06 + dz, 8);
        }
        b(mb, 0.32, 0.30, 0.42, metal, -0.74, 0.56, -1.06);
    }

    // 瞄具 / 舱盖 / 烟幕 / 天线
    b(mb, 0.52, 0.34, 0.34, c.dark, 0.42, h + 0.14, 0.60);
    b(mb, 0.05, 0.20, 0.24, glass, 0.69, h + 0.14, 0.60);
    b(mb, 0.40, 0.34, 0.36, c.dark, -0.42, h + 0.16, 0.52);
    b(mb, 0.05, 0.18, 0.20, glass, -0.22, h + 0.16, 0.52);
    hatch(mb, 0.32, c.dark, c.main, -0.44, h, -0.42, 2);
    hatch(mb, 0.30, c.dark, c.main, -0.10, h, 0.36, 1);
    for sgn in [1.0f32, -1.0] {
        smoke_bank(
            mb,
            metal,
            -0.58,
            0.46,
            sgn * 0.84,
            sgn * 0.95,
            4,
            1,
            0.055,
            0.30,
        );
    }
    antenna(mb, metal, -0.80, h, 0.10, 0.95, -0.10);
}

/* ------------------------------------------------------------------ */
/* BMP-2                                                               */
/* ------------------------------------------------------------------ */

pub struct Bmp2;
impl Bmp2 {
    pub const HW: f32 = 1.42;
    pub const FLOOR: f32 = 0.40;
    pub const DECK: f32 = 1.48;
    pub const TRACK_W: f32 = 0.42;
    pub const TRACK_Z: f32 = 1.25;
    pub const NOSE: f32 = 3.16;
    pub const TAIL: f32 = -3.16;
    pub const RING_X: f32 = 0.75;
    pub const RING_Y: f32 = 1.48;
}

pub fn build_bmp2_body(side: u8, mb: &mut MeshBuilder) {
    let c = team_shades(side);
    let hw = Bmp2::HW;
    let floor = Bmp2::FLOOR;
    let deck = Bmp2::DECK;
    let track_w = Bmp2::TRACK_W;
    let track_z = Bmp2::TRACK_Z;
    let nose = Bmp2::NOSE;
    let tail = Bmp2::TAIL;
    let metal = rgb(palette::METAL);
    let metal_light = rgb(palette::METAL_LIGHT);

    b(mb, 5.30, 0.62, 2.24, c.main, -0.30, floor + 0.31, 0.0);
    b(mb, 6.32, 0.52, hw * 2.0, c.main, 0.0, deck - 0.26, 0.0);
    bow(mb, 2.60, nose, hw, 0.74, deck, 1.06, floor, 0.66, c.main);
    bow(
        mb,
        2.64,
        nose - 0.03,
        hw - 0.03,
        0.72,
        deck + 0.01,
        1.07,
        deck - 0.34,
        0.88,
        c.light,
    );
    for sgn in [1.0f32, -1.0] {
        brot(
            mb,
            1.27,
            0.10,
            0.14,
            c.dark,
            2.85,
            deck - 0.22,
            sgn * 0.50,
            Quat::from_rotation_y(sgn * 0.785),
        );
    }

    for sgn in [1.0f32, -1.0] {
        drive_train(
            mb,
            6.30,
            track_w,
            sgn * track_z,
            0.38,
            0.32,
            6,
            3,
            true,
            0.32,
        );
        b(
            mb,
            6.20,
            0.10,
            0.24,
            c.dark,
            0.0,
            deck - 0.34,
            sgn * (hw + 0.05),
        );
    }

    hatch(mb, 0.30, c.dark, c.main, 1.62, deck, -0.80, 3);
    hatch(mb, 0.28, c.dark, c.main, 0.45, deck, -0.86, 2);
    b(mb, 1.60, 0.10, 1.10, metal, 1.50, deck + 0.05, 0.62);
    for i in 0..4 {
        b(
            mb,
            1.30,
            0.12,
            0.09,
            metal_light,
            1.50,
            deck + 0.11,
            0.24 + i as f32 * 0.24,
        );
    }
    b(mb, 0.50, 0.14, 0.60, c.dark, 2.55, deck + 0.07, 0.62);

    for sgn in [1.0f32, -1.0] {
        hatch(mb, 0.42, c.dark, c.main, -1.35, deck, sgn * 0.60, 2);
    }
    b(mb, 0.10, 0.90, 0.72, c.dark, tail - 0.02, 0.96, -0.70);
    b(mb, 0.10, 0.90, 0.72, c.dark, tail - 0.02, 0.96, 0.70);
    b(mb, 0.14, 0.16, 2.40, metal, tail - 0.06, deck - 0.06, 0.0);

    for sgn in [1.0f32, -1.0] {
        b(mb, 0.20, 0.18, 0.20, metal_light, 2.72, 1.24, sgn * 0.92);
        b(mb, 0.16, 0.12, 0.16, metal, nose - 0.22, 0.92, sgn * 0.40);
    }
}

pub fn build_bmp2_turret(side: u8, mb: &mut MeshBuilder) {
    let c = team_shades(side);
    let metal = rgb(palette::METAL);
    let metal_light = rgb(palette::METAL_LIGHT);
    let olive_dark = rgb(palette::OLIVE_DARK);
    let h = 0.50f32;
    oval(
        mb,
        0.70,
        0.86,
        h + 0.10,
        14,
        1.0,
        1.0,
        c.main,
        Vec3::new(0.0, (h - 0.10) / 2.0, 0.0),
    );
    mb.ellipsoid(
        Vec3::new(0.0, h, 0.0),
        Vec3::new(0.70, 0.24, 0.70),
        5,
        14,
        true,
        c.main,
    );

    b(mb, 0.52, 0.30, 0.30, c.dark, 0.62, h - 0.06, 0.16);
    cylx(mb, 0.048, 0.055, 1.70, metal, 1.72, h - 0.04, 0.16, 8);
    cylx(mb, 0.07, 0.07, 0.24, metal_light, 2.66, h - 0.04, 0.16, 8);
    cylx(mb, 0.030, 0.030, 0.60, metal, 1.10, h - 0.02, -0.14, 6);

    b(mb, 0.80, 0.10, 0.16, metal, -0.25, h + 0.30, -0.22);
    cylx(mb, 0.085, 0.085, 1.24, olive_dark, 0.35, h + 0.40, -0.22, 8);
    cylx(mb, 0.095, 0.095, 0.08, metal, 0.98, h + 0.40, -0.22, 8);
    b(mb, 0.18, 0.30, 0.14, metal, -0.55, h + 0.20, -0.22);

    hatch(mb, 0.28, c.dark, c.main, -0.30, h, 0.42, 2);
    hatch(mb, 0.26, c.dark, c.main, -0.34, h, -0.46, 1);
    cylx(mb, 0.14, 0.14, 0.34, metal, 0.30, h + 0.20, 0.62, 8);
    cylx(
        mb,
        0.13,
        0.13,
        0.05,
        rgb(palette::GLASS),
        0.48,
        h + 0.20,
        0.62,
        8,
    );
    for sgn in [1.0f32, -1.0] {
        smoke_bank(
            mb,
            metal,
            -0.40,
            0.26,
            sgn * 0.66,
            sgn * 1.20,
            3,
            1,
            0.055,
            0.28,
        );
    }
    antenna(mb, metal, -0.62, h, 0.16, 0.95, -0.12);
}

/* ------------------------------------------------------------------ */
/* BMP-3                                                               */
/* ------------------------------------------------------------------ */

pub struct Bmp3;
impl Bmp3 {
    pub const HW: f32 = 1.48;
    pub const FLOOR: f32 = 0.40;
    pub const DECK: f32 = 1.44;
    pub const TRACK_W: f32 = 0.44;
    pub const TRACK_Z: f32 = 1.30;
    pub const NOSE: f32 = 3.57;
    pub const TAIL: f32 = -3.57;
    pub const RING_X: f32 = 0.35;
    pub const RING_Y: f32 = 1.44;
}

pub fn build_bmp3_body(side: u8, mb: &mut MeshBuilder) {
    let c = team_shades(side);
    let hw = Bmp3::HW;
    let floor = Bmp3::FLOOR;
    let deck = Bmp3::DECK;
    let track_w = Bmp3::TRACK_W;
    let track_z = Bmp3::TRACK_Z;
    let nose = Bmp3::NOSE;
    let tail = Bmp3::TAIL;
    let metal = rgb(palette::METAL);
    let metal_light = rgb(palette::METAL_LIGHT);

    b(mb, 6.10, 0.62, 2.36, c.main, -0.30, floor + 0.31, 0.0);
    b(mb, 7.14, 0.54, hw * 2.0, c.main, 0.0, deck - 0.27, 0.0);
    bow(mb, 2.90, nose, hw, 0.78, deck, 1.04, floor, 0.64, c.main);
    bow(
        mb,
        2.94,
        nose - 0.03,
        hw - 0.03,
        0.76,
        deck + 0.01,
        1.05,
        deck - 0.36,
        0.86,
        c.light,
    );
    for sgn in [1.0f32, -1.0] {
        brot(
            mb,
            1.36,
            0.10,
            0.14,
            c.dark,
            3.06,
            deck - 0.26,
            sgn * 0.54,
            Quat::from_rotation_y(sgn * 0.785),
        );
    }

    for sgn in [1.0f32, -1.0] {
        drive_train(
            mb,
            7.10,
            track_w,
            sgn * track_z,
            0.38,
            0.34,
            6,
            3,
            true,
            0.34,
        );
        b(
            mb,
            7.00,
            0.10,
            0.24,
            c.dark,
            0.0,
            deck - 0.34,
            sgn * (hw + 0.02),
        );
    }

    // 前部三顶舱盖 + 车首两挺机枪
    hatch(mb, 0.30, c.dark, c.main, 2.05, deck, 0.0, 3);
    for sgn in [1.0f32, -1.0] {
        hatch(mb, 0.28, c.dark, c.main, 2.00, deck, sgn * 0.94, 2);
        cylx(
            mb,
            0.035,
            0.035,
            0.40,
            metal,
            nose - 0.10,
            1.02,
            sgn * 0.62,
            6,
        );
        b(mb, 0.16, 0.14, 0.16, metal, nose - 0.30, 1.02, sgn * 0.62);
        b(mb, 0.20, 0.18, 0.20, metal_light, 3.05, 1.22, sgn * 1.02);
        b(mb, 0.16, 0.12, 0.16, metal, nose - 0.24, 0.90, sgn * 0.42);
    }

    // 载员舱 + 尾置动力舱 + 喷水推进
    for sgn in [1.0f32, -1.0] {
        hatch(mb, 0.44, c.dark, c.main, -1.85, deck, sgn * 0.62, 2);
    }
    b(mb, 1.60, 0.10, 1.00, metal, -2.95, deck + 0.05, 0.62);
    for i in 0..4 {
        b(
            mb,
            1.30,
            0.12,
            0.09,
            metal_light,
            -2.95,
            deck + 0.11,
            0.24 + i as f32 * 0.24,
        );
    }
    b(mb, 0.50, 0.16, 0.50, c.dark, -3.25, deck + 0.07, -0.90);
    b(mb, 0.10, 0.86, 0.70, c.dark, tail - 0.02, 0.94, -0.74);
    b(mb, 0.10, 0.86, 0.70, c.dark, tail - 0.02, 0.94, 0.74);
    for sgn in [1.0f32, -1.0] {
        cylx(
            mb,
            0.16,
            0.16,
            0.22,
            metal,
            tail - 0.08,
            0.62,
            sgn * 1.02,
            8,
        );
    }
    star_decal(
        mb,
        0.36,
        rgb(palette::WHITE),
        -2.70,
        deck + 0.07,
        -0.90,
        std::f32::consts::FRAC_PI_2,
    );
}

pub fn build_bmp3_turret(side: u8, mb: &mut MeshBuilder) {
    let c = team_shades(side);
    let metal = rgb(palette::METAL);
    let metal_light = rgb(palette::METAL_LIGHT);
    let h = 0.64f32;
    let outline = [
        [1.04, 0.00],
        [0.94, 0.58],
        [0.48, 0.94],
        [-0.56, 0.98],
        [-0.94, 0.74],
        [-1.20, 0.46],
        [-1.20, -0.46],
        [-0.94, -0.74],
        [-0.56, -0.98],
        [0.48, -0.94],
        [0.94, -0.58],
    ];
    taper_prism(mb, &outline, 0.05, h, 0.88, c.main);
    for sgn in [1.0f32, -1.0] {
        b(mb, 0.70, 0.30, 0.10, c.light, 0.48, h - 0.16, sgn * 0.70);
    }

    // 2A70 100 mm + 2A72 30 mm + PKT
    b(mb, 0.66, 0.34, 0.36, c.dark, 0.62, h - 0.12, -0.26);
    cylx(mb, 0.105, 0.115, 1.30, metal, 1.62, h - 0.10, -0.26, 10);
    cylx(mb, 0.12, 0.12, 0.18, metal_light, 2.34, h - 0.10, -0.26, 10);
    b(mb, 0.44, 0.26, 0.26, c.dark, 0.60, h + 0.02, 0.30);
    cylx(mb, 0.045, 0.050, 1.95, metal, 1.80, h + 0.04, 0.30, 8);
    cylx(mb, 0.065, 0.065, 0.22, metal_light, 2.86, h + 0.04, 0.30, 8);
    cylx(mb, 0.030, 0.030, 0.55, metal, 1.05, h - 0.02, -0.02, 6);

    // 瞄具 / 探照灯
    b(mb, 0.46, 0.36, 0.34, c.dark, 0.10, h + 0.18, -0.52);
    b(
        mb,
        0.05,
        0.22,
        0.24,
        rgb(palette::GLASS),
        0.33,
        h + 0.18,
        -0.52,
    );
    b(mb, 0.34, 0.30, 0.30, c.dark, -0.42, h + 0.16, 0.44);
    cylx(mb, 0.15, 0.15, 0.36, metal, 0.32, h + 0.22, 0.66, 8);
    cylx(
        mb,
        0.14,
        0.14,
        0.05,
        rgb(palette::GLASS),
        0.51,
        h + 0.22,
        0.66,
        8,
    );

    // 横风传感器 + 尾筐
    mb.cylinder(Vec3::new(-0.72, h + 0.28, 0.0), 0.035, 0.46, 6, metal);
    b(mb, 0.26, 0.05, 0.05, metal_light, -0.72, h + 0.50, 0.0);
    for i in 0..5 {
        b(
            mb,
            0.05,
            0.26,
            0.05,
            metal,
            -1.30,
            0.28,
            -0.60 + i as f32 * 0.30,
        );
    }
    b(mb, 0.05, 0.26, 1.30, metal, -1.52, 0.28, 0.0);
    b(mb, 0.60, 0.05, 1.30, metal, -1.22, 0.14, 0.0);

    // 舱盖 / 烟幕 / 天线
    hatch(mb, 0.30, c.dark, c.main, -0.62, h, -0.40, 2);
    hatch(mb, 0.28, c.dark, c.main, -0.66, h, 0.44, 1);
    for sgn in [1.0f32, -1.0] {
        smoke_bank(
            mb,
            metal,
            -0.30,
            0.24,
            sgn * 0.78,
            sgn * 1.25,
            3,
            1,
            0.055,
            0.28,
        );
    }
    antenna(mb, metal, -1.02, h, 0.52, 0.95, -0.10);
}
