//! 建筑按地块生成独立体量与院落，墙面和屋顶共用一个纹理数组。
//!
//! 建筑外观键为字符串（MapView.building_types），纹理绑定来自
//! assets/style.json；未标注的格默认 "residential"。
//! 运行时所有建筑纹理合入单张 `Texture2dArray` 扩展材质，同一空间区块内
//! 全部建筑（含所有类型/墙面/屋顶变体）合并为 1 个索引化网格、1 次绘制调用。
use super::terrain::{TerrainCache, ELEV_STEP, H_BUILDING, MAP_CHUNK};
use crate::hexmap;
use crate::material::{
    repeating_texture_array, BuildingArrayExt, BuildingArrayMaterial, LayeredSurface,
};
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

/// The four corners remain within the hex; the same dimensions determine
/// coping, facade and ambient occlusion. Reserve the roof centre for units.
pub(super) fn footprint(h: Hex) -> Vec2 {
    let j = super::terrain::hash2(h.q + 7, h.r + 9);
    Vec2::new(3.52 + 0.72 * j, 2.52 + 0.68 * (1. - j))
}

fn block(surface: &mut LayeredSurface, h: Hex, cache: &TerrainCache, layers: [u32; 4]) {
    let center = hexmap::axial_to_world(h);
    let size = footprint(h);
    let k = (super::terrain::hash2(h.q + 103, h.r + 31) * 4.) as usize;
    let wall = layers[k % 2];
    let roof = layers[2 + k / 2];
    let top = cache.roof_y_at(h).unwrap();
    let base = cache.tile_center_y(h);
    let floor = cache.corner_y_at(h).into_iter().fold(base, f32::min) - 0.06;
    let point = |x: f32, z: f32, y: f32| Vec3::new(center.x + x * size.x, y, center.y + z * size.y);
    let corners = [
        point(-1., -1., top),
        point(1., -1., top),
        point(1., 1., top),
        point(-1., 1., top),
    ];
    let height = (top - floor) / (top - base).max(0.1);
    for i in 0..4 {
        let a = corners[i];
        let b = corners[(i + 1) % 4];
        surface.wall_quad(
            [a.with_y(floor), a, b, b.with_y(floor)],
            [Vec2::Y * height, Vec2::ZERO, Vec2::X, Vec2::new(1., height)],
            wall,
        );
    }
    surface.wall_quad(
        [corners[0], corners[3], corners[2], corners[1]],
        [Vec2::ZERO, Vec2::Y, Vec2::ONE, Vec2::X],
        roof,
    );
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

    let default_layers = assets
        .building_layers
        .get(DEFAULT_KIND)
        .copied()
        .unwrap_or([0, 0, 0, 0]);

    let mut chunks: HashMap<(i32, i32), LayeredSurface> = HashMap::new();

    for &h in &map.buildings {
        if !cache.contains(h) {
            continue;
        }
        let layers = assets
            .building_layers
            .get(building_kind_str(map, h))
            .copied()
            .unwrap_or(default_layers);
        let (col, row) = hexmap::axial_to_offset(h);
        let surface = chunks
            .entry((col / MAP_CHUNK, row / MAP_CHUNK))
            .or_default();
        block(surface, h, cache, layers);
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
    fn lots_fit_hex_and_keep_roof_plane() {
        let mut map = MapView {
            cols: 18,
            rows: 10,
            ..default()
        };
        for c in 0..18 {
            add_building(&mut map, c, 2);
        }
        map.elevations.insert(hexmap::offset_to_axial(8, 2), 1);
        let cache = TerrainCache::build(1, &map);
        for &h in &map.buildings {
            let mut surface = LayeredSurface::default();
            block(&mut surface, h, &cache, [0, 1, 2, 3]);
            let mesh = surface.build_render_only();
            let positions = mesh
                .attribute(Mesh::ATTRIBUTE_POSITION)
                .unwrap()
                .as_float3()
                .unwrap();
            assert_eq!(positions.len(), 20);
            for &[x, y, z] in &positions[16..] {
                assert_eq!(hexmap::world_to_axial(x, z), h);
                assert_eq!(y, roof_y(&map, h));
            }
        }
    }
}
