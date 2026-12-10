//! HVM1 mesh decoding, color conversion and near/far LOD generation.
use bevy::{
    asset::RenderAssetUsages,
    prelude::*,
    render::mesh::{Indices, MeshAabb, PrimitiveTopology},
};
use std::{collections::HashMap, path::Path};

/// 与 `convert_vehicles.py` 保持一致：位置量化单位。
pub const POS_SCALE: f32 = 2048.0;

/// 车体/炮塔的三角形预算。美术交付的 HVM 单个载具常有 10~40 万三角形，
/// 在 1600×900 的战术视角里绝大多数只是几个像素，几何处理却要吃掉整帧。
/// 这里在载入时做一次“网格聚类抽稀”（顶点按空间网格合并、退化三角形丢弃），
/// 把每个载具压到 1 万三角形上下，轮廓和涂装仍然保留。
const BODY_TRI_BUDGET: usize = 12_000;
const TURRET_TRI_BUDGET: usize = 4_000;
/// 抽稀网格沿最长轴划分的格数。数值越大保留细节越多、三角形也越多。
const BODY_CELLS_ACROSS: f32 = 42.0;
const TURRET_CELLS_ACROSS: f32 = 56.0;

/// 远景 LOD：单位在屏幕上只有几个像素时，用更粗的网格。
const BODY_FAR_TRI_BUDGET: usize = 3_000;
const TURRET_FAR_TRI_BUDGET: usize = 1_200;
const BODY_FAR_CELLS_ACROSS: f32 = 18.0;
const TURRET_FAR_CELLS_ACROSS: f32 = 24.0;

/// 一个兵种/模型体系对应的运行时网格。
///
/// `*_full` 是原版 HVM 网格；`body/turret` 是近景抽稀版；`*_far` 是远景粗 LOD。
/// 设置面板可在三者之间切换，默认使用 `*_full`。
pub struct VehicleTemplate {
    pub body_full: Mesh,
    pub turret_full: Option<Mesh>,
    pub body: Mesh,
    pub turret: Option<Mesh>,
    pub body_far: Mesh,
    pub turret_far: Option<Mesh>,
    pub turret_pivot: Vec3,
    pub height: f32,
}

/// Load all mesh levels from a model file.
pub fn load_template(path: &Path) -> Result<VehicleTemplate, String> {
    let bytes = std::fs::read(path).map_err(|error| format!("{}：{error}", path.display()))?;
    parse(&bytes).map_err(|error| format!("{}：{error}", path.display()))
}

pub fn parse(bytes: &[u8]) -> Result<VehicleTemplate, String> {
    let (height, turret_pivot, body_full, turret_full) = source_meshes(bytes)?;
    let cached = std::env::var_os("HEXFIELD_GEOMETRY_CACHE")
        .and_then(|dir| cooked::load(&cooked::path(Path::new(&dir), bytes)));
    let [body, turret, body_far, turret_far] =
        cached.unwrap_or_else(|| reduced(&body_full, &turret_full));
    Ok(VehicleTemplate {
        body_full: make_mesh_from_raw(body_full)?,
        turret_full: make_optional_mesh(turret_full)?,
        body: make_mesh_from_raw(body)?,
        turret: make_optional_mesh(turret)?,
        body_far: make_mesh_from_raw(body_far)?,
        turret_far: make_optional_mesh(turret_far)?,
        turret_pivot,
        height,
    })
}

fn source_meshes(bytes: &[u8]) -> Result<(f32, Vec3, RawMesh, RawMesh), String> {
    let mut r = Reader { bytes, at: 0 };
    if r.take(4)? != b"HVM1" {
        return Err("bad magic".into());
    }
    let version = r.u32()?;
    if version != 2 {
        return Err(format!("unsupported version {version}"));
    }
    let height = r.f32()?;
    let turret_pivot = Vec3::new(r.f32()?, r.f32()?, r.f32()?);
    let body_full = r.mesh()?;
    let turret_full = r.mesh()?;

    Ok((height, turret_pivot, body_full, turret_full))
}

fn reduced(body_full: &RawMesh, turret_full: &RawMesh) -> [RawMesh; 4] {
    let mut body = body_full.clone();
    let mut body_far = body_full.clone();
    body.optimize(BODY_TRI_BUDGET, BODY_CELLS_ACROSS);
    body_far.optimize(BODY_FAR_TRI_BUDGET, BODY_FAR_CELLS_ACROSS);

    let mut turret = turret_full.clone();
    let mut turret_far = turret_full.clone();
    turret.optimize(TURRET_TRI_BUDGET, TURRET_CELLS_ACROSS);
    turret_far.optimize(TURRET_FAR_TRI_BUDGET, TURRET_FAR_CELLS_ACROSS);

    [body, turret, body_far, turret_far]
}

mod cooked;
pub use cooked::prepare;

fn make_mesh_from_raw(raw: RawMesh) -> Result<Mesh, String> {
    let (pos, nor, col, idx) = raw.into_parts();
    make_mesh(pos, nor, col, idx)
}

fn make_optional_mesh(raw: RawMesh) -> Result<Option<Mesh>, String> {
    let (pos, nor, col, idx) = raw.into_parts();
    if idx.is_empty() {
        Ok(None)
    } else {
        Ok(Some(make_mesh(pos, nor, col, idx)?))
    }
}

#[derive(Clone)]
struct RawMesh {
    positions: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    colors: Vec<[f32; 4]>,
    indices: Vec<u32>,
}

impl RawMesh {
    fn into_parts(self) -> (Vec<[f32; 3]>, Vec<[f32; 3]>, Vec<[f32; 4]>, Vec<u32>) {
        (self.positions, self.normals, self.colors, self.indices)
    }

    /// 三角形数超过 `budget` 时，用固定空间网格做一次顶点聚类抽稀。
    ///
    /// 每个格子里的顶点合并成一个代表点（位置/法线/颜色取平均），三个顶点
    /// 落入同一格或相邻同格的退化三角形直接丢弃。对于 Blender 导出的高密度
    /// 曲面，这一步能去掉 80%~95% 的三角形，而宏观轮廓基本不变。
    fn optimize(&mut self, budget: usize, cells_across: f32) {
        if self.indices.len() / 3 <= budget || self.positions.is_empty() {
            return;
        }
        let reduced = self.cluster(cells_across);
        if reduced.indices.len() >= 3 && reduced.indices.len() < self.indices.len() {
            *self = reduced;
        }
    }

    fn cluster(&self, cells_across: f32) -> RawMesh {
        let mut min = Vec3::splat(f32::INFINITY);
        let mut max = Vec3::splat(f32::NEG_INFINITY);
        for p in &self.positions {
            let p = Vec3::from_array(*p);
            min = min.min(p);
            max = max.max(p);
        }
        let extent = (max - min).max_element().max(1e-4);
        let cell = (extent / cells_across.max(1.0)).max(1e-5);
        let inv_cell = 1.0 / cell;

        // 原始顶点 -> 聚类编号；同时累加每个聚类的代表属性。
        let mut cell_map: HashMap<[i32; 3], u32> = HashMap::new();
        let mut accum: Vec<ClusterAccum> = Vec::new();
        let mut vertex_cluster = vec![0u32; self.positions.len()];
        for (i, p) in self.positions.iter().enumerate() {
            let key = [
                ((p[0] - min.x) * inv_cell).floor() as i32,
                ((p[1] - min.y) * inv_cell).floor() as i32,
                ((p[2] - min.z) * inv_cell).floor() as i32,
            ];
            let idx = *cell_map.entry(key).or_insert_with(|| {
                accum.push(ClusterAccum::default());
                (accum.len() - 1) as u32
            });
            vertex_cluster[i] = idx;
            let acc = &mut accum[idx as usize];
            acc.position += Vec3::from_array(*p);
            acc.normal += Vec3::from_array(self.normals[i]);
            for c in 0..4 {
                acc.color[c] += self.colors[i][c];
            }
            acc.count += 1;
        }

        let mut remap = vec![u32::MAX; accum.len()];
        let mut positions = Vec::with_capacity(accum.len());
        let mut normals = Vec::with_capacity(accum.len());
        let mut colors = Vec::with_capacity(accum.len());
        let mut indices = Vec::with_capacity(self.indices.len());
        for tri in self.indices.chunks_exact(3) {
            let mut out = [0u32; 3];
            let mut degenerate = false;
            for k in 0..3 {
                let cluster = vertex_cluster[tri[k] as usize];
                if k > 0 && cluster == out[k - 1] {
                    degenerate = true;
                    break;
                }
                // 环回顶点（第三个与第一个相同）同样退化。
                if k == 2 && cluster == out[0] {
                    degenerate = true;
                    break;
                }
                if remap[cluster as usize] == u32::MAX {
                    let acc = &accum[cluster as usize];
                    let n = acc.count.max(1) as f32;
                    remap[cluster as usize] = positions.len() as u32;
                    positions.push((acc.position / n).to_array());
                    let normal = acc.normal.normalize_or_zero();
                    normals.push(normal.to_array());
                    colors.push([
                        acc.color[0] / n,
                        acc.color[1] / n,
                        acc.color[2] / n,
                        acc.color[3] / n,
                    ]);
                }
                out[k] = remap[cluster as usize];
            }
            if !degenerate {
                indices.extend_from_slice(&out);
            }
        }
        RawMesh {
            positions,
            normals,
            colors,
            indices,
        }
    }
}

#[derive(Default)]
struct ClusterAccum {
    position: Vec3,
    normal: Vec3,
    color: [f32; 4],
    count: u32,
}

pub(crate) fn make_mesh(
    positions: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    colors: Vec<[f32; 4]>,
    indices: Vec<u32>,
) -> Result<Mesh, String> {
    if positions.is_empty() || indices.is_empty() {
        return Err("empty mesh".into());
    }
    let vertex_count = positions.len() as u32;
    if let Some(bad) = indices.iter().find(|&&i| i >= vertex_count) {
        return Err(format!(
            "index {bad} out of range ({vertex_count} vertices)"
        ));
    }
    let mut mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    );
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
    mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals);
    mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, colors);
    mesh.insert_indices(Indices::U32(indices));
    mesh.compute_aabb();
    Ok(mesh)
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, len: usize) -> Result<&'a [u8], String> {
        let end = self
            .at
            .checked_add(len)
            .ok_or_else(|| "offset overflow".to_string())?;
        let slice = self
            .bytes
            .get(self.at..end)
            .ok_or_else(|| "unexpected end of file".to_string())?;
        self.at = end;
        Ok(slice)
    }

    fn u32(&mut self) -> Result<u32, String> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }

    fn f32(&mut self) -> Result<f32, String> {
        Ok(f32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }

    fn i16(&mut self) -> Result<i16, String> {
        Ok(i16::from_le_bytes(self.take(2)?.try_into().unwrap()))
    }

    fn i8(&mut self) -> Result<i8, String> {
        Ok(i8::from_le_bytes(self.take(1)?.try_into().unwrap()))
    }

    fn mesh(&mut self) -> Result<RawMesh, String> {
        let vertex_count = self.u32()? as usize;
        let index_count = self.u32()? as usize;
        // Sanity limit: a delivered vehicle should be far below this, while it
        // prevents a corrupt header from trying to allocate gigabytes.
        if vertex_count > 4_000_000 || index_count > 12_000_000 {
            return Err(format!(
                "implausible counts: {vertex_count} vertices, {index_count} indices"
            ));
        }
        let mut positions = Vec::with_capacity(vertex_count);
        let mut normals = Vec::with_capacity(vertex_count);
        let mut colors = Vec::with_capacity(vertex_count);
        let light = Vec3::new(0.45, 0.78, 0.34).normalize();
        for _ in 0..vertex_count {
            let position = Vec3::new(
                self.i16()? as f32 / POS_SCALE,
                self.i16()? as f32 / POS_SCALE,
                self.i16()? as f32 / POS_SCALE,
            );
            let normal = Vec3::new(
                self.i8()? as f32 / 127.0,
                self.i8()? as f32 / 127.0,
                self.i8()? as f32 / 127.0,
            )
            .normalize_or_zero();
            let normal = if normal.length_squared() < 1e-6 {
                Vec3::Y
            } else {
                normal
            };
            let color = self.take(3)?;
            // 与 MeshBuilder 相同的固定方向光 + 环境项，让静态网格在没有
            // 真实光照的 unlit 材质下仍然有体积感。
            let shade = 0.78 + 0.45 * normal.dot(light).max(0.0);
            let linear = Color::srgb_u8(color[0], color[1], color[2]).to_linear();
            let mut rgba = linear.to_f32_array();
            rgba[0] = (rgba[0] * shade).min(1.0);
            rgba[1] = (rgba[1] * shade).min(1.0);
            rgba[2] = (rgba[2] * shade).min(1.0);
            positions.push(position.to_array());
            normals.push(normal.to_array());
            colors.push(rgba);
        }
        let mut indices = Vec::with_capacity(index_count);
        for _ in 0..index_count {
            indices.push(self.u32()?);
        }
        Ok(RawMesh {
            positions,
            normals,
            colors,
            indices,
        })
    }
}
