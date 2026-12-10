//! 战术支援 · 空中支援使用的攻击机模型（机炮：A-10 / Su-25；制导炸弹：F-16 / Su-34）。
//!
//! `tools/convert_aircraft.py` 把美术交付的飞机 GLB 合并成单个 HVM 网格
//! （`assets/models/aircraft/*.hvm`，+X 机头、+Y 向上、原点在机身中心），
//! 这里在启动时读入一次，按装备体系各缓存两架机型，供呼啸而过的攻击机共用。
//! 文件缺失时回退到程序化喷气机，保证空中支援仍然可见。

use super::vehicle_assets;
use crate::config::AssetRoot;
use super::ModelFaction;
use bevy::prelude::*;
use std::collections::HashMap;
use std::path::Path;

/// 每个装备体系可出动的机型：下标 0 扫射（机炮），下标 1 投弹（制导炸弹）。
#[derive(Default, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Files {
    us: [Option<String>; 2],
    ru: [Option<String>; 2],
}

fn aircraft_files(dir: &Path) -> impl Iterator<Item = (ModelFaction, usize, String)> {
    let files: Files = super::read_bindings(dir, "bindings.json");
    [(ModelFaction::Us, files.us), (ModelFaction::Ru, files.ru)]
        .into_iter()
        .flat_map(|(faction, slots)| {
            slots
                .into_iter()
                .enumerate()
                .filter_map(move |(i, file)| Some((faction, i, file?)))
        })
}

#[derive(Resource)]
pub struct AircraftAssets {
    models: HashMap<(ModelFaction, usize), Handle<Mesh>>,
    /// 资产缺失时的程序化喷气机。
    fallback: Handle<Mesh>,
}

impl FromWorld for AircraftAssets {
    fn from_world(world: &mut World) -> Self {
        let root = world
            .get_resource::<AssetRoot>()
            .map(|r| r.0.clone())
            .unwrap_or_else(|| crate::config::resolve_assets_dir(&None));
        let dir = root.join("models/aircraft");
        let mut meshes = world.resource_mut::<Assets<Mesh>>();
        let mut models: HashMap<(ModelFaction, usize), Handle<Mesh>> = HashMap::new();
        for (faction, slot, file) in aircraft_files(&dir) {
            let Some(template) = vehicle_assets::load_single(&dir.join(&file)) else {
                continue;
            };
            models.insert((faction, slot), meshes.add(template.body));
        }
        let fallback = meshes.add(crate::world::support::fallback_jet());
        Self { models, fallback }
    }
}

impl AircraftAssets {
    /// 该装备体系执行某种空中支援的机型：机炮用 A-10 / Su-25，
    /// 制导炸弹用 F-16 / Su-34。没有交付模型时用程序化喷气机。
    pub fn pick(&self, faction: ModelFaction, slot: usize) -> Handle<Mesh> {
        let index = slot.min(1);
        self.models
            .get(&(faction, index))
            .cloned()
            .unwrap_or_else(|| self.fallback.clone())
    }

    pub fn is_fallback(&self) -> bool {
        self.models.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delivered_aircraft_meshes_load() {
        let dir = crate::config::resolve_assets_dir(&None).join("models/aircraft");
        assert_eq!(aircraft_files(&dir).count(), 4);
        for (faction, slot, file) in aircraft_files(&dir) {
            let template = vehicle_assets::load_template(&dir.join(&file))
                .unwrap_or_else(|error| panic!("{error}"));
            let tris = template
                .body
                .indices()
                .map(|i| i.len() / 3)
                .unwrap_or_default();
            assert!(tris > 1_000, "{file} 三角形过少");
            assert!(template.height > 3.0, "{file} 机身高度异常");
            assert!(template.turret.is_none(), "{file} 是整机网格，不应拆出炮塔");
            let _ = (faction, slot);
        }
    }

    #[test]
    fn fallback_jet_has_geometry() {
        let mesh = crate::world::support::fallback_jet();
        let positions = mesh
            .attribute(Mesh::ATTRIBUTE_POSITION)
            .and_then(bevy::render::mesh::VertexAttributeValues::as_float3)
            .map(|v| v.len())
            .unwrap_or_default();
        assert!(positions > 50, "回退喷气机应有足够几何");
    }
}
