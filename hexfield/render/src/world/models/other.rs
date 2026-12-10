//! 旧程序化模型回退：悍马族、卡车、榴弹炮、迫击炮、防空导弹发射车、
//! 直升机、无人机、指挥部、补给（有 HVM 的兵种优先使用新版 Blender 模型）。
//!
//! 逐项移植自 `web3d/js/world/models.js`。

use super::super::mesh_kit::MeshBuilder;
use super::super::model_kit::*;
use bevy::prelude::*;

fn b(mb: &mut MeshBuilder, w: f32, h: f32, d: f32, c: Color, x: f32, y: f32, z: f32) {
    mb.box_(Vec3::new(x, y, z), Vec3::new(w, h, d), c);
}

fn brot(mb: &mut MeshBuilder, w: f32, h: f32, d: f32, c: Color, x: f32, y: f32, z: f32, rot: Quat) {
    mb.box_rot(Vec3::new(x, y, z), Vec3::new(w, h, d), rot, c);
}

/// 对应 `box(...).rotateZ(a)`：先平移到 (x,y,z)，再绕原点旋转。
fn brot_about_origin(
    mb: &mut MeshBuilder,
    w: f32,
    h: f32,
    d: f32,
    c: Color,
    x: f32,
    y: f32,
    z: f32,
    rot: Quat,
) {
    let center = rot * Vec3::new(x, y, z);
    mb.box_rot(center, Vec3::new(w, h, d), rot, c);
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

/// Web 版 `wheels()`：轮胎 + 亮色轮毂。
fn wheels(mb: &mut MeshBuilder, radius: f32, width: f32, positions: &[(f32, f32)]) {
    let axle = Quat::from_rotation_x(std::f32::consts::FRAC_PI_2);
    for (x, z) in positions {
        mb.cylinder_axis(
            Vec3::new(*x, radius, *z),
            radius,
            radius,
            width,
            10,
            axle,
            rgb(palette::TIRE),
        );
        mb.cylinder_axis(
            Vec3::new(*x, radius, *z),
            radius * 0.45,
            radius * 0.45,
            width * 1.06,
            8,
            axle,
            rgb(palette::METAL_LIGHT),
        );
    }
}

/* ------------------------------------------------------------------ */
/* 悍马族                                                              */
/* ------------------------------------------------------------------ */

pub fn build_humvee_body(side: u8, mb: &mut MeshBuilder) {
    let c = team_shades(side);
    let l = 5.6f32;
    let w = 2.6f32;
    let glass = rgb(palette::GLASS);
    let metal = rgb(palette::METAL);

    b(mb, l, 0.85, w, c.main, 0.0, 0.95, 0.0);
    b(mb, 2.0, 0.95, w * 0.95, c.main, 0.9, 1.55, 0.0);
    b(mb, 1.5, 0.6, w * 0.86, glass, 1.75, 1.62, 0.0);
    b(mb, 1.9, 0.5, w * 0.94, c.dark, -1.3, 1.5, 0.0);
    b(mb, 0.35, 0.35, w * 1.05, metal, l / 2.0 + 0.1, 0.86, 0.0);
    wheels(
        mb,
        0.52,
        0.4,
        &[
            (1.75, w / 2.0 - 0.1),
            (1.75, -(w / 2.0 - 0.1)),
            (-1.7, w / 2.0 - 0.1),
            (-1.7, -(w / 2.0 - 0.1)),
        ],
    );
    star_decal(
        mb,
        0.4,
        rgb(palette::WHITE),
        1.0,
        1.38,
        0.0,
        std::f32::consts::FRAC_PI_2,
    );
}

pub fn build_humvee_turret(side: u8, mb: &mut MeshBuilder, kind: &str) {
    let c = team_shades(side);
    let metal = rgb(palette::METAL);
    let metal_light = rgb(palette::METAL_LIGHT);
    let olive = rgb(palette::OLIVE);
    let olive_dark = rgb(palette::OLIVE_DARK);
    let glass = rgb(palette::GLASS);

    mb.cylinder(Vec3::new(0.0, 0.16, 0.0), 0.5, 0.35, 10, metal);
    match kind {
        "HumveeHmg" => {
            b(mb, 0.82, 0.52, 0.62, metal, 0.05, 0.52, 0.0);
            cylx(mb, 0.075, 0.075, 2.15, metal_light, 1.5, 0.64, 0.0, 8);
            b(mb, 0.3, 0.16, 0.18, metal, 0.9, 0.84, 0.0);
            b(mb, 0.52, 0.42, 0.42, olive_dark, -0.42, 0.52, 0.34);
        }
        "HumveeTow" => {
            b(mb, 1.5, 0.62, 1.0, olive, 0.25, 0.62, 0.0);
            cylx(mb, 0.17, 0.17, 0.3, olive_dark, 1.05, 0.75, 0.25, 8);
            cylx(mb, 0.17, 0.17, 0.3, olive_dark, 1.05, 0.75, -0.25, 8);
            b(mb, 0.5, 0.4, 0.35, metal_light, -0.35, 0.62, 0.0);
        }
        "HumveeJavelin" => {
            b(mb, 1.4, 0.42, 0.42, olive, 0.3, 0.62, 0.0);
            b(mb, 0.55, 0.55, 0.4, metal_light, -0.35, 0.7, 0.0);
            cylx(mb, 0.2, 0.26, 0.35, olive_dark, 1.15, 0.62, 0.0, 8);
        }
        _ => {
            // AaLauncher：四联 Stinger
            b(mb, 1.3, 0.75, 1.15, olive, 0.0, 0.75, 0.0);
            for dz in [-0.28f32, 0.28] {
                for dy in [-0.16f32, 0.16] {
                    cylx(mb, 0.11, 0.11, 0.3, olive_dark, 0.7, 0.75 + dy, dz, 8);
                }
            }
            let _ = (c, glass);
        }
    }
}

/* ------------------------------------------------------------------ */
/* 卡车 / 榴弹炮 / 迫击炮 / 防空导弹发射车                                  */
/* ------------------------------------------------------------------ */

pub fn build_truck_body(side: u8, mb: &mut MeshBuilder) {
    let c = team_shades(side);
    let l = 8.2f32;
    let w = 2.9f32;
    b(mb, l, 0.7, w, c.dark, 0.0, 1.0, 0.0);
    b(mb, 2.3, 1.5, w * 0.98, c.main, 2.5, 1.95, 0.0);
    b(mb, 1.5, 0.66, w * 0.9, rgb(palette::GLASS), 3.4, 2.2, 0.0);
    b(
        mb,
        5.0,
        1.75,
        w * 0.98,
        rgb(palette::CANVAS_TOP),
        -1.2,
        2.2,
        0.0,
    );
    for i in 0..4 {
        mb.cylinder_axis(
            Vec3::new(-3.4 + i as f32 * 1.45, 2.2, 0.0),
            1.46,
            1.46,
            0.12,
            8,
            Quat::from_rotation_x(std::f32::consts::FRAC_PI_2),
            rgb(palette::METAL),
        );
    }
    wheels(
        mb,
        0.62,
        0.42,
        &[
            (2.6, w / 2.0 - 0.05),
            (2.6, -(w / 2.0 - 0.05)),
            (-1.0, w / 2.0 - 0.05),
            (-1.0, -(w / 2.0 - 0.05)),
            (-2.6, w / 2.0 - 0.05),
            (-2.6, -(w / 2.0 - 0.05)),
        ],
    );
}

pub fn build_howitzer_body(side: u8, mb: &mut MeshBuilder, deployed: bool) {
    let c = team_shades(side);
    let spread = if deployed { 1.0 } else { 0.25 };
    let metal = rgb(palette::METAL);
    let metal_light = rgb(palette::METAL_LIGHT);
    for sgn in [1.0f32, -1.0] {
        b(mb, 4.2, 0.22, 0.4, c.dark, -2.0, 0.5, sgn * 0.5);
        b(
            mb,
            0.9,
            0.18,
            0.5,
            c.dark,
            -4.1,
            0.42,
            sgn * (0.5 + spread * 0.7),
        );
    }
    mb.cylinder_axis(
        Vec3::new(0.2, 0.9, 1.35),
        0.9,
        0.9,
        0.4,
        12,
        Quat::from_rotation_x(std::f32::consts::FRAC_PI_2),
        rgb(palette::TIRE),
    );
    mb.cylinder_axis(
        Vec3::new(0.2, 0.9, -1.35),
        0.9,
        0.9,
        0.4,
        12,
        Quat::from_rotation_x(std::f32::consts::FRAC_PI_2),
        rgb(palette::TIRE),
    );
    b(mb, 1.6, 0.5, 2.4, c.main, -0.2, 1.1, 0.0);
    brot_about_origin(
        mb,
        0.24,
        1.7,
        2.6,
        c.dark,
        1.35,
        1.75,
        0.0,
        Quat::from_rotation_z(-0.22),
    );
    mb.cylinder_axis(
        Vec3::new(1.6, 1.95, 0.0),
        0.28,
        0.34,
        2.6,
        10,
        Quat::from_rotation_z(std::f32::consts::FRAC_PI_2),
        metal,
    );
    let drop = if deployed { 0.35 } else { 0.0 };
    cylx(mb, 0.16, 0.16, 4.2, metal_light, 5.0, 1.95 - drop, 0.0, 10);
    cylx(mb, 0.26, 0.26, 0.6, metal, 7.3, 1.95 - drop, 0.0, 10);
    if !deployed {
        b(mb, 2.2, 0.5, 1.2, metal, -3.4, 1.05, 0.0);
    }
}

pub fn build_mortar_body(side: u8, mb: &mut MeshBuilder) {
    let c = team_shades(side);
    let l = 7.6f32;
    let w = 3.1f32;
    b(mb, l, 1.5, w, c.main, 0.0, 1.3, 0.0);
    mb.wedge_x(
        Vec3::new(l / 2.0 + 0.4, 1.3, 0.0),
        1.2,
        w * 0.96,
        1.0,
        1.5,
        c.main,
    );
    b(mb, l * 0.8, 0.24, w * 0.9, c.dark, -0.2, 2.1, 0.0);
    wheels(
        mb,
        0.62,
        0.42,
        &[
            (2.4, w / 2.0 - 0.02),
            (2.4, -(w / 2.0 - 0.02)),
            (0.9, w / 2.0 - 0.02),
            (0.9, -(w / 2.0 - 0.02)),
            (-1.6, w / 2.0 - 0.02),
            (-1.6, -(w / 2.0 - 0.02)),
            (-3.0, w / 2.0 - 0.02),
            (-3.0, -(w / 2.0 - 0.02)),
        ],
    );
}

pub fn build_mortar_turret(_side: u8, mb: &mut MeshBuilder) {
    let metal = rgb(palette::METAL);
    let metal_light = rgb(palette::METAL_LIGHT);
    mb.cylinder(Vec3::new(0.0, 0.1, 0.0), 0.95, 0.2, 14, metal);
    mb.cylinder_axis(
        Vec3::new(0.55, 0.95, 0.0),
        0.24,
        0.26,
        2.6,
        10,
        Quat::from_rotation_z(-1.05),
        metal_light,
    );
    b(mb, 1.1, 0.2, 1.2, metal, -0.4, 0.2, 0.0);
}

pub fn build_aa_mgv_body(side: u8, mb: &mut MeshBuilder) {
    let c = team_shades(side);
    let l = 7.6f32;
    let w = 3.1f32;
    b(mb, l, 1.5, w, c.main, 0.0, 1.3, 0.0);
    mb.wedge_x(
        Vec3::new(l / 2.0 + 0.4, 1.3, 0.0),
        1.2,
        w * 0.96,
        1.0,
        1.5,
        c.main,
    );
    wheels(
        mb,
        0.62,
        0.42,
        &[
            (2.4, w / 2.0 - 0.02),
            (2.4, -(w / 2.0 - 0.02)),
            (0.9, w / 2.0 - 0.02),
            (0.9, -(w / 2.0 - 0.02)),
            (-1.6, w / 2.0 - 0.02),
            (-1.6, -(w / 2.0 - 0.02)),
            (-3.0, w / 2.0 - 0.02),
            (-3.0, -(w / 2.0 - 0.02)),
        ],
    );
}

pub fn build_aa_mgv_turret(side: u8, mb: &mut MeshBuilder) {
    let c = team_shades(side);
    let metal = rgb(palette::METAL);
    let metal_light = rgb(palette::METAL_LIGHT);
    let olive = rgb(palette::OLIVE);
    let olive_dark = rgb(palette::OLIVE_DARK);
    mb.cylinder_phase(
        Vec3::new(0.0, 0.45, 0.0),
        1.0,
        1.05,
        0.8,
        6,
        std::f32::consts::PI / 6.0,
        c.main,
    );
    cylx(mb, 0.11, 0.11, 2.4, metal, 1.9, 0.55, 0.2, 8);
    b(mb, 1.0, 0.9, 1.1, olive, -0.9, 0.7, 0.0);
    for dz in [-0.26f32, 0.26] {
        for dy in [-0.2f32, 0.2] {
            cylx(mb, 0.1, 0.1, 0.3, olive_dark, -0.4, 0.7 + dy, dz, 8);
        }
    }
    b(mb, 0.6, 0.3, 0.4, metal_light, 0.6, 0.95, -0.4);
}

/* ------------------------------------------------------------------ */
/* 空中单位                                                            */
/* ------------------------------------------------------------------ */

pub fn build_attack_heli_body(side: u8, mb: &mut MeshBuilder) {
    let c = team_shades(side);
    let olive = rgb(palette::OLIVE);
    let metal = rgb(palette::METAL);
    b(mb, 4.6, 1.15, 1.5, c.main, 0.4, 0.0, 0.0);
    mb.wedge_x(Vec3::new(3.4, 0.0, 0.0), 1.6, 1.4, 0.7, 1.15, c.main);
    b(mb, 1.5, 0.7, 1.2, rgb(palette::GLASS), 1.9, 0.32, 0.0);
    b(mb, 4.2, 0.45, 0.6, c.dark, -4.5, 0.1, 0.0);
    brot_about_origin(
        mb,
        1.1,
        1.5,
        0.25,
        c.main,
        -6.6,
        0.6,
        0.0,
        Quat::from_rotation_z(0.25),
    );
    for sgn in [1.0f32, -1.0] {
        b(mb, 2.4, 0.22, 1.1, c.main, 0.2, -0.1, sgn * 1.45);
        for i in 0..4 {
            cylx(
                mb,
                0.16,
                0.16,
                1.3,
                olive,
                0.2,
                -0.42,
                sgn * (1.0 + i as f32 * 0.28),
                8,
            );
        }
    }
    mb.cylinder(Vec3::new(3.0, -0.55, 0.0), 0.3, 0.5, 8, metal);
    cylx(mb, 0.09, 0.09, 0.9, metal, 3.5, -0.6, 0.0, 6);
    cylx(mb, 0.36, 0.36, 0.5, c.dark, -6.9, 1.1, 0.0, 8);
    for sgn in [1.0f32, -1.0] {
        b(mb, 1.4, 0.6, 0.35, c.dark, 0.6, 0.5, sgn * 0.8);
    }
}

pub fn build_transport_heli_body(side: u8, mb: &mut MeshBuilder) {
    let c = team_shades(side);
    let metal = rgb(palette::METAL);
    b(mb, 5.2, 1.5, 1.9, c.main, 0.2, 0.0, 0.0);
    mb.wedge_x(Vec3::new(3.5, 0.0, 0.0), 1.8, 1.8, 0.9, 1.5, c.main);
    b(mb, 1.8, 0.8, 1.6, rgb(palette::GLASS), 2.6, 0.4, 0.0);
    b(mb, 4.4, 0.5, 0.7, c.dark, -4.8, 0.15, 0.0);
    brot_about_origin(
        mb,
        1.2,
        1.4,
        0.25,
        c.main,
        -7.0,
        0.55,
        0.0,
        Quat::from_rotation_z(0.2),
    );
    cylx(mb, 0.3, 0.3, 0.45, c.dark, -7.2, 1.0, 0.0, 8);
    wheels(
        mb,
        0.45,
        0.32,
        &[(1.9, 1.0), (1.9, -1.0), (-2.4, 1.0), (-2.4, -1.0)],
    );
    b(mb, 0.9, 0.3, 0.3, metal, 1.6, -0.65, 0.95);
}

pub fn build_heavy_transport_heli_body(side: u8, mb: &mut MeshBuilder) {
    let c = team_shades(side);
    b(mb, 9.5, 1.7, 2.4, c.main, 0.0, 0.0, 0.0);
    mb.wedge_x(Vec3::new(5.4, 0.0, 0.0), 1.6, 2.3, 1.1, 1.7, c.main);
    b(mb, 1.6, 0.9, 2.0, rgb(palette::GLASS), 5.0, 0.5, 0.0);
    b(mb, 1.4, 1.6, 0.3, c.main, -5.4, 0.9, 0.0);
    mb.cylinder(Vec3::new(-5.5, 1.7, 0.0), 0.36, 0.5, 8, c.dark);
    for sgn in [1.0f32, -1.0] {
        b(mb, 1.1, 0.5, 0.5, c.dark, -1.4, 1.1, sgn * 1.3);
    }
    wheels(
        mb,
        0.5,
        0.35,
        &[(2.6, 1.1), (2.6, -1.1), (-2.2, 1.1), (-2.2, -1.1)],
    );
}

pub fn build_drone_body(side: u8, mb: &mut MeshBuilder) {
    let c = team_shades(side);
    let metal = rgb(palette::METAL);
    let glass = rgb(palette::GLASS);
    b(mb, 5.2, 0.42, 0.54, c.main, 0.0, 0.0, 0.0);
    mb.cylinder_axis(
        Vec3::new(3.0, 0.0, 0.0),
        0.07,
        0.34,
        1.35,
        10,
        Quat::from_rotation_z(-std::f32::consts::FRAC_PI_2),
        c.main,
    );
    b(mb, 1.75, 0.58, 0.62, c.dark, -1.55, 0.2, 0.0);
    mb.ellipsoid(
        Vec3::new(-0.65, 0.36, 0.0),
        Vec3::splat(0.36),
        5,
        10,
        false,
        c.dark,
    );
    for sgn in [1.0f32, -1.0] {
        brot(
            mb,
            1.15,
            0.12,
            4.7,
            c.main,
            -0.1,
            0.08,
            sgn * 2.42,
            Quat::from_rotation_x(sgn * 0.045),
        );
        brot(
            mb,
            0.5,
            0.5,
            0.12,
            c.dark,
            -0.28,
            0.2,
            sgn * 4.76,
            Quat::from_rotation_z(sgn * 0.16),
        );
        b(mb, 0.95, 0.2, 0.9, c.main, 0.0, 0.06, sgn * 1.7);
    }
    for sgn in [1.0f32, -1.0] {
        brot(
            mb,
            1.05,
            0.13,
            1.45,
            c.dark,
            -2.5,
            -0.08,
            sgn * 0.66,
            quat_xyz(sgn * 0.5, sgn * 0.18, 0.0),
        );
        brot(
            mb,
            0.5,
            0.75,
            0.12,
            c.dark,
            -2.9,
            -0.32,
            sgn * 0.42,
            Quat::from_rotation_x(sgn * 0.25),
        );
    }
    brot(
        mb,
        0.75,
        0.85,
        0.12,
        c.dark,
        -2.6,
        -0.34,
        0.0,
        Quat::from_rotation_x(0.15),
    );
    for i in 0..3 {
        brot(
            mb,
            0.06,
            1.05,
            0.16,
            c.dark,
            -2.98,
            0.0,
            0.0,
            Quat::from_rotation_x(i as f32 * std::f32::consts::PI / 3.0),
        );
    }
    cylx(mb, 0.13, 0.13, 0.3, metal, -2.98, 0.0, 0.0, 8);
    mb.ellipsoid(
        Vec3::new(1.95, -0.42, 0.0),
        Vec3::splat(0.32),
        5,
        10,
        false,
        glass,
    );
    mb.cylinder(Vec3::new(1.95, -0.72, 0.0), 0.11, 0.28, 8, metal);
    for sgn in [1.0f32, -1.0] {
        mb.cylinder_axis(
            Vec3::new(0.5, -0.62, sgn * 0.58),
            0.05,
            0.05,
            0.75,
            5,
            Quat::from_rotation_x(sgn * 0.28),
            metal,
        );
        mb.cylinder_axis(
            Vec3::new(0.5, -1.0, sgn * 0.62),
            0.2,
            0.2,
            0.14,
            8,
            Quat::from_rotation_x(std::f32::consts::FRAC_PI_2),
            rgb(palette::TIRE),
        );
    }
}

/* ------------------------------------------------------------------ */
/* 指挥部 / 补给                                                       */
/* ------------------------------------------------------------------ */

pub fn build_headquarters_body(side: u8, mb: &mut MeshBuilder) {
    let c = team_shades(side);
    let metal = rgb(palette::METAL);
    b(mb, 6.0, 2.2, 5.0, c.main, 0.0, 1.1, 0.0);
    // 三角截面屋顶：对应 three.js 的 3 面圆柱旋转 / 缩放
    let tri = [
        Vec3::new(3.4, 0.0, 0.0),
        Vec3::new(-1.7, 2.944, 0.0),
        Vec3::new(-1.7, -2.944, 0.0),
    ];
    let z0 = -1.705f32;
    let z1 = 1.705f32;
    let center = Vec3::new(0.0, 2.9, 0.0);
    for z in [z0, z1] {
        let a = Vec3::new(tri[0].x, tri[0].y + 2.9, z);
        let b = Vec3::new(tri[1].x, tri[1].y + 2.9, z);
        let c2 = Vec3::new(tri[2].x, tri[2].y + 2.9, z);
        mb.tri_auto([a, b, c2], center, c.dark);
    }
    for i in 0..3 {
        let j = (i + 1) % 3;
        let a0 = Vec3::new(tri[i].x, tri[i].y + 2.9, z0);
        let b0 = Vec3::new(tri[j].x, tri[j].y + 2.9, z0);
        let a1 = Vec3::new(tri[i].x, tri[i].y + 2.9, z1);
        let b1 = Vec3::new(tri[j].x, tri[j].y + 2.9, z1);
        mb.tri_auto([a0, b0, b1], center, c.dark);
        mb.tri_auto([a0, b1, a1], center, c.dark);
    }
    b(mb, 1.2, 1.8, 0.2, metal, 0.0, 0.9, 2.55);
    star_decal(
        mb,
        0.9,
        rgb(palette::WHITE),
        -1.2,
        2.24,
        0.0,
        std::f32::consts::FRAC_PI_2,
    );
    mb.cylinder(Vec3::new(-2.0, 4.4, -1.8), 0.06, 5.0, 5, metal);
}

pub fn build_supply_body(side: u8, mb: &mut MeshBuilder) {
    let c = team_shades(side);
    let wood = rgb(palette::WOOD);
    let wood_top = rgb(palette::WOOD_TOP);
    b(mb, 2.6, 1.0, 1.8, wood, 0.0, 0.5, 0.0);
    b(mb, 2.62, 0.12, 1.82, wood_top, 0.0, 1.0, 0.0);
    b(mb, 2.2, 0.9, 1.6, wood, -0.1, 1.5, 0.1);
    b(mb, 2.22, 0.12, 1.62, wood_top, -0.1, 1.95, 0.1);
    b(mb, 1.2, 0.8, 1.2, wood, 0.9, 0.4, -1.0);
    b(mb, 2.7, 0.16, 1.9, c.main, 0.0, 0.06, 0.0);
}
