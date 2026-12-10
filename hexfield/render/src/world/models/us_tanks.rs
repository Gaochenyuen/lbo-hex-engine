//! 美军坦克：M60A3 巴顿、M1A2 SEP 艾布拉姆斯。
//!
//! 逐项移植自 `web3d/js/world/models_us.js`：车体采用多折面船形首 /
//! 剖面放样，炮塔分别用椭圆筒身 + 扁球顶盖（M60）与棱角焊接轮廓（M1）。

use super::super::mesh_kit::MeshBuilder;
use super::super::model_kit::*;
use bevy::prelude::*;

/// M60A3 固定尺寸（米，与 Web 版 `M60` 相同）。
pub struct M60;
impl M60 {
    pub const L: f32 = 7.0;
    pub const HW: f32 = 1.80;
    pub const FLOOR: f32 = 0.44;
    pub const DECK: f32 = 1.72;
    pub const TRACK_W: f32 = 0.72;
    pub const TRACK_Z: f32 = 1.42;
    pub const NOSE: f32 = 3.55;
    pub const RING_X: f32 = 0.15;
    pub const RING_Y: f32 = 1.72;
}

/// M1A2 SEP 固定尺寸（米，与 Web 版 `M1` 相同）。
pub struct M1;
impl M1 {
    pub const L: f32 = 7.92;
    pub const HW: f32 = 1.83;
    pub const FLOOR: f32 = 0.44;
    pub const DECK: f32 = 1.62;
    pub const TRACK_W: f32 = 0.65;
    pub const TRACK_Z: f32 = 1.40;
    pub const NOSE: f32 = 3.98;
    pub const RING_X: f32 = 0.10;
    pub const RING_Y: f32 = 1.62;
}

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

/// M60A3 车体。
pub fn build_m60a3_body(side: u8, mb: &mut MeshBuilder) {
    let c = team_shades(side);
    let (l, hw, floor, deck, track_w, track_z, nose) = (
        M60::L,
        M60::HW,
        M60::FLOOR,
        M60::DECK,
        M60::TRACK_W,
        M60::TRACK_Z,
        M60::NOSE,
    );
    let _ = l;

    // 车体：下箱体 + 全宽甲板 + 船形首
    b(mb, 6.0, 0.86, 2.16, c.main, -0.5, floor + 0.43, 0.0);
    b(mb, 6.1, 0.50, hw * 2.0, c.main, -0.45, deck - 0.25, 0.0);
    bow(
        mb,
        2.60,
        nose,
        hw,
        1.06,
        deck,
        1.24,
        floor + 0.86,
        0.80,
        c.main,
    );
    bow(
        mb,
        2.62,
        nose - 0.02,
        hw - 0.02,
        1.03,
        deck + 0.005,
        1.245,
        deck - 0.30,
        1.10,
        c.light,
    );

    // 行走机构：6 对负重轮 + 3 对托带轮 + 前诱导轮 / 后主动轮
    let metal = rgb(palette::METAL);
    let metal_light = rgb(palette::METAL_LIGHT);
    let track = rgb(palette::TRACK);
    let axle = Quat::from_rotation_x(std::f32::consts::FRAC_PI_2);
    for sgn in [1.0f32, -1.0] {
        let z = sgn * track_z;
        track_loop(mb, 7.05, track_w, z, 0.40, 0.36, track);
        for i in 0..6 {
            let x = -2.72 + i as f32 * 1.06;
            road_wheel(mb, 0.335, 0.60, metal, metal_light, x, 0.76, z);
        }
        for x in [-1.95, 0.20, 2.30] {
            mb.cylinder_axis(
                Vec3::new(x, 1.34, z),
                0.15,
                0.15,
                0.36,
                8,
                axle,
                metal_light,
            );
        }
        sprocket(
            mb,
            0.40,
            track_w * 0.8,
            metal,
            metal_light,
            -3.18,
            0.76,
            z,
            9,
        );
        road_wheel(mb, 0.34, track_w * 0.86, metal, metal_light, 3.20, 0.76, z);
    }

    // 翼子板储物箱 + 尾灯
    for sgn in [1.0f32, -1.0] {
        b(mb, 1.95, 0.26, 0.44, c.dark, 1.75, deck + 0.13, sgn * 1.55);
        b(mb, 2.30, 0.26, 0.44, c.dark, -2.20, deck + 0.13, sgn * 1.55);
        b(
            mb,
            0.12,
            0.14,
            0.16,
            rgb(palette::GLASS),
            -3.42,
            deck + 0.02,
            sgn * 1.52,
        );
    }

    // 驾驶员舱盖 + 潜望镜 + 车首大灯/拖钩
    hatch(mb, 0.36, c.dark, c.main, 1.60, deck, -0.26, 3);
    b(
        mb,
        0.22,
        0.16,
        0.30,
        rgb(palette::OLIVE_DARK),
        1.05,
        deck + 0.08,
        -0.62,
    );
    for sgn in [1.0f32, -1.0] {
        b(mb, 0.24, 0.22, 0.26, metal_light, 3.02, 1.50, sgn * 1.22);
        b(mb, 0.05, 0.30, 0.34, metal, 3.16, 1.50, sgn * 1.22);
        b(mb, 0.20, 0.12, 0.20, metal, nose - 0.18, 1.02, sgn * 0.62);
    }

    // 动力舱：散热百叶 + 中央盖板 + 左后排气口
    for sgn in [1.0f32, -1.0] {
        b(mb, 1.70, 0.10, 0.92, metal, -2.55, deck + 0.05, sgn * 0.72);
        for i in 0..4 {
            b(
                mb,
                0.10,
                0.12,
                0.92,
                metal_light,
                -3.15 + i as f32 * 0.42,
                deck + 0.10,
                sgn * 0.72,
            );
        }
    }
    b(mb, 1.30, 0.14, 0.50, c.dark, -1.05, deck + 0.07, 0.0);
    bow(
        mb,
        -3.50,
        -3.72,
        0.62,
        0.44,
        deck - 0.10,
        deck - 0.22,
        0.90,
        1.05,
        metal,
    );
}

/// M60A3 炮塔（局部原点 = 座圈中心，y = 0 在座圈平面）。
pub fn build_m60a3_turret(side: u8, mb: &mut MeshBuilder) {
    let c = team_shades(side);
    let wall = 0.60f32;
    let rx = 1.42f32;
    let rz = 1.28f32;
    let dome = 0.34f32;
    let roof_at = |x: f32, z: f32| -> f32 {
        let k = 1.0 - (x / rx).powi(2) - (z / rz).powi(2);
        wall + if k > 0.0 { dome * k.sqrt() } else { 0.0 }
    };

    // 铸造蛋形炮塔
    oval(
        mb,
        1.00,
        1.16,
        wall + 0.24,
        18,
        rx / 1.16,
        rz / 1.16,
        c.main,
        Vec3::new(0.02, (wall - 0.24) / 2.0, 0.0),
    );
    mb.ellipsoid(
        Vec3::new(0.02, wall, 0.0),
        Vec3::new(rx, dome, rz),
        6,
        18,
        true,
        c.main,
    );
    bow(
        mb,
        -1.10,
        -2.32,
        1.12,
        0.82,
        wall + 0.26,
        wall + 0.14,
        0.10,
        0.26,
        c.main,
    );
    b(mb, 1.00, 0.24, 1.44, c.dark, -1.76, wall + 0.30, 0.0);

    // 车长指挥塔 + M85 高射机枪
    let cy = roof_at(-0.60, 0.62);
    let metal = rgb(palette::METAL);
    let metal_light = rgb(palette::METAL_LIGHT);
    let olive_dark = rgb(palette::OLIVE_DARK);
    mb.cylinder(Vec3::new(-0.60, cy + 0.16, 0.62), 0.44, 0.32, 14, c.dark);
    mb.cylinder(Vec3::new(-0.60, cy + 0.34, 0.62), 0.30, 0.08, 12, metal);
    b(mb, 0.52, 0.16, 0.18, metal, -0.30, cy + 0.46, 0.62);
    cylx(mb, 0.05, 0.05, 0.70, metal, 0.28, cy + 0.46, 0.62, 6);
    b(mb, 0.26, 0.22, 0.22, olive_dark, -0.74, cy + 0.42, 0.78);

    // 装填手 / 炮长舱盖
    hatch(
        mb,
        0.30,
        c.dark,
        c.main,
        -0.18,
        roof_at(-0.18, -0.70),
        -0.70,
        2,
    );
    hatch(mb, 0.28, c.dark, c.main, 0.52, roof_at(0.52, 0.62), 0.62, 1);

    // 炮长主瞄具 + 激光测距仪鼓包
    let ry = roof_at(0.95, 0.30);
    bow(
        mb,
        0.72,
        1.24,
        0.34,
        0.28,
        ry + 0.26,
        ry + 0.18,
        ry - 0.02,
        ry - 0.02,
        c.dark,
    );
    b(
        mb,
        0.06,
        0.18,
        0.30,
        rgb(palette::GLASS),
        1.26,
        ry + 0.12,
        0.30,
    );

    // 烟幕弹发射器 + 天线
    for sgn in [1.0f32, -1.0] {
        smoke_bank(
            mb,
            metal,
            -0.30,
            0.52,
            sgn * 1.22,
            sgn * 0.62,
            3,
            2,
            0.065,
            0.36,
        );
    }
    antenna(mb, metal, -0.95, roof_at(-0.95, -0.95), -0.95, 1.05, -0.12);
    antenna(mb, metal, -1.35, roof_at(-1.35, 0.55), 0.55, 0.85, 0.10);

    // 炮塔正面军徽
    star_decal(
        mb,
        0.34,
        rgb(palette::WHITE),
        -0.30,
        roof_at(-0.30, 0.0) + 0.02,
        0.0,
        std::f32::consts::FRAC_PI_2,
    );

    // 炮盾 + 探照灯 + M68 105 mm 炮
    bow(
        mb,
        0.92,
        1.62,
        0.62,
        0.54,
        wall + 0.32,
        wall + 0.22,
        0.24,
        0.30,
        c.main,
    );
    cylx(mb, 0.26, 0.26, 0.72, metal, 1.36, 0.94, -0.60, 10);
    cylx(
        mb,
        0.24,
        0.24,
        0.05,
        rgb(palette::GLASS),
        1.74,
        0.94,
        -0.60,
        10,
    );
    cylx(mb, 0.140, 0.145, 0.60, metal, 1.80, 0.62, 0.0, 10);
    cylx(mb, 0.145, 0.145, 1.80, metal, 3.00, 0.62, 0.0, 10);
    cylx(mb, 0.20, 0.20, 0.46, metal, 4.12, 0.62, 0.0, 10);
    cylx(mb, 0.115, 0.115, 0.95, metal_light, 4.82, 0.62, 0.0, 10);
    cylx(mb, 0.13, 0.13, 0.14, metal, 5.37, 0.62, 0.0, 10);
}

/// M1A2 SEP 车体。
pub fn build_m1a2_body(side: u8, mb: &mut MeshBuilder) {
    let c = team_shades(side);
    let (hw, floor, deck, track_w, track_z, nose) = (
        M1::HW,
        M1::FLOOR,
        M1::DECK,
        M1::TRACK_W,
        M1::TRACK_Z,
        M1::NOSE,
    );
    let metal = rgb(palette::METAL);
    let metal_light = rgb(palette::METAL_LIGHT);
    let track = rgb(palette::TRACK);
    let olive_dark = rgb(palette::OLIVE_DARK);

    b(mb, 6.30, 0.68, 2.46, c.main, -0.75, floor + 0.34, 0.0);
    b(mb, 6.95, 0.54, hw * 2.0, c.main, -0.50, deck - 0.27, 0.0);
    bow(mb, 2.95, nose, hw, 1.74, deck, 1.32, floor, 0.82, c.main);
    bow(
        mb,
        2.97,
        nose - 0.02,
        hw - 0.02,
        1.71,
        deck + 0.005,
        1.325,
        deck - 0.34,
        1.10,
        c.light,
    );

    // 行走机构：7 对负重轮 + 前诱导轮 / 后主动轮
    for sgn in [1.0f32, -1.0] {
        let z = sgn * track_z;
        track_loop(mb, 7.60, track_w, z, 0.40, 0.33, track);
        for i in 0..7 {
            let x = -2.86 + i as f32 * 0.90;
            road_wheel(mb, 0.30, 0.56, metal, metal_light, x, 0.73, z);
        }
        sprocket(
            mb,
            0.38,
            track_w * 0.8,
            metal,
            metal_light,
            -3.42,
            0.73,
            z,
            9,
        );
        road_wheel(mb, 0.34, track_w * 0.86, metal, metal_light, 3.42, 0.73, z);
    }

    // 侧裙板：7 块（前两块更厚、下缘外张）
    for sgn in [1.0f32, -1.0] {
        for i in 0..7 {
            let x = 2.42 - i as f32 * 0.90;
            let front = i < 2;
            let rot = Quat::from_rotation_x(sgn * if front { -0.10 } else { -0.03 });
            brot(
                mb,
                if front { 0.80 } else { 0.86 },
                if front { 0.82 } else { 0.76 },
                if front { 0.14 } else { 0.10 },
                c.dark,
                x,
                if front { 1.02 } else { 1.06 },
                sgn * if front { 1.72 } else { 1.70 },
                rot,
            );
        }
        b(mb, 6.9, 0.14, 0.30, c.main, -0.55, deck - 0.42, sgn * 1.68);
        b(mb, 0.5, 0.55, 0.10, c.dark, -3.72, 1.00, sgn * 1.68);
    }

    // 驾驶员舱盖
    hatch(mb, 0.36, c.dark, c.main, 1.95, deck, 0.0, 3);

    // 车首拖车钩、大灯、备附件
    for sgn in [1.0f32, -1.0] {
        b(mb, 0.26, 0.20, 0.24, metal_light, 3.28, 1.42, sgn * 1.28);
        b(mb, 0.18, 0.14, 0.20, metal, nose - 0.16, 1.08, sgn * 0.78);
        b(
            mb,
            0.60,
            0.20,
            0.44,
            olive_dark,
            1.55,
            deck + 0.11,
            sgn * 1.20,
        );
    }
    b(mb, 0.9, 0.22, 0.52, olive_dark, 0.45, deck + 0.12, 0.0);

    // 动力舱与尾部
    for sgn in [1.0f32, -1.0] {
        b(mb, 1.90, 0.12, 1.00, metal, -2.85, deck + 0.06, sgn * 0.78);
        for i in 0..5 {
            b(
                mb,
                0.10,
                0.14,
                1.00,
                metal_light,
                -3.60 + i as f32 * 0.40,
                deck + 0.11,
                sgn * 0.78,
            );
        }
        b(
            mb,
            0.14,
            0.16,
            0.18,
            rgb(palette::GLASS),
            -3.86,
            deck + 0.04,
            sgn * 1.55,
        );
    }
    b(mb, 1.10, 0.16, 0.60, c.dark, -1.55, deck + 0.08, 0.0);
    bow(
        mb,
        -3.95,
        -4.05,
        0.60,
        0.42,
        deck - 0.16,
        deck - 0.30,
        0.92,
        1.02,
        metal,
    );
    star_decal(
        mb,
        0.44,
        rgb(palette::WHITE),
        -3.30,
        deck + 0.07,
        -1.05,
        std::f32::consts::FRAC_PI_2,
    );
}

/// M1A2 SEP 炮塔（局部原点 = 座圈中心）。
pub fn build_m1a2_turret(side: u8, mb: &mut MeshBuilder) {
    let c = team_shades(side);
    let h = 0.82f32;
    let metal = rgb(palette::METAL);
    let metal_light = rgb(palette::METAL_LIGHT);
    let olive_dark = rgb(palette::OLIVE_DARK);
    let outline = [
        [1.90, 0.00],
        [1.62, 0.80],
        [1.16, 1.42],
        [0.10, 1.66],
        [-1.02, 1.58],
        [-1.16, 1.34],
        [-2.66, 1.32],
        [-2.86, 0.68],
        [-2.86, -0.68],
        [-2.66, -1.32],
        [-1.16, -1.34],
        [-1.02, -1.58],
        [0.10, -1.66],
        [1.16, -1.42],
        [1.62, -0.80],
    ];
    taper_prism(mb, &outline, 0.06, h, 0.87, c.main);
    bow(
        mb,
        1.55,
        2.18,
        0.72,
        0.56,
        h - 0.04,
        h - 0.20,
        0.30,
        0.42,
        c.main,
    );
    for sgn in [1.0f32, -1.0] {
        b(mb, 1.90, 0.32, 0.10, c.light, -0.12, 0.50, sgn * 1.47);
    }

    // 尾舱泄压板 + 器材筐
    b(mb, 1.30, 0.06, 1.10, c.light, -1.90, h + 0.03, 0.0);
    for sgn in [1.0f32, -1.0] {
        b(mb, 1.24, 0.06, 0.47, c.dark, -1.90, h + 0.11, sgn * 0.30);
    }
    for i in 0..7 {
        b(
            mb,
            0.05,
            0.30,
            0.05,
            metal,
            -2.60,
            0.42,
            -1.02 + i as f32 * 0.34,
        );
    }
    b(mb, 0.06, 0.30, 2.10, metal, -2.86, 0.42, 0.0);
    for sgn in [1.0f32, -1.0] {
        b(mb, 0.60, 0.06, 0.06, metal, -2.58, 0.28, sgn * 1.06);
        b(mb, 0.06, 0.06, 2.10, metal, -2.60, 0.58, 0.0);
    }

    // GPS / CITV / CROWS
    bow(
        mb,
        0.42,
        1.22,
        0.40,
        0.34,
        h + 0.42,
        h + 0.36,
        h + 0.02,
        h + 0.02,
        c.dark,
    );
    b(
        mb,
        0.05,
        0.26,
        0.52,
        rgb(palette::GLASS),
        1.24,
        h + 0.22,
        0.66,
    );
    b(mb, 0.46, 0.40, 0.46, c.dark, -0.34, h + 0.20, 1.06);
    b(
        mb,
        0.05,
        0.20,
        0.26,
        rgb(palette::GLASS),
        -0.11,
        h + 0.22,
        1.06,
    );
    mb.cylinder(Vec3::new(0.16, h + 0.17, 1.28), 0.13, 0.34, 8, metal);
    b(mb, 0.52, 0.22, 0.26, metal, 0.34, h + 0.40, 1.28);
    cylx(mb, 0.05, 0.05, 0.86, metal, 1.00, h + 0.40, 1.28, 6);
    b(mb, 0.26, 0.20, 0.22, olive_dark, -0.02, h + 0.38, 1.46);

    // 舱盖 / 装填手机枪
    hatch(mb, 0.36, c.dark, c.main, -0.80, h, 0.70, 4);
    hatch(mb, 0.34, c.dark, c.main, -0.78, h, -0.70, 2);
    b(mb, 0.40, 0.16, 0.14, metal, -0.55, h + 0.10, -1.02);
    cylx(mb, 0.035, 0.035, 0.60, metal, -0.22, h + 0.10, -1.02, 6);

    // 烟幕弹 / 风向传感器 / 天线
    for sgn in [1.0f32, -1.0] {
        smoke_bank(
            mb,
            metal,
            0.10,
            0.50,
            sgn * 1.42,
            sgn * 0.78,
            3,
            2,
            0.065,
            0.36,
        );
    }
    mb.cylinder(Vec3::new(-2.45, h + 0.25, 0.0), 0.04, 0.46, 6, metal);
    b(mb, 0.30, 0.05, 0.05, metal_light, -2.45, h + 0.48, 0.0);
    antenna(mb, metal, -1.05, h, 1.30, 1.15, -0.14);
    antenna(mb, metal, -1.05, h, -1.30, 1.15, 0.14);

    // 炮盾 + M256 120 mm
    b(mb, 0.72, 0.62, 1.10, c.main, 1.95, h - 0.18, 0.0);
    cylx(mb, 0.19, 0.20, 0.80, metal, 2.50, 0.62, 0.0, 10);
    cylx(mb, 0.185, 0.185, 1.10, metal, 3.45, 0.62, 0.0, 10);
    cylx(mb, 0.25, 0.25, 0.58, metal, 4.28, 0.62, 0.0, 10);
    cylx(mb, 0.175, 0.175, 0.95, metal, 5.04, 0.62, 0.0, 10);
    cylx(mb, 0.20, 0.20, 0.16, metal_light, 5.70, 0.62, 0.0, 10);
}
