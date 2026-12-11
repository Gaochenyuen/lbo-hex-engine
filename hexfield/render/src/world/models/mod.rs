//! 内置军事模型包（feature `military-models`）。
//!
//! 逐项移植旧版程序化兵模：每个单位由「车体 + 可选炮塔 + 旋翼」组成；
//! 十七个双阵营兵种家族优先使用 `vehicle_assets` 中的预制 HVM 网格，
//! 程序化模块仅作资产缺失时的回退。所有几何使用同一套米制尺寸、
//! `UNIT_SCALE = 1.3` 与统一灰绿调色板，顶点数学与旧版完全一致。
//!
//! 模型键 = 旧版兵种名（"Tank"/"HeavyTank"/…），由游戏内容负责
//! 单位类型 → 模型键映射；引擎核心不认识这些名字。

pub mod aircraft_assets;
pub mod badge_icons;
pub mod figures;
pub mod ifvs;
pub mod infantry;
pub mod other;
pub mod ru_tanks;
pub mod scouts;
pub mod us_tanks;
pub mod vehicle_assets;

use super::mesh_kit::MeshBuilder;
use crate::config::{AssetRoot, EngineConfig};
use crate::registry::{
    make_rotor, ModelDraft, ModelRegistry, ModelRequest, RotorAxis, TemplateSet, UnitModel,
};
use crate::registry::ModelCache;
use bevy::prelude::*;
use std::sync::Arc;

/// 兵模体系：美制或苏/俄制（模型包内部视觉概念；协议层为 u8）。
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum ModelFaction {
    #[default]
    Us,
    Ru,
}

impl ModelFaction {
    pub fn as_u8(self) -> u8 {
        match self {
            ModelFaction::Us => 0,
            ModelFaction::Ru => 1,
        }
    }

    pub fn from_u8(v: u8) -> Self {
        if v == 1 {
            ModelFaction::Ru
        } else {
            ModelFaction::Us
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ModelFaction::Us => "美制",
            ModelFaction::Ru => "俄制",
        }
    }
}

/// 按模型键构建程序化模型（与旧版 `draft` 一一对应）。
fn draft(
    figures: &figures::FigureLibrary,
    name: &str,
    req: &ModelRequest,
) -> ModelDraft {
    let mut body = MeshBuilder::new();
    let mut turret = MeshBuilder::new();
    let mut has_turret = false;
    let mut pivot = Vec3::ZERO;
    let height: f32;
    let mut foot = false;
    let mut muzzle = None;
    let mut rotors = Vec::new();
    let side = req.side;
    let faction = ModelFaction::from_u8(req.faction);
    let ru = faction == ModelFaction::Ru;
    let hp = req.hp;
    let deployed = req.deployed;

    match name {
        "Tank" => {
            if ru {
                ru_tanks::build_t72_body(side, &mut body);
                ru_tanks::build_t72_turret(side, &mut turret);
                has_turret = true;
                pivot = Vec3::new(0.0, 2.25, 0.0);
                height = 4.8;
            } else {
                us_tanks::build_m60a3_body(side, &mut body);
                us_tanks::build_m60a3_turret(side, &mut turret);
                has_turret = true;
                pivot = Vec3::new(us_tanks::M60::RING_X, us_tanks::M60::RING_Y, 0.0);
                height = 3.4;
            }
        }
        "HeavyTank" => {
            if ru {
                ru_tanks::build_t90m_body(side, &mut body);
                ru_tanks::build_t90m_turret(side, &mut turret);
                has_turret = true;
                pivot = Vec3::new(0.0, 2.25, 0.0);
                height = 5.0;
            } else {
                us_tanks::build_m1a2_body(side, &mut body);
                us_tanks::build_m1a2_turret(side, &mut turret);
                has_turret = true;
                pivot = Vec3::new(us_tanks::M1::RING_X, us_tanks::M1::RING_Y, 0.0);
                height = 3.2;
            }
        }
        "Ifv" => {
            if ru {
                ifvs::build_bmp2_body(side, &mut body);
                ifvs::build_bmp2_turret(side, &mut turret);
                has_turret = true;
                pivot = Vec3::new(ifvs::Bmp2::RING_X, ifvs::Bmp2::RING_Y, 0.0);
                height = 2.45;
            } else {
                ifvs::build_bradley_body(side, &mut body, true, false);
                ifvs::build_bradley_turret(side, &mut turret, false);
                has_turret = true;
                pivot = Vec3::new(ifvs::M2::RING_X, ifvs::M2::RING_Y, 0.0);
                height = 2.6;
            }
        }
        "Apc" => {
            if ru {
                ifvs::build_bmp2_body(side, &mut body);
            } else {
                ifvs::build_bradley_body(side, &mut body, true, false);
            }
            height = 2.45;
        }
        "CavalryIfv" => {
            if ru {
                ifvs::build_bmp3_body(side, &mut body);
                ifvs::build_bmp3_turret(side, &mut turret);
                has_turret = true;
                pivot = Vec3::new(ifvs::Bmp3::RING_X, ifvs::Bmp3::RING_Y, 0.0);
                height = 2.40;
            } else {
                ifvs::build_bradley_body(side, &mut body, false, true);
                ifvs::build_bradley_turret(side, &mut turret, true);
                has_turret = true;
                pivot = Vec3::new(ifvs::M2::RING_X, ifvs::M2::RING_Y, 0.0);
                height = 2.6;
            }
        }
        "Scout" => {
            if ru {
                scouts::build_brdm3_body(side, &mut body);
                scouts::build_brdm3_turret(side, &mut turret);
                has_turret = true;
                pivot = Vec3::new(scouts::Brdm::RING_X, scouts::Brdm::RING_Y, 0.0);
                height = 2.45;
            } else {
                scouts::build_m1127_body(side, &mut body);
                scouts::build_m1127_turret(side, &mut turret);
                has_turret = true;
                pivot = Vec3::new(scouts::M1127::RING_X, scouts::M1127::RING_Y, 0.0);
                height = 3.1;
            }
        }
        "HumveeHmg" | "HumveeTow" | "HumveeJavelin" | "AaLauncher" => {
            other::build_humvee_body(side, &mut body);
            other::build_humvee_turret(side, &mut turret, name);
            has_turret = true;
            pivot = Vec3::new(-1.1, 1.62, 0.0);
            height = 3.6;
        }
        "Truck" => {
            other::build_truck_body(side, &mut body);
            height = 4.2;
        }
        "Howitzer" => {
            other::build_howitzer_body(side, &mut body, deployed);
            height = 4.4;
        }
        "Mortar" => {
            other::build_mortar_body(side, &mut body);
            other::build_mortar_turret(side, &mut turret);
            has_turret = true;
            pivot = Vec3::new(0.4, 2.2, 0.0);
            height = 4.2;
        }
        "AaMgv" => {
            other::build_aa_mgv_body(side, &mut body);
            other::build_aa_mgv_turret(side, &mut turret);
            has_turret = true;
            pivot = Vec3::new(0.3, 2.1, 0.0);
            height = 4.4;
        }
        "AttackHeli" => {
            other::build_attack_heli_body(side, &mut body);
            height = 3.4;
            rotors.push(make_rotor(
                Vec3::new(-0.2, 1.35, 0.0),
                5.9,
                4,
                11.0,
                0.0,
                RotorAxis::Y,
                true,
            ));
            rotors.push(make_rotor(
                Vec3::new(-6.9, 1.1, 0.42),
                1.3,
                2,
                22.0,
                0.0,
                RotorAxis::Z,
                false,
            ));
        }
        "TransportHeli" => {
            other::build_transport_heli_body(side, &mut body);
            height = 3.8;
            rotors.push(make_rotor(
                Vec3::new(-0.3, 1.7, 0.0),
                5.5,
                4,
                10.0,
                0.0,
                RotorAxis::Y,
                true,
            ));
            rotors.push(make_rotor(
                Vec3::new(-7.2, 1.0, 0.4),
                1.2,
                2,
                20.0,
                0.0,
                RotorAxis::Z,
                false,
            ));
        }
        "HeavyTransportHeli" => {
            other::build_heavy_transport_heli_body(side, &mut body);
            height = 4.2;
            rotors.push(make_rotor(
                Vec3::new(2.6, 1.95, 0.0),
                4.2,
                4,
                9.0,
                0.0,
                RotorAxis::Y,
                true,
            ));
            rotors.push(make_rotor(
                Vec3::new(-2.2, 1.95, 0.0),
                4.2,
                4,
                9.0,
                0.6,
                RotorAxis::Y,
                true,
            ));
        }
        "Drone" => {
            other::build_drone_body(side, &mut body);
            height = 1.8;
        }
        "Headquarters" => {
            other::build_headquarters_body(side, &mut body);
            height = 6.0;
        }
        "Supply" => {
            other::build_supply_body(side, &mut body);
            height = 2.6;
        }
        _ => {
            muzzle = infantry::build_infantry_body(
                figures,
                name,
                faction,
                hp,
                deployed,
                req.infantry,
                &req.squad_weapon,
                &mut body,
            );
            height = 2.6;
            foot = true;
        }
    }

    body.scale_positions(crate::world::model_kit::UNIT_SCALE);
    let turret = if has_turret {
        turret.scale_positions(crate::world::model_kit::UNIT_SCALE);
        Some(turret.build())
    } else {
        None
    };
    ModelDraft {
        muzzle: muzzle.map(|p| p * crate::world::model_kit::UNIT_SCALE),
        body: body.build(),
        turret,
        turret_pivot: pivot * crate::world::model_kit::UNIT_SCALE,
        rotors,
        height: height * crate::world::model_kit::UNIT_SCALE,
        foot,
    }
}

/// 全部内置模型键（旧版兵种名）。
pub const VEHICLE_KEYS: &[&str] = &[
    "Tank",
    "HeavyTank",
    "Ifv",
    "Apc",
    "CavalryIfv",
    "Scout",
    "HumveeHmg",
    "HumveeTow",
    "HumveeJavelin",
    "AaLauncher",
    "Truck",
    "Howitzer",
    "Mortar",
    "AaMgv",
    "AttackHeli",
    "TransportHeli",
    "HeavyTransportHeli",
    "Drone",
    "Headquarters",
    "Supply",
];

pub const INFANTRY_KEYS: &[&str] = &[
    "InfantrySquad",
    "MechInfantry",
    "SpecialForces",
    "WeaponsSquad",
    "MortarSquad",
    "Atgm",
    "Javelin",
    "Sniper",
    "AaInfantry",
    "HmgGunner",
    "Grenadier",
];

/// 把内置军事模型注册进通用注册表。其他游戏可不调用本函数，
/// 改为注册自己的模型包。
pub fn register_military_models(registry: &mut ModelRegistry, figures: Arc<figures::FigureLibrary>) {
    for &name in VEHICLE_KEYS.iter().chain(INFANTRY_KEYS) {
        let figures = figures.clone();
        let foot = INFANTRY_KEYS.contains(&name);
        registry.register(name, foot, move |req| draft(&figures, name, req));
    }
}

/// 内置模型包插件：注册程序化 builder，并按细节档位惰性加载预制 HVM 模板。
pub struct MilitaryModelsPlugin;

impl Plugin for MilitaryModelsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ModelRegistry>()
            .init_resource::<ModelCache>()
            .add_systems(Startup, setup_pack)
            .add_systems(Update, sync_templates);
    }
}

fn setup_pack(world: &mut World) {
    let root = world
        .get_resource::<AssetRoot>()
        .map(|r| r.0.clone())
        .unwrap_or_else(|| crate::config::resolve_assets_dir(&None));
    let figures = Arc::new(figures::FigureLibrary::load(&root));
    let mut registry = world.resource_mut::<ModelRegistry>();
    register_military_models(&mut registry, figures);
    let mut icons = world.resource_mut::<crate::badges::BadgeIcons>();
    badge_icons::register_badge_icons(&mut icons);
}

/// 细节档位切换时加载/释放预制模板；版本号变化触发单位重建。
fn sync_templates(
    cfg: Res<EngineConfig>,
    root: Option<Res<AssetRoot>>,
    mut cache: ResMut<ModelCache>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut loaded: Local<bool>,
) {
    if cfg.model_detail.uses_hvm() {
        if *loaded || cache.has_templates() {
            return;
        }
        let dir = root
            .map(|r| r.0.clone())
            .unwrap_or_else(|| crate::config::resolve_assets_dir(&None))
            .join("models/vehicles");
        let templates = vehicle_assets::load_all(&dir);
        let rotor_catalog: vehicle_assets::Rotors =
            read_bindings(&dir, "rotors.json");
        let mut simplified_count = 0usize;
        let mut full_only_count = 0usize;
        for ((name, faction), template) in templates {
            let vehicle_assets::VehicleTemplate {
                body_full,
                turret_full,
                body,
                turret,
                turret_pivot,
                height,
                uses_simplified,
            } = template;
            let rotors = vehicle_assets::build_rotors(&rotor_catalog, &name, faction, &mut meshes);
            let mut make = |body: Mesh, turret: Option<Mesh>, rotors: Vec<crate::registry::RotorSpec>| UnitModel {
                muzzle: None,
                body: meshes.add(body),
                turret: turret.map(|mesh| meshes.add(mesh)),
                turret_pivot,
                rotors,
                height,
                foot: false,
            };
            let full = make(body_full, turret_full, rotors.clone());
            let opt = if uses_simplified {
                simplified_count += 1;
                make(body, turret, rotors)
            } else {
                full_only_count += 1;
                full.clone()
            };
            cache.insert_templates(
                &name,
                faction,
                TemplateSet {
                    full,
                    near: opt.clone(),
                    far: opt,
                },
            );
        }
        *loaded = true;
        if cache.has_templates() {
            info!(
                "已加载预制战车模型（原版完整网格 / 优化档：简化完整模型 {simplified_count} 个，沿用原版 {full_only_count} 个，无抽稀）"
            );
        }
    } else if *loaded || cache.has_templates() {
        // 低模立即释放预制句柄；仍在场景中的旧网格会在下一帧重建时释放。
        cache.clear_templates();
        *loaded = false;
    }
}

/// 读取可选的模型绑定 JSON；缺失时返回默认值（使用程序化美术）。
pub fn read_bindings<T: serde::de::DeserializeOwned + Default>(dir: &std::path::Path, filename: &str) -> T {
    let path = dir.join(filename);
    match std::fs::read(&path) {
        Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|e| panic!("{}: {e}", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => T::default(),
        Err(e) => panic!("{}: {e}", path.display()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::InfantryState;

    fn test_figures() -> Arc<figures::FigureLibrary> {
        Arc::new(figures::FigureLibrary::load(
            &crate::config::resolve_assets_dir(&None),
        ))
    }

    #[test]
    fn every_key_builds_non_empty_geometry() {
        let figures = test_figures();
        for &name in VEHICLE_KEYS.iter().chain(INFANTRY_KEYS) {
            for faction in [0u8, 1u8] {
                let req = ModelRequest {
                    side: 0,
                    hp: 3,
                    deployed: true,
                    faction,
                    infantry: InfantryState::default(),
                    squad_weapon: String::new(),
                };
                let d = draft(&figures, name, &req);
                assert!(d.body.indices().is_some(), "{name}/{faction} 车体为空");
                assert!(!d.rotors.is_empty() || name != "AttackHeli");
            }
        }
    }

    #[test]
    fn registry_covers_all_keys() {
        let mut registry = ModelRegistry::default();
        register_military_models(&mut registry, test_figures());
        for &name in VEHICLE_KEYS.iter().chain(INFANTRY_KEYS) {
            assert!(registry.contains(name), "缺少模型键 {name}");
        }
        assert!(registry.is_foot("InfantrySquad"));
        assert!(!registry.is_foot("Tank"));
    }
}