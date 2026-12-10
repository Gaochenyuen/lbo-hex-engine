//! 苏/俄系坦克：T-72B obr.1985（Kontakt-1）与 T-90M「突破」（Relikt）。
//!
//! 逐项移植自 `web3d/js/world/models.js`：T-72 系列共用铸造 / 焊接炮塔、
//! 车尾 200 L 纵向油箱、902A 烟幕发射器与炮塔顶部红星等识别特征。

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

/// Web 版 `track()`：矩形履带盒 + 负重轮。
fn legacy_track(
    mb: &mut MeshBuilder,
    len: f32,
    width: f32,
    height: f32,
    x: f32,
    z: f32,
    metal_light: Color,
) {
    let track = rgb(palette::TRACK);
    b(mb, len, height, width, track, x, height / 2.0, z);
    let wheels = ((len / 1.15).round() as usize).max(3);
    let axle = Quat::from_rotation_x(std::f32::consts::FRAC_PI_2);
    for i in 0..wheels {
        let wx = x - len / 2.0 + (i as f32 + 0.5) * (len / wheels as f32);
        mb.cylinder_axis(
            Vec3::new(wx, height * 0.52, z),
            height * 0.36,
            height * 0.36,
            width * 0.72,
            8,
            axle,
            metal_light,
        );
    }
}

/// 902A 烟幕发射器组。
#[allow(clippy::too_many_arguments)]
fn smoke_rack(
    mb: &mut MeshBuilder,
    n: usize,
    color: Color,
    x: f32,
    y: f32,
    z: f32,
    yaw: f32,
    spread: f32,
    curve: f32,
) {
    let dx = yaw.cos();
    let dz = -yaw.sin();
    let px = yaw.sin();
    let pz = yaw.cos();
    let rot =
        Quat::from_rotation_y(yaw) * Quat::from_rotation_z(std::f32::consts::FRAC_PI_2 + 0.24);
    for i in 0..n {
        let t = (i as f32 - (n as f32 - 1.0) / 2.0) * spread;
        let pull = curve * t.abs();
        let center = Vec3::new(
            x + px * t - dx * pull,
            y + t.abs() * 0.06,
            z + pz * t - dz * pull,
        );
        mb.cylinder_axis(center, 0.075, 0.075, 0.36, 6, rot, color);
    }
}

/// T-72 家族底盘。
fn build_t72_hull(
    side: u8,
    mb: &mut MeshBuilder,
    skirt_w: f32,
    segmented: bool,
    relikt: bool,
    kontakt1: bool,
) {
    let c = team_shades(side);
    let l = 6.95f32;
    let hull_front = 3.52f32;
    let roof = 2.02f32;
    let floor = 0.75f32;
    let panel_t = if segmented { 0.14 } else { 0.12 };
    let era_t = if segmented { 0.16 } else { 0.0 };
    let skirt_z = skirt_w / 2.0 - panel_t / 2.0 - era_t;
    let track_z = 1.44f32;
    let track_w = 0.58f32;
    let track_h = 1.18f32;
    let metal = rgb(palette::METAL);
    let metal_light = rgb(palette::METAL_LIGHT);
    let olive_dark = rgb(palette::OLIVE_DARK);

    // 行走机构
    for sgn in [1.0f32, -1.0] {
        legacy_track(
            mb,
            l + 0.15,
            track_w,
            track_h,
            0.0,
            sgn * track_z,
            metal_light,
        );
        cylx(
            mb,
            0.36,
            0.36,
            track_w * 0.92,
            metal_light,
            -l / 2.0 + 0.2,
            0.52,
            sgn * track_z,
            8,
        );
        cylx(
            mb,
            0.33,
            0.33,
            track_w * 0.88,
            metal_light,
            l / 2.0 - 0.2,
            0.55,
            sgn * track_z,
            8,
        );
    }

    // 车体 + 翼板
    let tub_front = 2.02f32;
    b(
        mb,
        tub_front + l / 2.0 - 0.05,
        roof - floor,
        2.5,
        c.main,
        (tub_front - l / 2.0 + 0.05) / 2.0,
        (floor + roof) / 2.0,
        0.0,
    );
    let sponson_w = skirt_w / 2.0 - 1.22;
    for sgn in [1.0f32, -1.0] {
        b(
            mb,
            tub_front + 3.2,
            0.6,
            sponson_w,
            c.main,
            (tub_front - 3.2) / 2.0,
            roof - 0.28,
            sgn * (1.22 + sponson_w / 2.0),
        );
    }

    // 车首楔形块与首上装甲坐标系
    let nose_len = hull_front - tub_front;
    let nose_drop = 0.6f32;
    let ga = (-nose_drop).atan2(nose_len);
    let glen = (nose_len * nose_len + nose_drop * nose_drop).sqrt();
    let gcx = (tub_front + hull_front) / 2.0;
    let gcy = roof - nose_drop / 2.0;
    let gn = Vec2::new(-ga.sin(), ga.cos());
    let gpt = |u: f32, off: f32| -> (f32, f32) {
        (
            gcx + u * ga.cos() + gn.x * off,
            gcy + u * ga.sin() + gn.y * off,
        )
    };
    mb.wedge_x(
        Vec3::new(gcx, (floor + roof) / 2.0, 0.0),
        nose_len,
        2.46,
        roof - floor - 2.0 * nose_drop,
        roof - floor,
        c.main,
    );

    // 挡泥板 + 侧裙板 + 首部翼板斜面
    let fender_w = skirt_w / 2.0 - 1.1;
    let fender_c = 1.1 + fender_w / 2.0;
    for sgn in [1.0f32, -1.0] {
        b(mb, 5.9, 0.16, fender_w, c.dark, 0.1, 1.52, sgn * fender_c);
        if segmented {
            for i in 0..5 {
                b(
                    mb,
                    0.96,
                    0.66,
                    panel_t,
                    c.dark,
                    2.2 - i as f32 * 1.1,
                    1.16,
                    sgn * skirt_z,
                );
            }
        } else {
            b(mb, 5.6, 0.66, panel_t, c.dark, 0.1, 1.16, sgn * skirt_z);
        }
        let fn_w = skirt_w / 2.0 - 1.23;
        let fn_c = 1.23 + fn_w / 2.0;
        brot(
            mb,
            glen + 0.06,
            0.36,
            fn_w,
            c.main,
            gcx,
            gcy,
            sgn * fn_c,
            Quat::from_rotation_z(ga),
        );
        b(
            mb,
            0.9,
            0.44,
            fn_w,
            c.main,
            tub_front + 0.45,
            1.38,
            sgn * fn_c,
        );
    }

    // 座圈防危板 + 随车器材箱
    mb.cylinder(Vec3::new(0.0, roof + 0.03, 0.0), 1.56, 0.1, 14, c.dark);
    b(mb, 1.2, 0.26, 0.5, c.dark, 0.5, roof + 0.15, -1.5);
    b(mb, 0.85, 0.22, 0.5, c.dark, -0.5, roof + 0.13, 1.5);

    // 发动机甲板
    for sgn in [1.0f32, -1.0] {
        brot(
            mb,
            1.9,
            0.14,
            0.86,
            metal,
            -2.42,
            roof + 0.06,
            sgn * 0.62,
            Quat::from_rotation_z(0.13),
        );
    }
    b(mb, 1.6, 0.26, 0.6, c.dark, -2.5, roof + 0.1, 0.0);

    // 车尾：尾装甲板 + 两个纵向油箱 + 排气口
    b(mb, 0.22, 1.3, 2.5, c.dark, -3.42, 1.37, 0.0);
    for sgn in [1.0f32, -1.0] {
        cylx(mb, 0.29, 0.29, 1.5, olive_dark, -3.1, 1.3, sgn * 0.72, 10);
        cylx(mb, 0.31, 0.31, 0.07, metal, -3.81, 1.3, sgn * 0.72, 10);
        cylx(mb, 0.31, 0.31, 0.07, metal, -2.44, 1.3, sgn * 0.72, 10);
    }
    b(mb, 0.7, 0.18, 0.4, metal, -3.0, roof + 0.11, -1.5);

    // 车首大灯 / 驾驶员舱盖 / 潜望镜
    for sgn in [1.0f32, -1.0] {
        let (lx, ly) = gpt(0.62, 0.09);
        brot(
            mb,
            0.2,
            0.2,
            0.22,
            metal_light,
            lx,
            ly,
            sgn * 0.92,
            Quat::from_rotation_z(ga),
        );
    }
    let (hx, hy) = gpt(-0.58, 0.09);
    cylx(mb, 0.3, 0.3, 0.09, c.dark, hx, hy, 0.0, 10);
    let (px, py) = gpt(-0.33, 0.08);
    for v in [-0.24f32, 0.0, 0.24] {
        brot(
            mb,
            0.13,
            0.1,
            0.13,
            metal_light,
            px,
            py,
            v,
            Quat::from_rotation_z(ga),
        );
    }

    // 首上反应装甲
    if relikt {
        for r in 0..2 {
            let (ex, ey) = gpt(-0.14 - r as f32 * 0.44, 0.09);
            for j in 0..5 {
                brot(
                    mb,
                    0.4,
                    0.15,
                    0.68,
                    c.dark,
                    ex,
                    ey,
                    (j as f32 - 2.0) * 0.5,
                    Quat::from_rotation_z(ga),
                );
            }
        }
    } else if kontakt1 {
        let rows = [4i32, 3, 2];
        for (r, count) in rows.iter().enumerate() {
            for j in -*count..=*count {
                let (bx, by) = gpt(-0.06 - r as f32 * 0.24 - 0.12 * j.abs() as f32, 0.08);
                brot(
                    mb,
                    0.2,
                    0.1,
                    0.22,
                    c.dark,
                    bx,
                    by,
                    j as f32 * 0.26,
                    Quat::from_rotation_z(ga),
                );
            }
        }
    }
}

/// T-72B obr.1985（Kontakt-1）车体。
pub fn build_t72_body(side: u8, mb: &mut MeshBuilder) {
    build_t72_hull(side, mb, 3.59, false, false, true);
}

/// T-90M「突破」（Relikt）车体。
pub fn build_t90m_body(side: u8, mb: &mut MeshBuilder) {
    let c = team_shades(side);
    build_t72_hull(side, mb, 3.78, true, true, false);
    let skirt_z = 3.78 / 2.0 - 0.14 / 2.0 - 0.16;
    for sgn in [1.0f32, -1.0] {
        for i in 0..3 {
            b(
                mb,
                0.92,
                0.52,
                0.16,
                c.dark,
                2.2 - i as f32 * 1.1,
                1.18,
                sgn * (skirt_z + 0.15),
            );
        }
    }
}

/// T-72B 铸造圆顶炮塔 + 2A46M 125 mm 炮。
pub fn build_t72_turret(side: u8, mb: &mut MeshBuilder) {
    let c = team_shades(side);
    let r0 = 1.5f32;
    let r1 = 1.15f32;
    let th = 0.42f32;
    let dh = 0.45f32;
    let metal = rgb(palette::METAL);
    let metal_light = rgb(palette::METAL_LIGHT);
    let olive_dark = rgb(palette::OLIVE_DARK);
    let rad_at = |y: f32| -> f32 {
        if y <= th {
            r0 - (r0 - r1) * (y + 0.3) / (th + 0.3)
        } else {
            let k = 1.0 - ((y - th) / dh).powi(2);
            r1 * k.max(0.0).sqrt()
        }
    };
    let roof_at = |r: f32| -> f32 {
        let k = 1.0 - (r / r1).powi(2);
        th + dh * k.max(0.0).sqrt()
    };

    // 铸造炮塔：截锥 + 穹顶
    mb.cylinder_phase(
        Vec3::new(0.0, (th - 0.3) / 2.0, 0.0),
        r1,
        r0,
        th + 0.3,
        14,
        0.0,
        c.main,
    );
    mb.ellipsoid(
        Vec3::new(0.0, th, 0.0),
        Vec3::new(r1, dh, r1),
        6,
        14,
        true,
        c.main,
    );

    // 炮盾 + 2A46M
    b(mb, 0.62, 0.56, 1.0, c.dark, 1.24, 0.42, 0.0);
    cylx(mb, 0.14, 0.145, 4.3, metal_light, 3.65, 0.45, 0.0, 10);
    cylx(mb, 0.245, 0.245, 0.62, metal, 3.55, 0.45, 0.0, 10);
    cylx(mb, 0.16, 0.16, 0.2, metal, 5.72, 0.45, 0.0, 10);

    // 炮塔正面 Kontakt-1 阵列
    let cone_tilt = ((r0 - r1) / th).atan();
    let drdy = |y: f32| -> f32 {
        if y <= th {
            -(r0 - r1) / th
        } else {
            let k = (1.0 - ((y - th) / dh).powi(2)).max(1e-3);
            -r1 * (y - th) / (dh * dh * k.sqrt())
        }
    };
    for sgn in [1.0f32, -1.0] {
        for (y, a0) in [(0.16f32, 0.60f32), (0.52f32, 0.92f32)] {
            let th_ang = if y <= th { cone_tilt } else { -drdy(y).atan() };
            let r = rad_at(y);
            for k in 0..3 {
                let a = sgn * (a0 + k as f32 * 0.3);
                let p = Vec3::new(
                    (r + 0.08 * th_ang.cos()) * a.cos(),
                    y + 0.08 * th_ang.sin(),
                    (r + 0.08 * th_ang.cos()) * a.sin(),
                );
                let rot = Quat::from_rotation_y(-a) * Quat::from_rotation_z(th_ang);
                mb.box_rot(p, Vec3::new(0.16, 0.34, 0.3), rot, c.dark);
            }
        }
    }

    // 车长指挥塔 + NSVT
    let cup_y = roof_at(0.81);
    mb.cylinder(Vec3::new(-0.55, cup_y + 0.16, 0.6), 0.44, 0.32, 10, c.dark);
    mb.cylinder(Vec3::new(-0.55, cup_y + 0.36, 0.6), 0.30, 0.08, 10, metal);
    mb.cylinder(Vec3::new(-0.55, cup_y + 0.46, 0.6), 0.06, 0.26, 6, metal);
    b(mb, 0.55, 0.16, 0.16, metal, -0.28, cup_y + 0.59, 0.6);
    cylx(mb, 0.045, 0.045, 0.62, metal, 0.26, cup_y + 0.59, 0.6, 6);
    b(mb, 0.26, 0.22, 0.2, olive_dark, -0.62, cup_y + 0.48, 0.74);
    mb.cylinder(
        Vec3::new(0.18, roof_at(0.475), -0.44),
        0.28,
        0.09,
        10,
        c.dark,
    );
    soviet_star(
        mb,
        0.32,
        0.02,
        roof_at(0.06) + 0.01,
        -0.02,
        std::f32::consts::FRAC_PI_2,
    );

    // L-4 Luna 探照灯
    b(mb, 0.42, 0.4, 0.32, metal_light, 1.24, 0.72, 0.62);
    b(mb, 0.06, 0.32, 0.26, rgb(palette::GLASS), 1.46, 0.72, 0.62);

    // 潜渡通气管
    let sw = rad_at(0.52) - 0.02;
    mb.cylinder_axis(
        Vec3::new(-sw, 0.52, 0.0),
        0.11,
        0.11,
        0.8,
        8,
        Quat::from_rotation_x(std::f32::consts::FRAC_PI_2),
        metal,
    );
    for sgn in [1.0f32, -1.0] {
        let rot =
            Quat::from_rotation_y(sgn * 0.62) * Quat::from_rotation_x(std::f32::consts::FRAC_PI_2);
        mb.cylinder_axis(
            Vec3::new(-sw + 0.13, 0.52, sgn * 0.56),
            0.11,
            0.11,
            0.42,
            8,
            rot,
            metal,
        );
    }

    // 两侧 902A 烟幕发射器
    for sgn in [1.0f32, -1.0] {
        let sx = 0.6f32;
        let sz = (rad_at(0.46).powi(2) - sx * sx).max(0.01).sqrt();
        smoke_rack(mb, 5, metal, sx, 0.46, sgn * sz, -sgn * 0.8, 0.19, 0.42);
    }
}

/// T-90M 焊接角状炮塔 + 尾舱笼式格栅 + Relikt。
pub fn build_t90m_turret(side: u8, mb: &mut MeshBuilder) {
    let c = team_shades(side);
    let metal = rgb(palette::METAL);
    let metal_light = rgb(palette::METAL_LIGHT);
    let olive_dark = rgb(palette::OLIVE_DARK);
    let cx = -0.15f32;
    let r = 1.52f32;
    let r_at = |y: f32| -> f32 { r - 0.1 * (y + 0.28) / 1.2 };

    // 焊接炮塔本体 + 顶甲板 + 尾舱
    mb.cylinder_phase(
        Vec3::new(cx, 0.32, 0.0),
        1.42,
        r,
        1.2,
        8,
        std::f32::consts::PI / 8.0,
        c.main,
    );
    mb.cylinder_phase(
        Vec3::new(cx, 0.93, 0.0),
        1.44,
        1.44,
        0.1,
        8,
        std::f32::consts::PI / 8.0,
        c.main,
    );
    b(mb, 1.35, 0.8, 2.1, c.main, -2.17, 0.45, 0.0);

    // 尾舱笼式格栅
    let cage_h = 0.95f32;
    let cage_y = 0.42f32;
    for i in 0..7 {
        let x = -1.42 - i as f32 * 0.22;
        for sgn in [1.0f32, -1.0] {
            b(mb, 0.05, cage_h, 0.05, metal, x, cage_y, sgn * 1.12);
        }
    }
    for i in 0..6 {
        b(
            mb,
            0.05,
            cage_h,
            0.05,
            metal,
            -2.84,
            cage_y,
            -0.85 + i as f32 * 0.34,
        );
    }
    for sgn in [1.0f32, -1.0] {
        for y in [0.1f32, 0.88] {
            b(mb, 1.5, 0.06, 0.06, metal, -2.16, y, sgn * 1.12);
        }
    }
    for y in [0.1f32, 0.88] {
        b(mb, 0.06, 0.06, 2.3, metal, -2.84, y, 0.0);
    }

    // 炮塔正面 Relikt
    let ap42 = r_at(0.42) * (std::f32::consts::PI / 8.0).cos() + 0.09;
    for sgn in [1.0f32, -1.0] {
        brot(
            mb,
            0.18,
            0.78,
            0.95,
            c.dark,
            ap42 + cx + 0.05,
            0.42,
            sgn * 0.45,
            Quat::from_rotation_y(-sgn * 0.35),
        );
        let a = sgn * std::f32::consts::FRAC_PI_4;
        brot(
            mb,
            0.16,
            0.72,
            1.05,
            c.dark,
            cx + ap42 * a.cos(),
            0.42,
            ap42 * a.sin(),
            Quat::from_rotation_y(-a),
        );
    }

    // Sosna-U / 车长周视镜 / CROWS
    b(mb, 0.62, 0.46, 0.56, metal, 0.68, 1.17, 0.5);
    b(mb, 0.06, 0.3, 0.42, rgb(palette::GLASS), 1.0, 1.2, 0.5);
    mb.cylinder(Vec3::new(-0.72, 1.18, 0.1), 0.17, 0.42, 8, metal);
    b(mb, 0.44, 0.38, 0.44, metal_light, -0.72, 1.56, 0.1);
    b(mb, 0.06, 0.24, 0.3, rgb(palette::GLASS), -0.49, 1.58, 0.1);
    mb.cylinder(Vec3::new(-0.18, 1.14, 0.94), 0.13, 0.34, 8, metal);
    b(mb, 0.72, 0.18, 0.2, metal, 0.26, 1.38, 0.94);
    cylx(mb, 0.05, 0.05, 0.78, metal, 0.98, 1.38, 0.94, 6);
    b(mb, 0.3, 0.28, 0.24, olive_dark, -0.12, 1.26, 1.1);
    b(mb, 0.2, 0.22, 0.3, metal_light, 0.02, 1.5, 0.94);

    // 舱盖
    mb.cylinder(Vec3::new(-0.62, 1.04, 0.62), 0.3, 0.12, 10, c.dark);
    b(mb, 0.16, 0.1, 0.14, metal, -0.62, 1.06, 0.9);
    mb.cylinder(Vec3::new(-0.02, 1.04, -0.58), 0.27, 0.12, 10, c.dark);

    // 尾舱顶边框 + 器材箱
    for sgn in [1.0f32, -1.0] {
        b(mb, 1.4, 0.08, 0.09, c.dark, -2.17, 0.89, sgn * 1.0);
    }
    b(mb, 0.09, 0.08, 2.06, c.dark, -2.84, 0.89, 0.0);
    b(mb, 0.66, 0.2, 0.46, c.dark, -1.95, 1.0, -0.62);
    b(mb, 0.5, 0.16, 0.42, metal, -2.55, 0.98, 0.52);

    // 风向传感器
    mb.cylinder(Vec3::new(-2.3, 1.24, -0.72), 0.035, 0.62, 5, metal);
    b(mb, 0.2, 0.14, 0.2, metal_light, -2.3, 1.62, -0.72);
    b(mb, 0.34, 0.03, 0.03, metal, -2.3, 1.6, -0.72);
    b(mb, 0.03, 0.03, 0.3, metal, -2.3, 1.53, -0.72);
    soviet_star(mb, 0.34, -0.1, 0.99, -0.15, std::f32::consts::FRAC_PI_2);

    // 2A46M-5 热护套炮
    b(mb, 0.66, 0.6, 0.9, c.dark, 1.28, 0.48, 0.0);
    cylx(mb, 0.175, 0.175, 0.5, metal, 1.75, 0.5, 0.0, 10);
    cylx(mb, 0.2, 0.2, 3.3, c.dark, 3.65, 0.5, 0.0, 10);
    cylx(mb, 0.26, 0.26, 0.5, c.dark, 3.6, 0.5, 0.0, 10);
    cylx(mb, 0.13, 0.13, 0.7, metal, 5.45, 0.5, 0.0, 10);

    // 烟幕发射器
    for sgn in [1.0f32, -1.0] {
        smoke_rack(
            mb,
            5,
            metal,
            0.05,
            0.5,
            sgn * (r_at(0.5) * (std::f32::consts::PI / 8.0).cos() + 0.08),
            -sgn * 1.25,
            0.19,
            0.42,
        );
    }
}
