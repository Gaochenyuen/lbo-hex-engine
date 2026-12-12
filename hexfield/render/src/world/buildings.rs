//! 连片建筑共用平面屋顶纹理，只为露在外面的边生成墙面。
//!
//! 建筑外观键为字符串（MapView.building_types），纹理绑定来自
//! assets/style.json；未标注的格默认 "residential"。
//! 运行时所有建筑纹理合入单张 `Texture2dArray` 扩展材质，同一空间区块内
//! 全部建筑（含所有类型/墙面/屋顶变体）合并为 1 个索引化网格、1 次绘制调用。
use super::terrain::{TerrainCache, ELEV_STEP, H_BUILDING, MAP_CHUNK};
use crate::hexmap::{self, HEX_RADIUS};
use crate::material::{
    repeating_texture_array, BuildingArrayExt, BuildingArrayMaterial, LayeredSurface,
};
#[cfg(test)]
use super::terrain::{build_corner_heights, corner_key};
#[cfg(test)]
use crate::material::Surface;
use crate::view::{Hex, MapView, ELEV_MAX, ELEV_MIN};
use bevy::pbr::ExtendedMaterial;
use bevy::prelude::*;
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

pub(super) use super::building_style as art;

/// 默认建筑外观键。
pub const DEFAULT_KIND: &str = "residential";

/// 构建白天与黑夜（含无阴影快速解析版）纹理数组材质，及 `kind → [wall_a, wall_b, roof_a, roof_b]` 层号表。
pub(super) fn array_materials(
    world: &mut World,
    root: &std::path::Path,
    style: &art::Style,
) -> (
    Handle<BuildingArrayMaterial>,
    Handle<BuildingArrayMaterial>,
    Handle<BuildingArrayMaterial>,
    Handle<BuildingArrayMaterial>,
    BTreeMap<String, [u32; 4]>,
) {
    world.init_resource::<Assets<Image>>();
    world.init_resource::<Assets<BuildingArrayMaterial>>();
    let mut paths: Vec<PathBuf> = Vec::with_capacity(style.buildings.len() * 4);
    let mut layers: BTreeMap<String, [u32; 4]> = BTreeMap::new();
    for (kind, rel_paths) in &style.buildings {
        let mut idx = [0u32; 4];
        for (slot, rel) in rel_paths.iter().enumerate() {
            idx[slot] = paths.len() as u32;
            paths.push(root.join(rel));
        }
        layers.insert(kind.clone(), idx);
    }
    let array_image = world
        .resource_mut::<Assets<Image>>()
        .add(repeating_texture_array(&paths));
    let mut mats = world.resource_mut::<Assets<BuildingArrayMaterial>>();
    // 白天建筑材质：保持与原渲染规则逐值一致（night_params = ZERO）。
    let day = mats.add(ExtendedMaterial {
        base: StandardMaterial {
            base_color: Color::WHITE,
            perceptual_roughness: 0.92,
            ..default()
        },
        extension: BuildingArrayExt {
            textures: array_image.clone(),
            night_params: Vec4::ZERO,
        },
    });
    // 白天无阴影快速解析光照材质（unlit=true 跳过通用 PBR，z=1.0 启用内置双方向光漫反射）。
    let day_fast = mats.add(ExtendedMaterial {
        base: StandardMaterial {
            base_color: Color::WHITE,
            unlit: true,
            ..default()
        },
        extension: BuildingArrayExt {
            textures: array_image.clone(),
            night_params: Vec4::new(0.0, 0.0, 1.0, 0.0),
        },
    });
    // 黑夜建筑材质：冷月光反射略降粗糙度以勾勒屋顶与立面轮廓，并启用外墙稀疏暖色窗灯。
    let night = mats.add(ExtendedMaterial {
        base: StandardMaterial {
            base_color: Color::srgb(0.88, 0.94, 1.0),
            perceptual_roughness: 0.84,
            reflectance: 0.35,
            ..default()
        },
        extension: BuildingArrayExt {
            textures: array_image.clone(),
            night_params: Vec4::new(1.0, 0.95, 0.0, 0.0),
        },
    });
    // 黑夜无阴影快速解析光照材质（保留完整冷月光 + 稀疏暖色窗灯，跳过通用 PBR）。
    let night_fast = mats.add(ExtendedMaterial {
        base: StandardMaterial {
            base_color: Color::srgb(0.88, 0.94, 1.0),
            unlit: true,
            ..default()
        },
        extension: BuildingArrayExt {
            textures: array_image,
            night_params: Vec4::new(1.0, 0.95, 1.0, 0.0),
        },
    });
    (day, day_fast, night, night_fast, layers)
}

/// 各类建筑的屋顶高度（米）。未知键按默认居民楼处理。
#[inline]
pub(super) fn height(kind: &str) -> f32 {
    match kind {
        "residential" => 4.6,
        "hospital" => 4.0,
        "school" => 3.2,
        "government" => 4.4,
        "mall" => 3.8,
        "warehouse" => 2.8,
        _ => 4.6,
    }
}

/// 格子的建筑外观键（借用，无堆分配；缺省 "residential"）。
#[inline]
pub fn building_kind_str(map: &MapView, h: Hex) -> &str {
    map.building_types
        .get(&h)
        .map(String::as_str)
        .unwrap_or(DEFAULT_KIND)
}

/// 格子的建筑外观键（缺省 "residential"）。
pub fn building_kind(map: &MapView, h: Hex) -> String {
    building_kind_str(map, h).to_owned()
}

#[inline]
pub fn roof_y(map: &MapView, h: Hex) -> f32 {
    let kind = building_kind_str(map, h);
    map.elevation_at(h) as f32 * ELEV_STEP + H_BUILDING + height(kind)
}

/// 斜视时屋顶可投影到后方格子。从高处向下检查可能的屋顶平面（无缓存版本）。
pub fn pick_roof(map: &MapView, origin: Vec3, dir: Vec3, ground_y: f32) -> Option<Hex> {
    if map.buildings.is_empty() || dir.y >= 0.0 {
        return None;
    }
    // 候选屋顶平面 = 地图上实际出现过的屋顶高度（去重、从高到低）；
    // 高度种类很少（≤ 8海拔 × 6建筑类型 = 48），先轻量去重再排序，避免大表排序。
    let mut planes: Vec<f32> = Vec::with_capacity(16);
    for &h in &map.buildings {
        let y = roof_y(map, h);
        if y > ground_y && !planes.contains(&y) {
            planes.push(y);
        }
    }
    planes.sort_by(|a, b| b.partial_cmp(a).unwrap_or(std::cmp::Ordering::Equal));
    let mut best = None;
    for y in planes {
        if y <= ground_y {
            break;
        }
        if let Some(p) = hexmap::ray_plane_y(origin, dir, y) {
            let h = hexmap::world_to_axial(p.x, p.z);
            if map.buildings.contains(&h) && roof_y(map, h) == y {
                best = Some(h);
                break;
            }
        }
    }
    let _ = (ELEV_MIN, ELEV_MAX);
    best
}

/// 使用预计算 [`TerrainCache`] 的 O(平面数) 屋顶拾取（零分配、零 BTree 查询）。
pub fn pick_roof_cached(
    cache: &TerrainCache,
    origin: Vec3,
    dir: Vec3,
    ground_y: f32,
) -> Option<Hex> {
    if cache.roof_planes.is_empty() || dir.y >= 0.0 {
        return None;
    }
    // roof_planes 已按从高到低排序去重；首个命中即最高可见屋顶。
    for &y in &cache.roof_planes {
        if y <= ground_y {
            break;
        }
        if let Some(p) = hexmap::ray_plane_y(origin, dir, y) {
            let h = hexmap::world_to_axial(p.x, p.z);
            if let Some(ry) = cache.roof_y_at(h) {
                if ry == y {
                    return Some(h);
                }
            }
        }
    }
    None
}

/// 从候选格中取出一片六邻接、同类型的区域。剩余格可继续用于枚举其他建筑。
fn take_building_region(
    remaining: &mut std::collections::BTreeSet<Hex>,
    types: &BTreeMap<Hex, String>,
    start: Hex,
) -> Vec<Hex> {
    if !remaining.remove(&start) {
        return Vec::new();
    }
    let kind = types.get(&start).map(String::as_str).unwrap_or(DEFAULT_KIND);
    let mut cells = vec![start];
    let mut i = 0;
    while i < cells.len() {
        for neighbor in cells[i].neighbors() {
            if remaining.contains(&neighbor) {
                let nkind = types
                    .get(&neighbor)
                    .map(String::as_str)
                    .unwrap_or(DEFAULT_KIND);
                if nkind == kind {
                    remaining.remove(&neighbor);
                    cells.push(neighbor);
                }
            }
        }
        i += 1;
    }
    cells
}

#[cfg(test)]
type Batch = (i32, i32, String, usize);

#[cfg(test)]
fn surfaces(map: &MapView) -> BTreeMap<Batch, Surface> {
    let mut remaining = map.buildings.clone();
    remaining.retain(|h| hexmap::hex_in_map(*h, map.cols, map.rows));
    let mut batches: BTreeMap<Batch, Surface> = BTreeMap::new();
    if remaining.is_empty() {
        return batches;
    }
    let ground = build_corner_heights(map);
    while let Some(&anchor) = remaining.first() {
        let kind = building_kind(map, anchor);
        let noise = super::terrain::hash2(anchor.q, anchor.r);
        let style = (noise * 4.0) as usize;
        for h in take_building_region(&mut remaining, &map.building_types, anchor) {
            let (col, row) = hexmap::axial_to_offset(h);
            let batch = |template| (col / MAP_CHUNK, row / MAP_CHUNK, kind.clone(), template);
            let center = hexmap::axial_to_world(h);
            let corners = hexmap::hex_corners(center, HEX_RADIUS);
            let top = roof_y(map, h);
            let at = |p: Vec2, y| Vec3::new(p.x, y, p.y);
            let roof_uv = |p: Vec2| p / Vec2::new(12.0, 6.0);
            for i in 0..6 {
                let a = corners[i];
                let b = corners[(i + 1) % 6];
                batches.entry(batch(2 + style / 2)).or_default().triangle(
                    [at(center, top), at(b, top), at(a, top)],
                    [roof_uv(center), roof_uv(b), roof_uv(a)],
                );
                let n = h.neighbors()[5 - i];
                let (base_a, base_b) = if map.buildings.contains(&n) {
                    let next = roof_y(map, n);
                    if next >= top {
                        continue;
                    }
                    (next, next)
                } else {
                    (
                        ground[&corner_key(a)].min(top),
                        ground[&corner_key(b)].min(top),
                    )
                };
                let wall = batches.entry(batch(style % 2)).or_default();
                let lo_a = at(a, base_a);
                let lo_b = at(b, base_b);
                let hi_a = at(a, top);
                let hi_b = at(b, top);
                let height = height(&kind);
                let uv_a = Vec2::new(0.0, (top - base_a) / height);
                let uv_b = Vec2::new(1.0, (top - base_b) / height);
                wall.triangle([lo_a, hi_a, hi_b], [uv_a, Vec2::ZERO, Vec2::X]);
                wall.triangle([lo_a, hi_b, lo_b], [uv_a, Vec2::X, uv_b]);
            }
        }
    }
    batches
}

/// 按空间区块生成索引化纹理数组建筑网格：每区块仅 1 个实体、1 次绘制调用。
pub(super) fn spawn(
    commands: &mut Commands,
    parent: Entity,
    map: &MapView,
    cache: &TerrainCache,
    shadows: bool,
    assets: &super::assets::WorldAssets,
    meshes: &mut Assets<Mesh>,
) {
    if map.buildings.is_empty() {
        return;
    }
    let mut remaining = map.buildings.clone();
    remaining.retain(|h| hexmap::hex_in_map(*h, map.cols, map.rows));
    if remaining.is_empty() {
        return;
    }
    let default_layers = assets
        .building_layers
        .get(DEFAULT_KIND)
        .copied()
        .unwrap_or([0, 0, 0, 0]);

    let mut chunks: HashMap<(i32, i32), LayeredSurface> = HashMap::new();

    while let Some(&anchor) = remaining.first() {
        let kind = building_kind(map, anchor);
        let layer_set = assets
            .building_layers
            .get(&kind)
            .copied()
            .unwrap_or(default_layers);
        let wall_h = height(&kind);
        // 以区域的固定锚点选模板，重绘和读档后保持一致。
        let noise = super::terrain::hash2(anchor.q, anchor.r);
        let style = (noise * 4.0) as usize;
        let wall_layer = layer_set[style % 2];
        let roof_layer = layer_set[2 + style / 2];

        for h in take_building_region(&mut remaining, &map.building_types, anchor) {
            let (col, row) = hexmap::axial_to_offset(h);
            let chunk_key = (col / MAP_CHUNK, row / MAP_CHUNK);
            let surface = chunks.entry(chunk_key).or_default();

            let center = hexmap::axial_to_world(h);
            let corners = hexmap::hex_corners(center, HEX_RADIUS);
            let top = cache.roof_y_at(h).unwrap_or_else(|| roof_y(map, h));
            let corner_ys = cache.corner_y_at(h);

            // 屋顶：6 顶点 4 三角形（相比 18 顶点 6 三角形减少 67% 顶点、33% 面数）。
            surface.hex_roof(corners, top, roof_layer);

            let neighbors = h.neighbors();
            for i in 0..6 {
                let j = (i + 1) % 6;
                let a = corners[i];
                let b = corners[j];
                let n = neighbors[5 - i];
                let (base_a, base_b) = if let Some(next) = cache.roof_y_at(n) {
                    if next >= top {
                        continue;
                    }
                    (next, next)
                } else {
                    (corner_ys[i].min(top), corner_ys[j].min(top))
                };
                let lo_a = Vec3::new(a.x, base_a, a.y);
                let lo_b = Vec3::new(b.x, base_b, b.y);
                let hi_a = Vec3::new(a.x, top, a.y);
                let hi_b = Vec3::new(b.x, top, b.y);
                let uv_a = Vec2::new(0.0, (top - base_a) / wall_h);
                let uv_b = Vec2::new(1.0, (top - base_b) / wall_h);
                surface.wall_quad(
                    [lo_a, hi_a, hi_b, lo_b],
                    [uv_a, Vec2::ZERO, Vec2::X, uv_b],
                    wall_layer,
                );
            }
        }
    }

    let material = match (map.night, shadows) {
        (true, false) => assets.building_array_material_night_fast.clone(),
        (true, true) => assets.building_array_material_night.clone(),
        (false, false) => assets.building_array_material_fast.clone(),
        (false, true) => assets.building_array_material.clone(),
    };
    for ((chunk_col, chunk_row), surface) in chunks {
        if surface.is_empty() {
            continue;
        }
        commands.spawn((
            Name::new(format!("buildings-{chunk_col}-{chunk_row}")),
            Mesh3d(meshes.add(surface.build_render_only())),
            MeshMaterial3d(material.clone()),
            Transform::default(),
            ChildOf(parent),
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn add_building(map: &mut MapView, col: i32, row: i32) {
        map.buildings.insert(hexmap::offset_to_axial(col, row));
    }

    #[test]
    fn connected_roofs_share_uvs_and_only_exposed_walls_are_drawn() {
        let mut map = MapView { cols: 18, rows: 10, ..default() };
        // 跨网格批次的两格建筑，公共边上应没有墙。
        add_building(&mut map, 7, 2);
        add_building(&mut map, 8, 2);
        let mesh = surfaces(&map);
        let triangles = |mesh: &BTreeMap<Batch, Surface>, roof: bool| {
            mesh.iter()
                .filter(|((_, _, _, v), _)| (*v >= 2) == roof)
                .map(|(_, s)| s.positions.len() / 3)
                .sum::<usize>()
        };
        assert_eq!(triangles(&mesh, false), 10 * 2);
        assert_eq!(triangles(&mesh, true), 2 * 6);
        for ((_, _, _, v), surface) in &mesh {
            if *v >= 2 {
                for ((p, n), uv) in surface
                    .positions
                    .iter()
                    .zip(&surface.normals)
                    .zip(&surface.uvs)
                {
                    assert!(n.y > 0.99);
                    assert_eq!(*uv, Vec2::new(p.x / 12.0, p.z / 6.0));
                }
            }
        }
        map.elevations.insert(hexmap::offset_to_axial(8, 2), 1);
        assert_eq!(triangles(&surfaces(&map), false), 11 * 2);
    }
}
