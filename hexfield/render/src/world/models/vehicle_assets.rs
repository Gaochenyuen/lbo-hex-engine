//! 预制战车/直升机模型（HVM1）的同步加载器（内置军事模型包）。
//!
//! 美术交付的 GLB 由转换脚本拆成「车体 + 炮塔」两块静态网格，烘焙阵营
//! 中立的灰绿顶点色，并写入紧凑的 `.hvm` 文件。这里在启动时一次性读入，
//! 直接生成 Bevy `Mesh` 句柄；运行时每个单位只挂两个网格（车体 / 炮塔）。
//!
//! 绑定文件 `bindings.json`：模型键（"Tank"/"AttackHeli"…）→ {us, ru} 文件名。
//!
//! 二进制格式（小端）：
//! ```text
//! magic "HVM1" | u32 version=2 | f32 height | f32x3 turret_pivot
//! body:   u32 vertex_count, u32 index_count, vertices, indices
//! turret: u32 vertex_count, u32 index_count, vertices, indices
//! vertex:  i16x3 position*POS_SCALE, i8x3 normal*127, u8x3 sRGB
//! index:   u32
//! ```

use super::ModelFaction;
use crate::registry::{RotorAxis, RotorSpec};
use crate::world::mesh_kit::MeshBuilder;
use crate::world::model_kit::{finish, rotor_blades, rotor_disc, UNIT_SCALE};
use bevy::prelude::*;
use std::path::Path;

pub use crate::hvm::{load_template, VehicleTemplate};

/// 单个模型键的双体系文件绑定。
#[derive(Default, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Binding {
    us: Option<String>,
    ru: Option<String>,
}

fn vehicle_files(dir: &Path) -> Vec<(String, u8, String)> {
    let bindings: std::collections::HashMap<String, Binding> =
        super::read_bindings(dir, "bindings.json");
    let mut files = Vec::new();
    for (name, binding) in bindings {
        for (faction, file) in [(0u8, binding.us), (1u8, binding.ru)] {
            if let Some(file) = file {
                files.push((name.clone(), faction, file));
            }
        }
    }
    files.sort();
    files
}

/// 读取目录中的全部预制战车。缺失/损坏的文件只警告并跳过，
/// 模型缓存会回退到程序化 builder，保证引擎仍可启动。
pub fn load_all(dir: &Path) -> Vec<((String, u8), VehicleTemplate)> {
    let mut out = Vec::new();
    for (name, faction, file) in vehicle_files(dir) {
        let path = dir.join(file);
        match load_single(&path) {
            Some(template) => out.push(((name, faction), template)),
            None => continue,
        }
    }
    out
}

/// 读取并解析单个 HVM 文件（有 `simplified/` 同名文件时同步载入简化完整网格，不做抽稀）。缺失/损坏时返回 `None` 并告警。
pub(super) fn load_single(path: &Path) -> Option<VehicleTemplate> {
    load_template(path)
        .inspect_err(|error| warn!("预制模型不可用 {}：{error}", path.display()))
        .ok()
}

/// 预制直升机使用高模车体，但旋翼仍由程序化网格生成，保证主/尾桨持续旋转，
/// 并让兵牌按真实桨叶数绘制俯视剪影。
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rotor {
    offset: (f32, f32, f32),
    radius: f32,
    count: usize,
    speed: f32,
    phase: f32,
    axis: RotorAxis,
    disc: bool,
}
#[derive(Default, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RotorSets {
    us: Vec<Rotor>,
    ru: Vec<Rotor>,
}
pub type Rotors = std::collections::HashMap<String, RotorSets>;

pub fn build_rotors(
    catalog: &Rotors,
    name: &str,
    faction: u8,
    meshes: &mut Assets<Mesh>,
) -> Vec<RotorSpec> {
    let Some(sets) = catalog.get(name) else {
        return Vec::new();
    };
    let parts = if faction == ModelFaction::Ru.as_u8() {
        &sets.ru
    } else {
        &sets.us
    };
    parts
        .iter()
        .map(|r| {
            make_rotor(
                meshes, r.offset, r.radius, r.count, r.speed, r.phase, r.axis, r.disc,
            )
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn make_rotor(
    meshes: &mut Assets<Mesh>,
    offset: (f32, f32, f32),
    radius: f32,
    count: usize,
    speed: f32,
    phase: f32,
    axis: RotorAxis,
    has_disc: bool,
) -> RotorSpec {
    let mut builder = MeshBuilder::new();
    rotor_blades(&mut builder, radius, count);
    let blades = meshes.add(finish(builder));
    let disc = if has_disc {
        let mut builder = MeshBuilder::new();
        rotor_disc(&mut builder, radius);
        Some(meshes.add(finish(builder)))
    } else {
        None
    };
    RotorSpec {
        blades,
        disc,
        offset: Vec3::new(offset.0, offset.1, offset.2) * UNIT_SCALE,
        radius: radius * UNIT_SCALE,
        blade_count: count,
        speed,
        phase,
        axis,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vehicles_dir() -> std::path::PathBuf {
        crate::config::resolve_assets_dir(&None).join("models/vehicles")
    }

    #[test]
    fn every_new_vehicle_mesh_loads() {
        let dir = vehicles_dir();
        let loaded = load_all(&dir);
        assert!(!loaded.is_empty());
        assert_eq!(
            loaded.len(),
            vehicle_files(&dir).len(),
            "有预制模型未能读取"
        );
        for ((name, faction), template) in loaded {
            let body_full_tris = template
                .body_full
                .indices()
                .map(|i| i.len() / 3)
                .unwrap_or_default();
            let body_tris = template
                .body
                .indices()
                .map(|i| i.len() / 3)
                .unwrap_or_default();
            assert!(body_full_tris > 5_000, "{name}/{faction} 原版车体过少");
            assert!(body_tris > 300, "{name}/{faction} 车体三角形过少");
            assert!(
                body_tris <= body_full_tris,
                "{name}/{faction} 优化车体不应比原版更密"
            );
            assert!(
                body_tris <= 24_000,
                "{name}/{faction} 优化车体仍有 {body_tris} 三角形"
            );
            if !template.uses_simplified {
                assert_eq!(
                    body_tris, body_full_tris,
                    "{name}/{faction} 未提供简化文件时应保留完整原版网格，不应做抽稀"
                );
            }
            let needs_turret = !matches!(
                name.as_str(),
                "Truck" | "AttackHeli" | "TransportHeli" | "HeavyTransportHeli"
            ) && !(name == "Mortar" && faction == 0);
            if needs_turret {
                let turret = template
                    .turret
                    .as_ref()
                    .unwrap_or_else(|| panic!("{name}/{faction} 缺少炮塔"));
                let turret_tris = turret.indices().map(|i| i.len() / 3).unwrap_or_default();
                let turret_full_tris = template
                    .turret_full
                    .as_ref()
                    .and_then(|m| m.indices())
                    .map(|i| i.len() / 3)
                    .unwrap_or_default();
                assert!(turret_tris > 100, "{name}/{faction} 炮塔三角形过少");
                assert!(
                    turret_tris <= 12_000,
                    "{name}/{faction} 优化炮塔仍有 {turret_tris} 三角形"
                );
                if !template.uses_simplified {
                    assert_eq!(
                        turret_tris, turret_full_tris,
                        "{name}/{faction} 未提供简化文件时炮塔不应做抽稀"
                    );
                }
                assert!(
                    template.turret_pivot.y > 0.5,
                    "{name}/{faction} 炮塔枢轴高度异常"
                );
            } else {
                assert!(template.turret.is_none(), "{name}/{faction} 不应有炮塔");
            }
            assert!(template.height > 2.0, "{name}/{faction} 模型高度异常");
        }
    }

    #[test]
    fn simplified_models_load_without_decimation() {
        let dir = vehicles_dir();
        if !dir.join("simplified").is_dir() {
            return;
        }
        let loaded = load_all(&dir);
        let mut simplified_count = 0usize;
        let mut full_only_count = 0usize;
        for ((name, faction), template) in loaded {
            if name == "Apc" {
                assert!(!template.uses_simplified, "Apc 应直接沿用原版网格");
                assert_eq!(
                    template.body.indices().map(|i| i.len()),
                    template.body_full.indices().map(|i| i.len()),
                    "Apc 不应被抽稀"
                );
                full_only_count += 1;
                continue;
            }
            assert!(
                template.uses_simplified,
                "模型 {name}/faction={faction} 应优先使用 simplified/ 完整简化网格"
            );
            let bt = template.body.indices().map(|i| i.len() / 3).unwrap_or(0);
            let tt = template
                .turret
                .as_ref()
                .and_then(|m| m.indices())
                .map(|i| i.len() / 3)
                .unwrap_or(0);
            assert!(
                bt + tt <= 17_000,
                "{name}/{faction} 简化后总三角形数 {} 超出 17k 预算",
                bt + tt
            );
            simplified_count += 1;
        }
        assert_eq!(simplified_count, 32, "应命中全部 32 款（P0+P1+P2）简化模型");
        assert_eq!(full_only_count, 2, "其余 2 款 Apc 应沿用完整原版网格");
    }

    #[test]
    fn helicopters_have_main_and_tail_rotors() {
        let rotors: Rotors = super::super::read_bindings(&vehicles_dir(), "rotors.json");
        let mut meshes = Assets::<Mesh>::default();
        for name in ["AttackHeli", "TransportHeli", "HeavyTransportHeli"] {
            for faction in [0u8, 1u8] {
                let rotors = build_rotors(&rotors, name, faction, &mut meshes);
                assert_eq!(rotors.len(), 2, "{name}/{faction} 应有主/尾两组旋翼");
                assert!(
                    rotors[0].blade_count >= 3,
                    "{name}/{faction} 主旋翼桨叶数异常"
                );
                assert!(
                    rotors[0].radius >= rotors[1].radius,
                    "{name}/{faction} 主旋翼半径不应小于尾桨"
                );
            }
        }
    }
}