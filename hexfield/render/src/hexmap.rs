//! 六角世界几何：坐标转换、拾取、相机包围盒与地形坐标。
//!
//! 与旧前端保持一致：**尖顶六边形、奇数列偏移**，世界坐标单位为米，
//! 六边形外接圆半径 [`HEX_RADIUS`] = 6 m。内部统一使用轴向坐标 (q, r)，
//! 渲染与输入时转换为世界坐标 XZ 平面。

use crate::view::{Hex, MapView};
use bevy::prelude::*;

pub use hexfield_ops::hex::{axial_from_offset, offset_from_axial};

/// 六边形外接圆半径（米），与旧 Web 3D 前端一致。
pub const HEX_RADIUS: f32 = 6.0;
/// sqrt(3)，频繁使用，单独定义避免重复计算。
pub const SQRT3: f32 = 1.732_050_8;

/// 轴向坐标 → 世界 XZ 平面坐标（行方向为 +Z）。
pub fn axial_to_world(h: Hex) -> Vec2 {
    let x = SQRT3 * HEX_RADIUS * (h.q as f32 + h.r as f32 * 0.5);
    let z = 1.5 * HEX_RADIUS * h.r as f32;
    Vec2::new(x, z)
}

/// 奇数列偏移 → 轴向（兼容旧命名）。
pub fn offset_to_axial(col: i32, row: i32) -> Hex {
    axial_from_offset(col, row)
}

/// 轴向 → 奇数列偏移（兼容旧命名）。
pub fn axial_to_offset(h: Hex) -> (i32, i32) {
    offset_from_axial(h)
}

/// 世界点是否在矩形地图范围内。
pub fn hex_in_map(h: Hex, cols: i32, rows: i32) -> bool {
    let (c, r) = axial_to_offset(h);
    c >= 0 && r >= 0 && c < cols && r < rows
}

/// 轴向坐标 → 世界坐标（y 由调用方设置）。
pub fn axial_to_world_y(h: Hex, y: f32) -> Vec3 {
    let p = axial_to_world(h);
    Vec3::new(p.x, y, p.y)
}

/// 奇数列偏移坐标 → 世界坐标。
pub fn offset_to_world(col: i32, row: i32) -> Vec2 {
    axial_to_world(offset_to_axial(col, row))
}

/// 世界 XZ → 轴向坐标（立方体取整）。
pub fn world_to_axial(x: f32, z: f32) -> Hex {
    let rf = z / (1.5 * HEX_RADIUS);
    let qf = x / (SQRT3 * HEX_RADIUS) - rf * 0.5;
    let xf = qf;
    let zf = rf;
    let yf = -qf - rf;
    let mut rx = xf.round();
    let ry = yf.round();
    let mut rz = zf.round();
    let dx = (rx - xf).abs();
    let dy = (ry - yf).abs();
    let dz = (rz - zf).abs();
    if dx > dy && dx > dz {
        rx = -ry - rz;
    } else if dy <= dz {
        rz = -rx - ry;
    }
    Hex::new(rx as i32, rz as i32)
}

/// 单位外接圆半径下尖顶六边形六个顶点方向（30°, 90°, 150°, 210°, 270°, 330°）。
pub const UNIT_HEX_CORNERS: [Vec2; 6] = [
    Vec2::new(SQRT3 * 0.5, 0.5),
    Vec2::new(0.0, 1.0),
    Vec2::new(-SQRT3 * 0.5, 0.5),
    Vec2::new(-SQRT3 * 0.5, -0.5),
    Vec2::new(0.0, -1.0),
    Vec2::new(SQRT3 * 0.5, -0.5),
];

/// 六边形六个顶点（世界 XZ），尖顶朝向：角度 30°, 90°, ...
#[inline]
pub fn hex_corners(center: Vec2, radius: f32) -> [Vec2; 6] {
    [
        center + UNIT_HEX_CORNERS[0] * radius,
        center + UNIT_HEX_CORNERS[1] * radius,
        center + UNIT_HEX_CORNERS[2] * radius,
        center + UNIT_HEX_CORNERS[3] * radius,
        center + UNIT_HEX_CORNERS[4] * radius,
        center + UNIT_HEX_CORNERS[5] * radius,
    ]
}

/// 六个轴向邻居方向（与 `Hex::neighbors` 顺序一致）。
pub const AXIAL_DIRS: [(i32, i32); 6] = [(1, 0), (1, -1), (0, -1), (-1, 0), (-1, 1), (0, 1)];

/// 把射线与一条 y 平面求交（用于鼠标拾取）。
/// 返回世界坐标；射线与平面平行或交点反向时返回 `None`。
pub fn ray_plane_y(origin: Vec3, dir: Vec3, plane_y: f32) -> Option<Vec3> {
    if dir.y.abs() < 1e-6 {
        return None;
    }
    let t = (plane_y - origin.y) / dir.y;
    if t < 0.0 {
        return None;
    }
    Some(origin + dir * t)
}

/// 两个六边形之间的世界距离（米），用于动画速度估算。
pub fn hex_world_distance(a: Hex, b: Hex) -> f32 {
    axial_to_world(a).distance(axial_to_world(b))
}

/// 地图所有格子的世界坐标包围盒（含六边形半径），O(1) 计算。
pub fn map_bounds(map: &MapView) -> (Vec2, Vec2) {
    if map.cols <= 0 || map.rows <= 0 {
        return (Vec2::splat(-100.0), Vec2::splat(100.0));
    }
    let last_c = map.cols - 1;
    let last_r = map.rows - 1;
    // 奇数行在 X 方向右偏半格，因此检查行 0/1 与末行/前一行即可精确覆盖所有极值。
    let mut min = Vec2::splat(f32::INFINITY);
    let mut max = Vec2::splat(f32::NEG_INFINITY);
    let sample_rows = [0, 1.min(last_r), (last_r - 1).max(0), last_r];
    let sample_cols = [0, last_c];
    for r in sample_rows {
        for c in sample_cols {
            let p = axial_to_world(axial_from_offset(c, r));
            min = min.min(p - Vec2::splat(HEX_RADIUS));
            max = max.max(p + Vec2::splat(HEX_RADIUS));
        }
    }
    (min, max)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offset_axial_roundtrip() {
        for row in -4..20 {
            for col in -4..40 {
                let h = offset_to_axial(col, row);
                assert_eq!(axial_to_offset(h), (col, row));
            }
        }
    }

    #[test]
    fn world_roundtrip() {
        for row in 0..13 {
            for col in 0..27 {
                let h = offset_to_axial(col, row);
                let p = axial_to_world(h);
                assert_eq!(world_to_axial(p.x, p.y), h, "col={col} row={row}");
            }
        }
    }

    #[test]
    fn neighbors_touch_at_radius() {
        let a = Vec2::ZERO;
        let b = axial_to_world(Hex::new(1, 0));
        assert!((a.distance(b) - SQRT3 * HEX_RADIUS).abs() < 1e-3);
    }
}