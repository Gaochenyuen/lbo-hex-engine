//! 地形：按空间区块分块合并网格（地表、网格线、水面、道路、桥梁、装饰物），
//! 配合预计算 [`TerrainCache`] 与视锥剔除，大幅降低大地图构建与逐帧渲染开销。
//!
//! 高度规则与 Web 3D 前端一致：地貌基准高度 + 海拔级差。每格中心是平顶，
//! 外圈用斜边落到共享棱高；岩石在自身格内隆起，水域下沉。相邻格共用同一
//! 组棱高，所以斜边严丝合缝，不会出现竖直断崖或裂缝。

use super::assets::WorldAssets;
use super::mesh_kit::MeshBuilder;
use crate::hexmap::{self, HEX_RADIUS};
use crate::view::{Hex, KeypointView, MapView, ELEV_MAX};
use bevy::prelude::*;
use std::collections::BTreeMap;
#[cfg(test)]
use std::collections::HashMap;

pub const H_PLAIN: f32 = 0.0;
pub const H_FOREST: f32 = 0.34;
pub const H_BUILDING: f32 = 0.12;
pub const H_ROCK: f32 = 2.35;
pub const H_SLOPE_CAP: f32 = 0.5;
pub const H_WATER: f32 = -0.62;
pub const H_WATER_BED: f32 = -1.55;
pub const H_ROAD: f32 = 0.02;
/// 每级海拔的垂直高度（米）。
pub const ELEV_STEP: f32 = 2.6;

/// 平顶半径占外接圆半径的比例；其余部分做成斜边。
///
/// 0.72 能容纳 0.70R 的道路块和 3.7 m 内的树木/岩石，
/// 同时把格间高差摊到约 1.7 m 宽的斜边上，不再出现竖直侧壁。
pub const TOP_FLAT_RATIO: f32 = 0.72;
/// 斜边外沿相对六边形边界的轻微外扩，盖住浮点接缝。
const TOP_EDGE_SCALE: f32 = 1.003;
/// 地图外缘裙边落到的 Y（与暗色底座顶面衔接）。
const MAP_SKIRT_BOTTOM: f32 = -2.2;
/// 静态地图分块大小（以六边形格为单位）：地表/网格/水面/道路/建筑/装饰物统一按
/// 12×12 区块合并，兼顾低绘制调用数（51×42 仅 20 块）与拉近时 85%~90% 视锥剔除率。
pub(super) const MAP_CHUNK: i32 = 12;

const FLAG_WATER: u8 = 1 << 0;
const FLAG_OBSTACLE: u8 = 1 << 1;
const FLAG_FOREST: u8 = 1 << 2;
const FLAG_BUILDING: u8 = 1 << 3;
const FLAG_ROAD: u8 = 1 << 4;
const FLAG_BRIDGE: u8 = 1 << 5;

/// 自定义地块在渲染缓存中的轻量副本。
#[derive(Clone, Copy, Debug)]
pub struct CustomTerrain {
    pub color: [u8; 3],
    pub height: f32,
    pub decor: super::terrain_style::Decor,
}

/// 预计算的地图几何与查询缓存（每 `scene_revision` 构建一次）。
///
/// 取代逐帧/逐高亮层反复扫描整张地图的 `build_corner_heights` 与 `BTreeSet`/`BTreeMap`
/// 查找，把单格高度查询、屋顶拾取、覆盖层网格生成全部降为 O(1) 扁平数组访问。
#[derive(Resource, Default)]
pub struct TerrainCache {
    pub scene_revision: u64,
    pub cols: i32,
    pub rows: i32,
    flags: Vec<u8>,
    elevations: Vec<i8>,
    center_y: Vec<f32>,
    water_y: Vec<f32>,
    roof_y: Vec<f32>,
    corner_y: Vec<[f32; 6]>,
    /// 地图上所有去重后的屋顶高度，按从高到低排序（供 O(平面数) 屋顶拾取）。
    pub roof_planes: Vec<f32>,
    pub bounds: (Vec2, Vec2),
    /// 每格的自定义地块外观（无则为 None）。
    pub custom: Vec<Option<CustomTerrain>>,
}

impl TerrainCache {
    pub fn build(scene_revision: u64, map: &MapView) -> Self {
        Self::build_with_defs(scene_revision, map, &BTreeMap::new())
    }

    /// 带内容包自定义地块定义构建缓存。
    pub fn build_with_defs(
        scene_revision: u64,
        map: &MapView,
        defs: &BTreeMap<String, super::terrain_style::TerrainDef>,
    ) -> Self {
        let cols = map.cols.max(0);
        let rows = map.rows.max(0);
        let total = (cols as usize) * (rows as usize);
        let mut flags = vec![0u8; total];
        let mut elevations = vec![0i8; total];
        let mut center_y = vec![0.0f32; total];
        let mut water_y = vec![0.0f32; total];
        let mut roof_y = vec![f32::NAN; total];
        let mut edge_y_arr = vec![0.0f32; total];
        let mut custom = vec![None; total];

        let idx_of = |c: i32, r: i32| -> Option<usize> {
            if c < 0 || r < 0 || c >= cols || r >= rows {
                None
            } else {
                Some((r as usize) * (cols as usize) + (c as usize))
            }
        };

        // 一次批量填充各集合标志（避免后续逐格多次 BTreeSet 查询）
        for &h in &map.water {
            let (c, r) = hexmap::axial_to_offset(h);
            if let Some(i) = idx_of(c, r) {
                flags[i] |= FLAG_WATER;
            }
        }
        for &h in &map.obstacles {
            let (c, r) = hexmap::axial_to_offset(h);
            if let Some(i) = idx_of(c, r) {
                flags[i] |= FLAG_OBSTACLE;
            }
        }
        for &h in &map.forests {
            let (c, r) = hexmap::axial_to_offset(h);
            if let Some(i) = idx_of(c, r) {
                flags[i] |= FLAG_FOREST;
            }
        }
        for &h in &map.buildings {
            let (c, r) = hexmap::axial_to_offset(h);
            if let Some(i) = idx_of(c, r) {
                flags[i] |= FLAG_BUILDING;
            }
        }
        for &h in &map.roads {
            let (c, r) = hexmap::axial_to_offset(h);
            if let Some(i) = idx_of(c, r) {
                flags[i] |= FLAG_ROAD;
            }
        }
        for (&h, &e) in &map.elevations {
            let (c, r) = hexmap::axial_to_offset(h);
            if let Some(i) = idx_of(c, r) {
                elevations[i] = e.clamp(-128, 127) as i8;
            }
        }
        for (&h, id) in &map.terrain {
            let (c, r) = hexmap::axial_to_offset(h);
            if let Some(i) = idx_of(c, r) {
                let def = defs.get(id);
                custom[i] = Some(CustomTerrain {
                    color: def.map(|d| d.color).unwrap_or([220, 80, 220]),
                    height: def.map(|d| d.safe_height()).unwrap_or(0.05),
                    decor: def.map(|d| d.decor).unwrap_or_default(),
                });
            }
        }
        for h in bridge_hexes_fast(cols, rows, &flags) {
            let (c, r) = hexmap::axial_to_offset(h);
            if let Some(i) = idx_of(c, r) {
                flags[i] |= FLAG_BRIDGE;
            }
        }

        let mut roof_planes: Vec<f32> = Vec::new();
        for r in 0..rows {
            for c in 0..cols {
                let i = (r as usize) * (cols as usize) + (c as usize);
                let f = flags[i];
                let elev = elevations[i] as f32 * ELEV_STEP;
                let base = custom[i]
                    .map(|c| c.height)
                    .unwrap_or_else(|| base_height_from_flags(c, r, f));
                center_y[i] = base + elev;
                water_y[i] = H_WATER + elev;
                let e_base = if custom[i].is_some() {
                    base
                } else if (f & FLAG_OBSTACLE) != 0 {
                    base.min(H_SLOPE_CAP)
                } else {
                    base
                };
                edge_y_arr[i] = e_base + elev;
                if (f & FLAG_BUILDING) != 0 {
                    let h = hexmap::axial_from_offset(c, r);
                    let kind = super::buildings::building_kind_str(map, h);
                    let ry = elev + H_BUILDING + super::buildings::height(kind);
                    roof_y[i] = ry;
                    if !roof_planes.contains(&ry) {
                        roof_planes.push(ry);
                    }
                }
            }
        }
        roof_planes.sort_by(|a, b| b.partial_cmp(a).unwrap_or(std::cmp::Ordering::Equal));

        // 直接按六角拓扑计算每格 6 个共享角点的平均高度（无需任何 HashMap / 坐标量化）！
        // 六边形角点 k 被自身 h 以及相邻两格 neighbor(5 - k) 和 neighbor((5 - k + 1) % 6) 共享。
        let mut corner_y = vec![[0.0f32; 6]; total];
        for r in 0..rows {
            for c in 0..cols {
                let i = (r as usize) * (cols as usize) + (c as usize);
                let h = hexmap::axial_from_offset(c, r);
                let my_e = edge_y_arr[i];
                let nbrs = h.neighbors();
                let mut ys = [my_e; 6];
                for k in 0..6 {
                    // 边 k 对应 neighbor[5 - k]，边 (k + 5) % 6 对应 neighbor[(6 - k) % 6]
                    let n1 = nbrs[5 - k];
                    let n2 = nbrs[(6 - k) % 6];
                    let mut sum = my_e;
                    let mut cnt = 1u32;
                    let (c1, r1) = hexmap::axial_to_offset(n1);
                    if let Some(i1) = idx_of(c1, r1) {
                        sum += edge_y_arr[i1];
                        cnt += 1;
                    }
                    let (c2, r2) = hexmap::axial_to_offset(n2);
                    if let Some(i2) = idx_of(c2, r2) {
                        sum += edge_y_arr[i2];
                        cnt += 1;
                    }
                    ys[k] = sum / cnt as f32;
                }
                corner_y[i] = ys;
            }
        }

        Self {
            scene_revision,
            cols,
            rows,
            flags,
            elevations,
            center_y,
            water_y,
            roof_y,
            corner_y,
            roof_planes,
            custom,
            bounds: map_bounds(map),
        }
    }

    #[inline]
    pub fn index(&self, h: Hex) -> Option<usize> {
        let (c, r) = hexmap::axial_to_offset(h);
        if c < 0 || r < 0 || c >= self.cols || r >= self.rows {
            None
        } else {
            Some((r as usize) * (self.cols as usize) + (c as usize))
        }
    }

    #[inline]
    pub fn contains(&self, h: Hex) -> bool {
        self.index(h).is_some()
    }

    #[inline]
    pub fn tile_center_y(&self, h: Hex) -> f32 {
        self.index(h)
            .map(|i| self.center_y[i])
            .unwrap_or(H_WATER - 0.3)
    }

    #[inline]
    pub fn tile_water_y(&self, h: Hex) -> f32 {
        self.index(h).map(|i| self.water_y[i]).unwrap_or(H_WATER)
    }

    #[inline]
    pub fn roof_y_at(&self, h: Hex) -> Option<f32> {
        let i = self.index(h)?;
        let y = self.roof_y[i];
        if y.is_nan() { None } else { Some(y) }
    }

    #[inline]
    pub fn corner_y_at(&self, h: Hex) -> [f32; 6] {
        self.index(h)
            .map(|i| self.corner_y[i])
            .unwrap_or([H_WATER - 0.3; 6])
    }

    #[inline]
    pub fn is_water(&self, h: Hex) -> bool {
        self.index(h).is_some_and(|i| (self.flags[i] & FLAG_WATER) != 0)
    }

    #[inline]
    pub fn is_building(&self, h: Hex) -> bool {
        self.index(h).is_some_and(|i| (self.flags[i] & FLAG_BUILDING) != 0)
    }

    #[inline]
    pub fn is_bridge(&self, h: Hex) -> bool {
        self.index(h).is_some_and(|i| (self.flags[i] & FLAG_BRIDGE) != 0)
    }

    #[inline]
    pub fn elevation_at(&self, h: Hex) -> i32 {
        self.index(h).map(|i| self.elevations[i] as i32).unwrap_or(0)
    }

    #[inline]
    pub fn highlight_surface_y(&self, h: Hex) -> f32 {
        if let Some(i) = self.index(h) {
            let f = self.flags[i];
            if (f & FLAG_BUILDING) != 0 {
                self.roof_y[i]
            } else if (f & FLAG_WATER) != 0 {
                self.center_y[i].max(self.water_y[i])
            } else {
                self.center_y[i]
            }
        } else {
            H_WATER - 0.3
        }
    }

    /// 使用预计算缓存构建贴地覆盖层网格：耗时 O(|cells|)，彻底消除整图重建。
    pub fn build_overlay_mesh(&self, cells: &[Hex], y_offset: f32) -> Mesh {
        self.build_colored_overlay_mesh(cells.iter().map(|&h| (h, Color::WHITE)), y_offset)
    }

    pub fn build_colored_overlay_mesh(
        &self,
        cells: impl Iterator<Item = (Hex, Color)>,
        y_offset: f32,
    ) -> Mesh {
        let mut mb = MeshBuilder::new();
        for (h, color) in cells {
            let Some(i) = self.index(h) else {
                continue;
            };
            let f = self.flags[i];
            if (f & FLAG_BUILDING) != 0 {
                mb.hex_face(
                    hexmap::axial_to_world(h),
                    self.roof_y[i] + y_offset,
                    HEX_RADIUS * 0.98,
                    color,
                );
            } else if (f & FLAG_WATER) != 0 {
                mb.hex_face(
                    hexmap::axial_to_world(h),
                    self.water_y[i] + y_offset,
                    HEX_RADIUS * 0.95,
                    color,
                );
            } else {
                push_hex_surface_cached(
                    &mut mb,
                    hexmap::axial_to_world(h),
                    self.center_y[i],
                    self.corner_y[i],
                    color,
                    y_offset,
                );
            }
        }
        mb.build_render_only()
    }
}

#[inline]
fn base_height_from_flags(c: i32, r: i32, f: u8) -> f32 {
    let j = jitter(c, r, 1) * 0.22;
    if (f & FLAG_WATER) != 0 {
        H_WATER_BED
    } else if (f & FLAG_OBSTACLE) != 0 {
        H_ROCK + jitter(c * 7 + 1, r * 3 + 5, 2) * 0.45
    } else if (f & FLAG_FOREST) != 0 {
        H_FOREST + j * 0.6
    } else if (f & FLAG_BUILDING) != 0 {
        H_BUILDING + j * 0.3
    } else if (f & FLAG_ROAD) != 0 {
        H_ROAD + j * 0.25
    } else {
        H_PLAIN + j
    }
}

pub(super) fn hash2(col: i32, row: i32) -> f32 {
    let mut h = (col.wrapping_mul(73856093)) ^ (row.wrapping_mul(19349663));
    h = (h ^ (h >> 13)).wrapping_mul(1274126177);
    ((h as u32) % 1000) as f32 / 1000.0
}

fn jitter(col: i32, row: i32, salt: i32) -> f32 {
    (hash2(col * 31 + salt * 977, row * 17 + salt * 131) - 0.5) * 2.0
}

fn tile_idx(map: &MapView, h: Hex) -> Option<i32> {
    let (c, r) = hexmap::axial_to_offset(h);
    if c < 0 || r < 0 || c >= map.cols || r >= map.rows {
        None
    } else {
        Some(r)
    }
}

/// 地貌基准高度（不含海拔）。
fn base_height(map: &MapView, h: Hex) -> f32 {
    let (c, r) = hexmap::axial_to_offset(h);
    let j = jitter(c, r, 1) * 0.22;
    if map.water.contains(&h) {
        H_WATER_BED
    } else if map.obstacles.contains(&h) {
        H_ROCK + jitter(c * 7 + 1, r * 3 + 5, 2) * 0.45
    } else if map.forests.contains(&h) {
        H_FOREST + j * 0.6
    } else if map.buildings.contains(&h) {
        H_BUILDING + j * 0.3
    } else if map.roads.contains(&h) {
        H_ROAD + j * 0.25
    } else {
        H_PLAIN + j
    }
}

/// 格心高度（含海拔与岩石隆起）；单位落位、拾取、镜头都用它。
pub fn tile_center_y(map: &MapView, h: Hex) -> f32 {
    if tile_idx(map, h).is_none() {
        return H_WATER - 0.3;
    }
    let elev = map.elevation_at(h) as f32 * ELEV_STEP;
    base_height(map, h) + elev
}

/// 水面高度（水域格）。
pub fn tile_water_y(map: &MapView, h: Hex) -> f32 {
    let elev = map.elevation_at(h) as f32 * ELEV_STEP;
    H_WATER + elev
}

/// 供共享棱使用的“视觉高度”：岩山先夹到坡顶上限，海拔照样保留。
fn edge_height(map: &MapView, h: Hex) -> f32 {
    let base = base_height(map, h);
    let base = if map.obstacles.contains(&h) {
        base.min(H_SLOPE_CAP)
    } else {
        base
    };
    base + map.elevation_at(h) as f32 * ELEV_STEP
}

#[cfg(test)]
type CornerKey = (i32, i32);

/// 以 0.01 m 量化顶点坐标，保证相邻格把同一个棱认成同一个 key。
#[cfg(test)]
pub(super) fn corner_key(p: Vec2) -> CornerKey {
    ((p.x * 100.0).round() as i32, (p.y * 100.0).round() as i32)
}

/// 预计算整张地图的共享棱高：每条棱取共用它的 1~3 个格的平均。
#[cfg(test)]
pub(super) fn build_corner_heights(map: &MapView) -> HashMap<CornerKey, f32> {
    let cap = (map.cols.max(0) as usize) * (map.rows.max(0) as usize) * 3;
    let mut acc: HashMap<CornerKey, (f32, u32)> = HashMap::with_capacity(cap);
    for row in 0..map.rows {
        for col in 0..map.cols {
            let h = hexmap::axial_from_offset(col, row);
            let center = hexmap::axial_to_world(h);
            let h_edge = edge_height(map, h);
            for corner in hexmap::hex_corners(center, HEX_RADIUS) {
                let entry = acc.entry(corner_key(corner)).or_insert((0.0, 0));
                entry.0 += h_edge;
                entry.1 += 1;
            }
        }
    }
    acc.into_iter()
        .map(|(key, (sum, count))| (key, sum / count.max(1) as f32))
        .collect()
}

/// 自定义地块的地表颜色：与内置地表使用同一海拔/抖动规则。
#[inline]
fn custom_tile_color(col: i32, row: i32, custom: CustomTerrain, elev: f32) -> Color {
    let j = jitter(col, row, 3);
    let base = Color::srgb_u8(custom.color[0], custom.color[1], custom.color[2]);
    let s = base.to_srgba();
    let fac = 1.0 + elev * 0.035;
    Color::srgb(
        (s.red * fac * (1.0 + j * 0.03)).clamp(0.0, 1.0),
        (s.green * fac * (1.0 + j * 0.03)).clamp(0.0, 1.0),
        (s.blue * fac * (1.0 + j * 0.03)).clamp(0.0, 1.0),
    )
}

/// 地形配色（扁平标志版，无 BTreeSet 查找）。
#[inline]
fn tile_color_from_flags(
    c: i32,
    r: i32,
    f: u8,
    elev: f32,
    palette: &super::buildings::art::TerrainPalette,
) -> Color {
    let j = jitter(c, r, 3);
    let [red, green, blue] = if (f & FLAG_WATER) != 0 {
        palette.water
    } else if (f & FLAG_OBSTACLE) != 0 {
        palette.rock
    } else if (f & FLAG_FOREST) != 0 {
        palette.forest
    } else if (f & FLAG_BUILDING) != 0 {
        palette.building
    } else if (f & FLAG_ROAD) != 0 {
        palette.road
    } else if j > 0.45 {
        palette.plain_light
    } else if j < -0.35 {
        palette.plain_dry
    } else {
        palette.plain
    };
    let base = Color::srgb_u8(red, green, blue);
    let s = base.to_srgba();
    let fac = 1.0 + elev * 0.035;
    Color::srgb(
        (s.red * fac * (1.0 + j * 0.03)).clamp(0.0, 1.0),
        (s.green * fac * (1.0 + j * 0.03)).clamp(0.0, 1.0),
        (s.blue * fac * (1.0 + j * 0.03)).clamp(0.0, 1.0),
    )
}

/// 单个六边形的地表（共享顶点优化版：18 顶点 16 三角形，替代旧版 42 顶点 18 三角形）。
#[inline]
fn push_hex_surface_cached(
    mb: &mut MeshBuilder,
    center: Vec2,
    center_y: f32,
    corner_ys: [f32; 6],
    color: Color,
    y_offset: f32,
) {
    let y = center_y + y_offset;
    let outer_radius = HEX_RADIUS * TOP_EDGE_SCALE;
    let flat_radius = outer_radius * TOP_FLAT_RATIO;
    let outer2 = hexmap::hex_corners(center, outer_radius);
    let inner2 = hexmap::hex_corners(center, flat_radius);

    let run = (outer_radius - flat_radius).max(0.01);
    let mut inner = [Vec3::ZERO; 6];
    let mut outer = [Vec3::ZERO; 6];
    let mut normals = [Vec3::Y; 6];
    for k in 0..6 {
        let ey = corner_ys[k] + y_offset;
        inner[k] = Vec3::new(inner2[k].x, y, inner2[k].y);
        outer[k] = Vec3::new(outer2[k].x, ey, outer2[k].y);
        let radial = hexmap::UNIT_HEX_CORNERS[k];
        let slope = (ey - y) / run;
        normals[k] = Vec3::new(-slope * radial.x, 1.0, -slope * radial.y).normalize_or_zero();
    }

    // 平顶（6 顶点 4 三角形）
    mb.hex_face(center, y, flat_radius, color);
    // 斜边环（12 共享顶点 12 三角形）
    mb.hex_bevel_ring(inner, outer, normals, color);
}

/// 地图外缘裙边：从最外圈斜边落到暗色底座，避免地图边缘悬空。
fn push_map_skirt_cached(
    mb: &mut MeshBuilder,
    cache: &TerrainCache,
    h: Hex,
    color: Color,
    corner_ys: [f32; 6],
) {
    let center = hexmap::axial_to_world(h);
    let outer_radius = HEX_RADIUS * TOP_EDGE_SCALE;
    let outer = hexmap::hex_corners(center, outer_radius);
    let s = color.to_srgba();
    let side = Color::srgb(s.red * 0.46, s.green * 0.46, s.blue * 0.44);
    let nbrs = h.neighbors();

    for k in 0..6 {
        let j = (k + 1) % 6;
        let n = nbrs[5 - k];
        if cache.contains(n) {
            continue;
        }
        let yk = corner_ys[k];
        let yj = corner_ys[j];
        let bottom = MAP_SKIRT_BOTTOM.min(yk.min(yj) - 0.1);
        let p = [
            Vec3::new(outer[k].x, yk, outer[k].y),
            Vec3::new(outer[j].x, yj, outer[j].y),
            Vec3::new(outer[j].x, bottom, outer[j].y),
            Vec3::new(outer[k].x, bottom, outer[k].y),
        ];
        let mid = (outer[k] + outer[j]) * 0.5;
        let outward = (mid - center).normalize_or_zero();
        mb.quad(p, Vec3::new(outward.x, 0.0, outward.y), side);
    }
}

/// 生成整张地形网格（兼容测试与无缓存调用）。
#[cfg(test)]
fn build_terrain_mesh(map: &MapView, palette: &super::buildings::art::TerrainPalette) -> Mesh {
    let cache = TerrainCache::build(0, map);
    let mut mb = MeshBuilder::new();
    for row in 0..cache.rows {
        for col in 0..cache.cols {
            let i = (row as usize) * (cache.cols as usize) + (col as usize);
            let h = hexmap::axial_from_offset(col, row);
            let base = tile_color_from_flags(
                col,
                row,
                cache.flags[i],
                cache.elevations[i] as f32,
                palette,
            );
            push_hex_surface_cached(
                &mut mb,
                hexmap::axial_to_world(h),
                cache.center_y[i],
                cache.corner_y[i],
                base,
                0.0,
            );
            push_map_skirt_cached(&mut mb, &cache, h, base, cache.corner_y[i]);
        }
    }
    mb.build()
}

/// 构建贴地的整格覆盖层（无缓存兼容版本；游戏主循环优先使用 `TerrainCache::build_overlay_mesh`）。
pub fn build_overlay_mesh(map: &MapView, cells: &[Hex], y_offset: f32) -> Mesh {
    build_colored_overlay_mesh(map, cells.iter().map(|&h| (h, Color::WHITE)), y_offset)
}

pub fn build_colored_overlay_mesh(
    map: &MapView,
    cells: impl Iterator<Item = (Hex, Color)>,
    y_offset: f32,
) -> Mesh {
    // 局部按需计算角点高度：避免为了 20 个高亮格扫描整张 6400 格大地图！
    let mut mb = MeshBuilder::new();
    for (h, color) in cells {
        if map.buildings.contains(&h) {
            mb.hex_face(
                hexmap::axial_to_world(h),
                super::buildings::roof_y(map, h) + y_offset,
                HEX_RADIUS * 0.98,
                color,
            );
        } else if map.water.contains(&h) {
            let center = hexmap::axial_to_world(h);
            let y = tile_water_y(map, h) + y_offset;
            mb.hex_face(center, y, HEX_RADIUS * 0.95, color);
        } else {
            let my_e = edge_height(map, h);
            let nbrs = h.neighbors();
            let mut cys = [my_e; 6];
            for k in 0..6 {
                let n1 = nbrs[5 - k];
                let n2 = nbrs[(6 - k) % 6];
                let mut sum = my_e;
                let mut cnt = 1u32;
                if map.contains(n1) {
                    sum += edge_height(map, n1);
                    cnt += 1;
                }
                if map.contains(n2) {
                    sum += edge_height(map, n2);
                    cnt += 1;
                }
                cys[k] = sum / cnt as f32;
            }
            push_hex_surface_cached(
                &mut mb,
                hexmap::axial_to_world(h),
                tile_center_y(map, h),
                cys,
                color,
                y_offset,
            );
        }
    }
    mb.build()
}

/// 判断是否应由当前格发出第 `edge_idx` 条六边形网格边（严格去重，每条公共边只画一次）。
#[inline]
fn should_emit_grid_edge(cache: &TerrainCache, h: Hex, h_is_bldg: bool, neighbor: Hex) -> bool {
    if let Some(ni) = cache.index(neighbor) {
        // 内部公共边按 (q, r) 字典序仅由较小一侧发出，消除 2× 重复绘制与透明叠加。
        if (h.q, h.r) > (neighbor.q, neighbor.r) {
            return false;
        }
        // 两端都在建筑内的底边被屋顶和外墙完全遮挡，跳过。
        if h_is_bldg && (cache.flags[ni] & FLAG_BUILDING) != 0 {
            return false;
        }
    }
    true
}

fn push_hex_grid_edges(mb: &mut MeshBuilder, cache: &TerrainCache, h: Hex, idx: usize) {
    let center = hexmap::axial_to_world(h);
    let corners = hexmap::hex_corners(center, HEX_RADIUS);
    let cys = cache.corner_y[idx];
    let nbrs = h.neighbors();
    let h_is_bldg = (cache.flags[idx] & FLAG_BUILDING) != 0;
    let color = Color::srgba(0.72, 0.78, 0.58, 0.42);
    let half = 0.16;

    for i in 0..6 {
        let neighbor = nbrs[5 - i];
        if !should_emit_grid_edge(cache, h, h_is_bldg, neighbor) {
            continue;
        }
        let j = (i + 1) % 6;
        let a = Vec3::new(corners[i].x, cys[i] + 0.06, corners[i].y);
        let b = Vec3::new(corners[j].x, cys[j] + 0.06, corners[j].y);
        let d = b - a;
        if d.length_squared() < 1e-6 {
            continue;
        }
        let dir = d.normalize();
        let perp = Vec3::new(-dir.z, 0.0, dir.x) * half;
        mb.quad([a - perp, b - perp, b + perp, a + perp], Vec3::Y, color);
    }
}

/// 六边形网格线（无缓存兼容版本；公共边已去重，顶点与面数减半）。
pub fn build_grid_mesh(map: &MapView) -> Mesh {
    let cache = TerrainCache::build(0, map);
    let mut mb = MeshBuilder::new();
    mb.reserve((cache.cols * cache.rows) as usize * 12, (cache.cols * cache.rows) as usize * 18);
    for row in 0..cache.rows {
        for col in 0..cache.cols {
            let idx = (row as usize) * (cache.cols as usize) + (col as usize);
            let h = hexmap::axial_from_offset(col, row);
            push_hex_grid_edges(&mut mb, &cache, h, idx);
        }
    }
    mb.build()
}

/// 水面：每个水域格一块水平六边形（无缓存兼容版本）。
pub fn build_water_mesh(map: &MapView) -> Mesh {
    let mut mb = MeshBuilder::new();
    for &h in &map.water {
        if !map.contains(h) {
            continue;
        }
        let center = hexmap::axial_to_world(h);
        let y = tile_water_y(map, h);
        let shade = if map.elevation_at(h) < 0 { 0.82 } else { 1.0 };
        let color = Color::srgb(shade, shade, shade);
        mb.hex_face(center, y, HEX_RADIUS * 0.97, color);
    }
    mb.build()
}

/// 道路/桥梁：略高于地表，车辆在视觉上能看出道路走向（无缓存兼容版本）。
pub fn build_road_mesh(map: &MapView) -> Mesh {
    let mut mb = MeshBuilder::new();
    let bridges = bridge_hexes(map);
    let bridge_set: std::collections::BTreeSet<Hex> = bridges.iter().copied().collect();
    for &h in &map.roads {
        if !map.contains(h) {
            continue;
        }
        let center = hexmap::axial_to_world(h);
        let is_bridge = bridge_set.contains(&h);
        let y = if is_bridge {
            tile_water_y(map, h) + 0.55
        } else {
            tile_center_y(map, h) + 0.06
        };
        let color = if is_bridge {
            Color::srgb_u8(120, 104, 82)
        } else {
            Color::srgb_u8(74, 72, 70)
        };
        mb.hex_face(center, y, HEX_RADIUS * 0.70, color);
    }
    mb.build()
}

/// 分块生成地形/网格/水面/道路/桥梁/建筑/装饰物/据点，并返回预计算的 [`TerrainCache`]。
#[allow(clippy::too_many_arguments)]
pub fn spawn_terrain(
    commands: &mut Commands,
    parent: Entity,
    scene_revision: u64,
    map: &MapView,
    keypoints: &[KeypointView],
    shadows: bool,
    assets: &WorldAssets,
    meshes: &mut Assets<Mesh>,
) -> TerrainCache {
    let cache = TerrainCache::build_with_defs(scene_revision, map, &assets.terrain_defs);

    // 1. 按 12×12 区块构建地图网格：
    //    地表 + 水面 + 道路 + 树木/岩石 全部使用相同的无光照不透明背面剔除顶点色材质，
    //    合并进每个区块的单个 `terrain-opaque-{cx}-{cy}` 网格，把每块绘制调用再压减 3~4 倍！
    let chunks_x = ((cache.cols + MAP_CHUNK - 1) / MAP_CHUNK).max(0);
    let chunks_y = ((cache.rows + MAP_CHUNK - 1) / MAP_CHUNK).max(0);
    let palette = &assets.terrain_palette;
    let tree_pine = meshes.get(&assets.tree_pine).cloned();
    let tree_broad = meshes.get(&assets.tree_broad).cloned();
    let rock = meshes.get(&assets.rock).cloned();
    // 与原 water_material (srgb 0.26, 0.55, 0.72) × 烘焙光照顶点色精确等价的线性颜色。
    let water_lin = Color::srgb(0.26, 0.55, 0.72).to_linear();
    let water_deep_k = (Color::srgb(0.82, 0.82, 0.82).to_linear().red * 1.144_726_3).min(1.0);
    let water_col_normal = Color::LinearRgba(water_lin);
    let water_col_deep = Color::LinearRgba(LinearRgba::rgb(
        water_lin.red * water_deep_k,
        water_lin.green * water_deep_k,
        water_lin.blue * water_deep_k,
    ));

    let night = map.night;
    for cy in 0..chunks_y {
        let r0 = cy * MAP_CHUNK;
        let r1 = (r0 + MAP_CHUNK).min(cache.rows);
        for cx in 0..chunks_x {
            let c0 = cx * MAP_CHUNK;
            let c1 = (c0 + MAP_CHUNK).min(cache.cols);
            let cell_cap = ((c1 - c0) * (r1 - r0)) as usize;

            let mut opaque_mb = MeshBuilder::new();
            opaque_mb.reserve(cell_cap * 24, cell_cap * 64);
            let mut water_mb = MeshBuilder::new().without_baked_light();
            let mut grid_mb = MeshBuilder::new();
            grid_mb.reserve(cell_cap * 12, cell_cap * 18);

            for row in r0..r1 {
                for col in c0..c1 {
                    let i = (row as usize) * (cache.cols as usize) + (col as usize);
                    let f = cache.flags[i];
                    let custom = cache.custom[i];
                    // 自定义地块覆盖内置地块的地表外观；规则语义仍由内容包展开到 flags。
                    let visual_f = if custom.is_some() { 0 } else { f };
                    let h = hexmap::axial_from_offset(col, row);
                    let center = hexmap::axial_to_world(h);
                    let elev = cache.elevations[i] as f32;
                    let base = if let Some(c) = custom {
                        custom_tile_color(col, row, c, elev)
                    } else {
                        tile_color_from_flags(col, row, f, elev, palette)
                    };

                    // 若该格及其全部 6 个邻格均在图内且皆为建筑，其地表完全被建筑屋顶与外墙封闭，可跳过。
                    let buried_building = (visual_f & FLAG_BUILDING) != 0
                        && h.neighbors().iter().all(|&n| cache.is_building(n));
                    if !buried_building {
                        // 白天沿用烘焙方向光（配合 unlit 材质）；黑夜走真实 PBR 月光，关闭地表烘焙避免与月光方向冲突。
                        opaque_mb.set_bake_light(!night);
                        push_hex_surface_cached(
                            &mut opaque_mb,
                            center,
                            cache.center_y[i],
                            cache.corner_y[i],
                            base,
                            0.0,
                        );
                        push_map_skirt_cached(&mut opaque_mb, &cache, h, base, cache.corner_y[i]);
                    }

                    push_hex_grid_edges(&mut grid_mb, &cache, h, i);

                    if (visual_f & FLAG_WATER) != 0 {
                        if night {
                            // 黑夜水体独立为光泽 PBR 网格，呈现深夜月光反光层次。
                            let shade = if cache.elevations[i] < 0 { 0.80 } else { 1.0 };
                            water_mb.hex_face(
                                center,
                                cache.water_y[i],
                                HEX_RADIUS * 0.97,
                                Color::srgb(shade, shade, shade),
                            );
                        } else {
                            opaque_mb.set_bake_light(false);
                            let color = if cache.elevations[i] < 0 {
                                water_col_deep
                            } else {
                                water_col_normal
                            };
                            opaque_mb.hex_face(center, cache.water_y[i], HEX_RADIUS * 0.97, color);
                        }
                    }

                    if (visual_f & FLAG_ROAD) != 0 {
                        opaque_mb.set_bake_light(!night);
                        let is_bridge = (visual_f & FLAG_BRIDGE) != 0;
                        let y = if is_bridge {
                            cache.water_y[i] + 0.55
                        } else {
                            cache.center_y[i] + 0.06
                        };
                        let color = if is_bridge {
                            Color::srgb_u8(120, 104, 82)
                        } else {
                            Color::srgb_u8(74, 72, 70)
                        };
                        opaque_mb.hex_face(center, y, HEX_RADIUS * 0.70, color);
                    }

                    let custom_trees = custom.is_some_and(|c| c.decor == super::terrain_style::Decor::Tree);
                    if (visual_f & FLAG_FOREST) != 0 || custom_trees {
                        let y = cache.center_y[i];
                        let n = 3 + (hash2(col, row).abs() * 2.0) as i32;
                        for k in 0..n {
                            let a = hash2(col + k * 37, row + k * 19) * std::f32::consts::TAU;
                            let rr = 1.4 + hash2(col * 5 + k, row * 7 + 3) * 2.3;
                            let px = center.x + a.cos() * rr;
                            let pz = center.y + a.sin() * rr;
                            let scale = 0.8 + hash2(col + k, row + k * 3) * 0.55;
                            let mesh = if (col + row + k) % 3 == 0 {
                                tree_broad.as_ref()
                            } else {
                                tree_pine.as_ref()
                            };
                            if let Some(mesh) = mesh {
                                let transform = Mat4::from_scale_rotation_translation(
                                    Vec3::splat(scale),
                                    Quat::from_rotation_y(a * 1.7),
                                    Vec3::new(px, y + 0.1, pz),
                                );
                                opaque_mb.append_mesh_transformed(mesh, transform);
                            }
                        }
                    }

                    let custom_rocks = custom.is_some_and(|c| c.decor == super::terrain_style::Decor::Rock);
                    if (visual_f & FLAG_OBSTACLE) != 0 || custom_rocks {
                        let y = cache.center_y[i];
                        for k in 0..2 {
                            let a = hash2(col * 11 + k, row * 13 + k * 5) * std::f32::consts::TAU;
                            let rr = 1.0 + hash2(col + k * 3, row + k) * 2.2;
                            let px = center.x + a.cos() * rr;
                            let pz = center.y + a.sin() * rr;
                            let scale = 0.7 + hash2(col + k, row + 9) * 0.8;
                            if let Some(mesh) = rock.as_ref() {
                                let transform = Mat4::from_scale_rotation_translation(
                                    Vec3::new(scale * 1.3, scale, scale * 1.1),
                                    Quat::from_rotation_y(a * 2.3),
                                    Vec3::new(px, y + 0.2, pz),
                                );
                                opaque_mb.append_mesh_transformed(mesh, transform);
                            }
                        }
                    }
                }
            }

            let use_fast_night = night && !shadows;
            let terrain_mat = if night {
                &assets.terrain_material_night
            } else {
                &assets.terrain_material
            };
            let grid_mat = if night {
                &assets.grid_material_night
            } else {
                &assets.grid_material
            };
            if !opaque_mb.is_empty() {
                if use_fast_night {
                    // 黑夜无阴影地表/林木无视角相关高光：直接将月光+轮廓补光+天光烘焙进顶点色，
                    // 复用与白天相同的超轻 unlit 渲染管线，视觉逐项等价且省去全屏逐片元光照开销。
                    opaque_mb.bake_night_moonlight(
                        Color::srgb(0.84, 0.90, 0.98),
                        [0.008, 0.014, 0.025],
                    );
                }
                let mesh_handle = meshes.add(opaque_mb.build_render_only());
                let mat = if use_fast_night {
                    &assets.terrain_material
                } else {
                    terrain_mat
                };
                commands.spawn((
                    Name::new(format!("terrain-opaque-{cx}-{cy}")),
                    Mesh3d(mesh_handle),
                    MeshMaterial3d(mat.clone()),
                    Transform::default(),
                    bevy::pbr::NotShadowCaster,
                    ChildOf(parent),
                ));
            }
            if night && !water_mb.is_empty() {
                let mesh_handle = meshes.add(water_mb.build_render_only());
                if use_fast_night {
                    commands.spawn((
                        Name::new(format!("terrain-water-{cx}-{cy}")),
                        Mesh3d(mesh_handle),
                        MeshMaterial3d(assets.water_night_fast.clone()),
                        Transform::default(),
                        bevy::pbr::NotShadowCaster,
                        ChildOf(parent),
                    ));
                } else {
                    commands.spawn((
                        Name::new(format!("terrain-water-{cx}-{cy}")),
                        Mesh3d(mesh_handle),
                        MeshMaterial3d(assets.water_material_night.clone()),
                        Transform::default(),
                        bevy::pbr::NotShadowCaster,
                        ChildOf(parent),
                    ));
                }
            }
            if !grid_mb.is_empty() {
                commands.spawn((
                    Name::new(format!("terrain-grid-{cx}-{cy}")),
                    Mesh3d(meshes.add(grid_mb.build_render_only())),
                    MeshMaterial3d(grid_mat.clone()),
                    Transform::default(),
                    bevy::pbr::NotShadowCaster,
                    ChildOf(parent),
                ));
            }
        }
    }

    // 2. 地图底座（裙边之下的暗色岩层）
    let (min, max) = cache.bounds;
    let center = (min + max) * 0.5;
    let size = (max - min) + Vec2::splat(HEX_RADIUS * 3.0);
    commands.spawn((
        Name::new("terrain-base"),
        Mesh3d(meshes.add(Cuboid::new(size.x, 10.0, size.y))),
        MeshMaterial3d(assets.base_material.clone()),
        Transform::from_xyz(center.x, -7.0, center.y),
        bevy::pbr::NotShadowCaster,
        ChildOf(parent),
    ));

    // 3. 桥梁合并：全部桥面合入 1 个网格、全部护栏合入 1 个网格（替代 3×N 个独立实体与重复 Cuboid）。
    let mut bridge_decks = MeshBuilder::new().without_baked_light();
    let mut bridge_rails = MeshBuilder::new().without_baked_light();
    for row in 0..cache.rows {
        for col in 0..cache.cols {
            let i = (row as usize) * (cache.cols as usize) + (col as usize);
            if (cache.flags[i] & FLAG_BRIDGE) == 0 {
                continue;
            }
            let h = hexmap::axial_from_offset(col, row);
            let c = hexmap::axial_to_world(h);
            let y = cache.water_y[i] + 0.28;
            bridge_decks.box_(
                Vec3::new(c.x, y, c.y),
                Vec3::new(HEX_RADIUS * 1.6, 0.32, HEX_RADIUS * 1.15),
                Color::WHITE,
            );
            for side in [-1.0, 1.0] {
                bridge_rails.box_(
                    Vec3::new(c.x, y + 0.55, c.y + side * HEX_RADIUS * 0.55),
                    Vec3::new(HEX_RADIUS * 1.6, 0.18, 0.14),
                    Color::WHITE,
                );
            }
        }
    }
    if !bridge_decks.is_empty() {
        commands.spawn((
            Name::new("terrain-bridges-decks"),
            Mesh3d(meshes.add(bridge_decks.build_render_only())),
            MeshMaterial3d(assets.bridge_material.clone()),
            Transform::default(),
            ChildOf(parent),
        ));
    }
    if !bridge_rails.is_empty() {
        commands.spawn((
            Name::new("terrain-bridges-rails"),
            Mesh3d(meshes.add(bridge_rails.build_render_only())),
            MeshMaterial3d(assets.metal_material.clone()),
            Transform::default(),
            ChildOf(parent),
        ));
    }

    // 4. 建筑（单纹理数组材质 + 索引化按区块合并，每区块 1 次绘制调用）
    super::buildings::spawn(commands, parent, map, &cache, shadows, assets, meshes);

    // 6. 关键据点 / 大本营：旗帜 + 阵营色地面标记。
    for kp in keypoints {
        let h = &kp.hex;
        let center = hexmap::axial_to_world(*h);
        let y = cache.highlight_surface_y(*h);
        let side = kp.owner.unwrap_or(0) as usize;
        let is_hq = kp.kind == "hq";
        let flag_material = assets.flag_material(side);
        let marker_material = assets.objective_material(side);
        commands.spawn((
            super::KeypointVisual {
                hex: *h,
                role: super::KeypointVisualRole::Ground,
            },
            Mesh3d(if is_hq {
                assets.hq_rings.clone()
            } else {
                assets.keypoint_outline.clone()
            }),
            MeshMaterial3d(marker_material),
            Transform::from_xyz(center.x, y + if is_hq { 0.20 } else { 0.16 }, center.y),
            ChildOf(parent),
        ));
        commands.spawn((
            Mesh3d(assets.flag_pole.clone()),
            MeshMaterial3d(assets.metal_material.clone()),
            Transform::from_xyz(center.x, y, center.y),
            ChildOf(parent),
        ));
        commands.spawn((
            super::KeypointVisual {
                hex: *h,
                role: super::KeypointVisualRole::Flag,
            },
            Mesh3d(assets.flag_cloth.clone()),
            MeshMaterial3d(flag_material),
            Transform::from_xyz(center.x + 0.9, y + 4.2, center.y),
            ChildOf(parent),
        ));
    }

    cache
}

/// 基于扁平标志数组的快速桥梁格判定（与 `bridge_hexes` 结果完全一致）。
fn bridge_hexes_fast(cols: i32, rows: i32, flags: &[u8]) -> Vec<Hex> {
    use std::collections::BTreeSet;
    let idx = |c: i32, r: i32| -> Option<usize> {
        if c < 0 || r < 0 || c >= cols || r >= rows {
            None
        } else {
            Some((r as usize) * (cols as usize) + (c as usize))
        }
    };
    let is_water_cr = |c: i32, r: i32| -> bool {
        idx(c, r).is_some_and(|i| (flags[i] & FLAG_WATER) != 0)
    };
    let is_land_cr = |c: i32, r: i32| -> bool {
        idx(c, r).is_some_and(|i| (flags[i] & (FLAG_WATER | FLAG_OBSTACLE)) == 0)
    };
    let is_water = |h: Hex| -> bool {
        let (c, r) = hexmap::offset_from_axial(h);
        is_water_cr(c, r)
    };
    let is_land = |h: Hex| -> bool {
        let (c, r) = hexmap::offset_from_axial(h);
        is_land_cr(c, r)
    };

    let mut bridges: BTreeSet<Hex> = BTreeSet::new();
    let row_water_bounds = |r: i32| -> Option<(i32, i32)> {
        let mut cmin = i32::MAX;
        let mut cmax = i32::MIN;
        for c in 0..cols {
            if is_water_cr(c, r) {
                cmin = cmin.min(c);
                cmax = cmax.max(c);
            }
        }
        (cmin <= cmax).then_some((cmin, cmax))
    };
    let row_bounds: Vec<Option<(i32, i32)>> = (0..rows).map(row_water_bounds).collect();
    for r in 0..rows {
        if row_bounds[r as usize].is_some() {
            continue;
        }
        let up = if r > 0 { row_bounds[(r - 1) as usize] } else { None };
        let down = if r + 1 < rows { row_bounds[(r + 1) as usize] } else { None };
        let (cmin, cmax) = match (up, down) {
            (Some((a, b)), Some((c, d))) => (a.min(c), b.max(d)),
            (Some(x), None) | (None, Some(x)) => x,
            (None, None) => continue,
        };
        if cmax - cmin <= 4 {
            for c in cmin..=cmax {
                if is_land_cr(c, r) {
                    bridges.insert(hexmap::axial_from_offset(c, r));
                }
            }
        }
    }

    let mut opp_set: BTreeSet<Hex> = BTreeSet::new();
    for r in 0..rows {
        for c in 0..cols {
            if !is_land_cr(c, r) {
                continue;
            }
            let opp = (is_water_cr(c, r - 1) && is_water_cr(c, r + 1))
                || (is_water_cr(c + 1, r) && is_water_cr(c - 1, r));
            if opp {
                let h = hexmap::axial_from_offset(c, r);
                if !bridges.contains(&h) {
                    opp_set.insert(h);
                }
            }
        }
    }
    let mut chain: BTreeSet<Hex> = BTreeSet::new();
    for &h in &opp_set {
        if h.neighbors().iter().any(|n| opp_set.contains(n)) {
            chain.insert(h);
        }
    }
    let mut extra: BTreeSet<Hex> = BTreeSet::new();
    for &h in &chain {
        for n in h.neighbors() {
            if is_land(n) && !chain.contains(&n) && n.neighbors().iter().any(|nn| is_water(*nn)) {
                extra.insert(n);
            }
        }
    }
    for h in chain.into_iter().chain(extra) {
        bridges.insert(h);
    }
    bridges.into_iter().collect()
}

/// 桥梁格（纯几何判定，与旧版地图规则一致）：
/// ① 横向桥：无水域行 + 上下行有水域 + 投影并集窄（宽 ≤ 4）；
/// ② 斜向桥链：陆地格被水域对立两侧夹住，且互为 6 邻成组，组外扩 1 层。
pub fn bridge_hexes(map: &MapView) -> Vec<Hex> {
    let cols = map.cols.max(0);
    let rows = map.rows.max(0);
    let mut flags = vec![0u8; (cols as usize) * (rows as usize)];
    for &h in &map.water {
        let (c, r) = hexmap::axial_to_offset(h);
        if c >= 0 && r >= 0 && c < cols && r < rows {
            flags[(r as usize) * (cols as usize) + (c as usize)] |= FLAG_WATER;
        }
    }
    for &h in &map.obstacles {
        let (c, r) = hexmap::axial_to_offset(h);
        if c >= 0 && r >= 0 && c < cols && r < rows {
            flags[(r as usize) * (cols as usize) + (c as usize)] |= FLAG_OBSTACLE;
        }
    }
    bridge_hexes_fast(cols, rows, &flags)
}

/// 地图在世界坐标中的包围盒（用于镜头限制），O(1)。
pub fn map_bounds(map: &MapView) -> (Vec2, Vec2) {
    hexmap::map_bounds(map)
}

/// 合理的地图中心。
pub fn map_center(map: &MapView) -> Vec2 {
    let (min, max) = map_bounds(map);
    (min + max) * 0.5
}

/// 调试：确保海拔常量与规则层一致。
pub fn elev_step_ok() -> bool {
    (ELEV_STEP - 2.6).abs() < 1e-3 && ELEV_MAX >= 5
}

#[cfg(test)]
mod tests {
    use super::*;

    fn demo_map(cols: i32, rows: i32) -> MapView {
        let mut map = MapView { cols, rows, ..default() };
        for row in 0..rows {
            for col in 0..cols {
                let h = hexmap::axial_from_offset(col, row);
                if (col * 7 + row * 13) % 11 == 0 {
                    map.forests.insert(h);
                }
                if (col * 5 + row * 3) % 17 == 0 {
                    map.obstacles.insert(h);
                }
            }
        }
        map.elevations.insert(hexmap::axial_from_offset(4, 4), 2);
        map
    }

    #[test]
    fn adjacent_cells_agree_on_shared_corner_key() {
        let map = demo_map(7, 7);
        let h = hexmap::axial_from_offset(5, 5);
        let n = h.neighbors()[0];
        let a = hexmap::hex_corners(hexmap::axial_to_world(h), HEX_RADIUS);
        let b = hexmap::hex_corners(hexmap::axial_to_world(n), HEX_RADIUS);
        let (pa, pb) = a
            .iter()
            .find_map(|p| b.iter().find(|q| p.distance(**q) < 1e-3).map(|q| (*p, *q)))
            .expect("相邻六边形应有公共顶点");
        assert_eq!(corner_key(pa), corner_key(pb));

        let heights = build_corner_heights(&map);
        let y = heights.get(&corner_key(pa)).copied().unwrap_or(f32::NAN);
        assert!(y.is_finite(), "共享棱高必须是有限值");
    }

    #[test]
    fn custom_terrain_uses_definition_color_and_height() {
        let mut map = MapView { cols: 4, rows: 3, ..default() };
        let h = hexmap::axial_from_offset(1, 1);
        map.terrain.insert(h, "swamp".into());
        let mut defs = BTreeMap::new();
        defs.insert(
            "swamp".to_string(),
            super::super::terrain_style::TerrainDef {
                label: "沼泽".into(),
                color: [40, 60, 50],
                height: 0.2,
                decor: super::super::terrain_style::Decor::Tree,
                base: Some("forest".into()),
            },
        );
        let cache = TerrainCache::build_with_defs(1, &map, &defs);
        let custom = cache.custom[cache.index(h).unwrap()].unwrap();
        assert_eq!(custom.color, [40, 60, 50]);
        assert!((custom.height - 0.2).abs() < 1e-6);
        assert_eq!(custom.decor, super::super::terrain_style::Decor::Tree);
        assert!((cache.center_y[cache.index(h).unwrap()] - 0.2).abs() < 1e-6);
    }

    #[test]
    fn terrain_cache_corner_heights_match_hashmap_exactly() {
        let map = demo_map(13, 13);
        let hash_heights = build_corner_heights(&map);
        let cache = TerrainCache::build(1, &map);
        for row in 0..map.rows {
            for col in 0..map.cols {
                let h = hexmap::axial_from_offset(col, row);
                let corners = hexmap::hex_corners(hexmap::axial_to_world(h), HEX_RADIUS);
                let cached = cache.corner_y_at(h);
                for k in 0..6 {
                    let expected = hash_heights[&corner_key(corners[k])];
                    assert!(
                        (cached[k] - expected).abs() < 1e-5,
                        "col={col} row={row} corner={k}: cached={} expected={}",
                        cached[k],
                        expected
                    );
                }
            }
        }
    }

    #[test]
    fn all_shared_corners_use_same_key() {
        let map = demo_map(13, 13);
        for row in 0..map.rows {
            for col in 0..map.cols {
                let h = hexmap::axial_from_offset(col, row);
                let a = hexmap::hex_corners(hexmap::axial_to_world(h), HEX_RADIUS);
                for n in h.neighbors() {
                    if !hexmap::hex_in_map(n, map.cols, map.rows) {
                        continue;
                    }
                    let b = hexmap::hex_corners(hexmap::axial_to_world(n), HEX_RADIUS);
                    for p in a {
                        if let Some(q) = b.iter().find(|q| p.distance(**q) < 1e-3) {
                            assert_eq!(corner_key(p), corner_key(*q));
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn terrain_and_overlay_meshes_are_built() {
        let map = demo_map(11, 11);
        let style = super::super::buildings::art::Style::load(
            &crate::config::resolve_assets_dir(&None),
        )
        .unwrap();
        let terrain = build_terrain_mesh(&map, &style.terrain);
        assert!(terrain.count_vertices() > 0);
        assert!(terrain.indices().is_some());

        let h = hexmap::axial_from_offset(4, 4);
        let overlay = build_overlay_mesh(&map, &[h], 0.1);
        assert!(overlay.count_vertices() > 0);
        assert!(overlay.indices().is_some());

        let cache = TerrainCache::build(1, &map);
        let cached_ov = cache.build_overlay_mesh(&[h], 0.1);
        assert_eq!(cached_ov.count_vertices(), overlay.count_vertices());
    }
}
