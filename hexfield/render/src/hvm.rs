//! HVM1 mesh decoding and color conversion (no runtime decimation).
use bevy::{
    asset::RenderAssetUsages,
    prelude::*,
    render::mesh::{Indices, MeshAabb, PrimitiveTopology},
};
use std::path::{Path, PathBuf};

/// 与 `convert_vehicle_hvm.py` 保持一致：位置量化单位。
pub const POS_SCALE: f32 = 2048.0;

/// 一个兵种/模型体系对应的运行时网格。
///
/// `*_full` 是原版 HVM 完整网格；若同目录 `simplified/` 下存在手工删减细节的简化版 HVM，
/// 则 `body/turret` 使用简化版完整网格（`uses_simplified = true`）；否则直接使用原版完整网格，
/// 不再执行任何运行期顶点聚类抽稀。
pub struct VehicleTemplate {
    pub body_full: Mesh,
    pub turret_full: Option<Mesh>,
    pub body: Mesh,
    pub turret: Option<Mesh>,
    pub turret_pivot: Vec3,
    pub height: f32,
    /// 是否加载了 `simplified/` 目录下的删细节完整简化模型。
    pub uses_simplified: bool,
}

/// 若同级 `simplified/` 子目录中存在同名简化 HVM，返回其路径。
pub fn simplified_sibling(path: &Path) -> Option<PathBuf> {
    let dir = path.parent()?;
    let file_name = path.file_name()?;
    let candidate = dir.join("simplified").join(file_name);
    candidate.is_file().then_some(candidate)
}

/// Load full and optional simplified meshes from a model file without decimation.
pub fn load_template(path: &Path) -> Result<VehicleTemplate, String> {
    let bytes = std::fs::read(path).map_err(|error| format!("{}：{error}", path.display()))?;
    if let Some(simple_path) = simplified_sibling(path) {
        match std::fs::read(&simple_path)
            .map_err(|error| format!("{}：{error}", simple_path.display()))
            .and_then(|simple_bytes| parse_with_simplified(&bytes, &simple_bytes))
        {
            Ok(template) => return Ok(template),
            Err(error) => {
                warn!(
                    "简化模型不可用 {}（沿用原版完整网格）：{error}",
                    simple_path.display()
                );
            }
        }
    }
    parse(&bytes).map_err(|error| format!("{}：{error}", path.display()))
}

/// Parse original HVM bytes alongside a detail-reduced simplified HVM.
pub fn parse_with_simplified(
    full_bytes: &[u8],
    simplified_bytes: &[u8],
) -> Result<VehicleTemplate, String> {
    let (height, turret_pivot, body_full, turret_full) = source_meshes(full_bytes)?;
    let (_, _, body_simple, turret_simple) = source_meshes(simplified_bytes)?;
    Ok(VehicleTemplate {
        body_full: make_mesh_from_raw(body_full)?,
        turret_full: make_optional_mesh(turret_full)?,
        body: make_mesh_from_raw(body_simple)?,
        turret: make_optional_mesh(turret_simple)?,
        turret_pivot,
        height,
        uses_simplified: true,
    })
}

/// Parse HVM bytes directly as complete meshes (no decimation).
pub fn parse(bytes: &[u8]) -> Result<VehicleTemplate, String> {
    let (height, turret_pivot, body_full, turret_full) = source_meshes(bytes)?;
    Ok(VehicleTemplate {
        body_full: make_mesh_from_raw(body_full.clone())?,
        turret_full: make_optional_mesh(turret_full.clone())?,
        body: make_mesh_from_raw(body_full)?,
        turret: make_optional_mesh(turret_full)?,
        turret_pivot,
        height,
        uses_simplified: false,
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
