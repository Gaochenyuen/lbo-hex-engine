//! Indexed Blender figures, baked in metres (+X forward, +Y up).
use super::MeshBuilder;
use super::ModelFaction;
use bevy::prelude::*;
use std::{collections::HashMap, path::Path};

/// 启动时一次性预解码为线性颜色与归一化法线，避免运行时每次拼装步兵班做数十万次 `powf`/`sqrt`。
struct FigureMesh {
    muzzle: Vec3,
    positions: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    colors: Vec<[f32; 4]>,
    indices: Vec<u32>,
}

pub struct FigureLibrary(HashMap<String, FigureMesh>);

impl FigureLibrary {
    pub fn load(root: &Path) -> Self {
        let path = root.join("models/infantry/figures.meshpack");
        let data = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        Self::decode(&data).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
    }

    fn decode(bytes: &[u8]) -> Result<Self, &'static str> {
        let mut data = bytes.strip_prefix(b"FIG1").ok_or("expected FIG1")?;
        // 256 项 sRGB u8 → linear f32 查找表，避免启动解码与运行期逐顶点调用 powf。
        let mut srgb_lut = [0.0f32; 256];
        for (i, slot) in srgb_lut.iter_mut().enumerate() {
            *slot = Color::srgb_u8(i as u8, 0, 0).to_linear().red;
        }
        let mut figures = HashMap::new();
        while !data.is_empty() {
            let header = data.get(..52).ok_or("truncated figure header")?;
            let name = std::str::from_utf8(&header[..32])
                .map_err(|_| "invalid figure name")?
                .trim_end_matches('\0');
            let word = |i: usize| header[i..i + 4].try_into().unwrap();
            let count = |i| u32::from_le_bytes(word(i)) as usize;
            let v_count = count(32);
            let i_count = count(36);
            let vertex_bytes = v_count.checked_mul(12).ok_or("vertex count overflow")?;
            let index_bytes = i_count.checked_mul(2).ok_or("index count overflow")?;
            data = &data[52..];
            let (vertices, rest) = data
                .split_at_checked(vertex_bytes)
                .ok_or("truncated vertices")?;
            let (indices_raw, rest) = rest
                .split_at_checked(index_bytes)
                .ok_or("truncated indices")?;
            let mut positions = Vec::with_capacity(v_count);
            let mut normals = Vec::with_capacity(v_count);
            let mut colors = Vec::with_capacity(v_count);
            for v in vertices.chunks_exact(12) {
                let x = f32::from(i16::from_le_bytes([v[0], v[1]])) / 4096.0;
                let y = f32::from(i16::from_le_bytes([v[2], v[3]])) / 4096.0;
                let z = f32::from(i16::from_le_bytes([v[4], v[5]])) / 4096.0;
                positions.push([x, y, z]);
                let n = Vec3::new(v[6] as i8 as f32, v[7] as i8 as f32, v[8] as i8 as f32)
                    .normalize_or_zero();
                normals.push(n.to_array());
                colors.push([
                    srgb_lut[v[9] as usize],
                    srgb_lut[v[10] as usize],
                    srgb_lut[v[11] as usize],
                    1.0,
                ]);
            }
            let mut indices = Vec::with_capacity(i_count);
            for i in indices_raw.chunks_exact(2) {
                indices.push(u16::from_le_bytes([i[0], i[1]]) as u32);
            }
            let f = |i| f32::from_le_bytes(word(i));
            let mesh = FigureMesh {
                muzzle: Vec3::new(f(40), f(44), f(48)),
                positions,
                normals,
                colors,
                indices,
            };
            if figures.insert(name.to_owned(), mesh).is_some() {
                return Err("duplicate figure name");
            }
            data = rest;
        }
        Ok(Self(figures))
    }

    pub(super) fn append(
        &self,
        mb: &mut MeshBuilder,
        faction: ModelFaction,
        coarse: bool,
        pose: &str,
        weapon: &str,
        base: Vec3,
        yaw: f32,
    ) -> Vec3 {
        let side = if faction == ModelFaction::Us {
            "us"
        } else {
            "ru"
        };
        let lod = if coarse { "lod_" } else { "" };
        let mesh = &self.0[format!("{lod}{side}_{pose}_{weapon}").as_str()];
        mb.append_predecoded_y_rotated(
            &mesh.positions,
            &mesh.normals,
            &mesh.colors,
            &mesh.indices,
            base,
            yaw,
        );
        let (sin, cos) = yaw.sin_cos();
        let m = mesh.muzzle;
        base + Vec3::new(m.x * cos + m.z * sin, m.y, -m.x * sin + m.z * cos)
    }
}
#[cfg(test)]
pub(super) fn test_library() -> &'static FigureLibrary {
    static LIBRARY: std::sync::OnceLock<FigureLibrary> = std::sync::OnceLock::new();
    LIBRARY.get_or_init(|| {
        FigureLibrary::load(&crate::config::resolve_assets_dir(&Default::default()))
    })
}
