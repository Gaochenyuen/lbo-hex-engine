//! 通用模型注册表与缓存（字符串键）。
//!
//! 引擎不认识任何具体兵种：模型包（如内置 `military-models`）把程序化
//!  builder 或预制网格模板按名字注册进来，`UnitView.model` 按键选择。
//! 缓存键 = (模型名, side, hp, deployed, faction, 步兵姿态)，与旧版
//! `ModelKey` 语义一致；同类单位共享同一份网格句柄。

use crate::config::ModelDetail;
use crate::world::model_kit::{rotor_blades, rotor_disc, UNIT_SCALE};
use crate::mesh_kit::MeshBuilder;
use bevy::prelude::*;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::Arc;

/// 旋翼旋转轴。`Y` 为主旋翼/共轴旋翼；`X` 为侧置尾桨（先绕 X 立起）；
/// `Z` 为旧程序化尾桨的兼容轴。
#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Deserialize)]
pub enum RotorAxis {
    Y,
    X,
    Z,
}

/// 一个旋翼实例的共享资源与运动参数。
#[derive(Clone)]
pub struct RotorSpec {
    pub blades: Handle<Mesh>,
    pub disc: Option<Handle<Mesh>>,
    pub offset: Vec3,
    /// 含 `UNIT_SCALE` 的桨盘半径，供兵牌剪影绘制螺旋桨。
    pub radius: f32,
    /// 桨叶数（兵牌俯视剪影按真实数量绘制）。
    pub blade_count: usize,
    pub speed: f32,
    pub phase: f32,
    pub axis: RotorAxis,
}

/// 一个模型名/阵营/状态对应的完整模型句柄。
#[derive(Clone)]
pub struct UnitModel {
    pub muzzle: Option<Vec3>,
    pub body: Handle<Mesh>,
    pub turret: Option<Handle<Mesh>>,
    pub turret_pivot: Vec3,
    pub rotors: Vec<RotorSpec>,
    pub height: f32,
    pub foot: bool,
}

/// 旋翼的未上传网格计划（builder 输出）。
pub struct RotorPlan {
    pub blades: Mesh,
    pub disc: Option<Mesh>,
    pub offset: Vec3,
    pub radius: f32,
    pub blade_count: usize,
    pub speed: f32,
    pub phase: f32,
    pub axis: RotorAxis,
}

/// 模型 builder 的输出（未上传 GPU 的网格）。
pub struct ModelDraft {
    pub muzzle: Option<Vec3>,
    pub body: Mesh,
    pub turret: Option<Mesh>,
    pub turret_pivot: Vec3,
    pub rotors: Vec<RotorPlan>,
    pub height: f32,
    pub foot: bool,
}

/// 生成一个旋翼计划（桨叶 + 可选桨盘）。
pub fn make_rotor(
    offset: Vec3,
    radius: f32,
    count: usize,
    speed: f32,
    phase: f32,
    axis: RotorAxis,
    has_disc: bool,
) -> RotorPlan {
    let mut mb = MeshBuilder::new();
    rotor_blades(&mut mb, radius, count);
    let blades = finish(mb);
    let disc = if has_disc {
        let mut db = MeshBuilder::new();
        rotor_disc(&mut db, radius);
        Some(finish(db))
    } else {
        None
    };
    RotorPlan {
        blades,
        disc,
        offset: offset * UNIT_SCALE,
        radius: radius * UNIT_SCALE,
        blade_count: count,
        speed,
        phase,
        axis,
    }
}

/// 完成一个模型部件：统一放大并生成 Mesh。
pub fn finish(mut mb: MeshBuilder) -> Mesh {
    mb.scale_positions(UNIT_SCALE);
    mb.build()
}

/// 通用旋翼网格（菜单/调试/资产用）。
pub fn build_rotor_mesh(radius: f32) -> Mesh {
    let mut mb = MeshBuilder::new();
    rotor_blades(&mut mb, radius, 4);
    finish(mb)
}

/* ------------------------------------------------------------------ */
/* 步兵姿态状态（通用视觉状态，不含游戏规则）                          */
/* ------------------------------------------------------------------ */

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Motion {
    #[default]
    Ready,
    Aim,
    Rooftop,
    Cover,
    StepLeft,
    StepRight,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum WeaponMode {
    #[default]
    Primary,
    Secondary,
    Third,
}

impl WeaponMode {
    pub fn selected(missile: bool, third: bool) -> Self {
        if third {
            Self::Third
        } else if missile {
            Self::Secondary
        } else {
            Self::Primary
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct InfantryState {
    pub motion: Motion,
    pub mode: WeaponMode,
    pub coarse: bool,
    /// 远距（>135m，优化/低模档）超轻量风格化士兵网格，替代 2,403 面/人的 `lod_` 雕塑。
    pub far: bool,
}

/* ------------------------------------------------------------------ */
/* 注册表                                                              */
/* ------------------------------------------------------------------ */

/// 一次模型构建请求（全部为通用视觉参数）。
#[derive(Clone, Debug)]
pub struct ModelRequest {
    pub side: u8,
    pub hp: i32,
    pub deployed: bool,
    /// 装备体系索引（模型包自行解释；内置包 0=美制 1=苏俄制）。
    pub faction: u8,
    pub infantry: InfantryState,
    /// 步兵班支援武器外观键（"gpmg" | "under" | 空）。
    pub squad_weapon: String,
}

pub type ModelBuilder = Arc<dyn Fn(&ModelRequest) -> ModelDraft + Send + Sync>;

/// 注册表条目：builder + 元数据。
#[derive(Clone)]
pub struct ModelEntry {
    /// 是否徒步步兵模型（影响 LOD/缩放/徽章）。
    pub foot: bool,
    pub builder: ModelBuilder,
}

/// 字符串键模型注册表。核心引擎默认为空；模型包在插件里注册。
#[derive(Resource, Default, Clone)]
pub struct ModelRegistry {
    entries: BTreeMap<String, ModelEntry>,
}

impl ModelRegistry {
    pub fn register(
        &mut self,
        name: impl Into<String>,
        foot: bool,
        builder: impl Fn(&ModelRequest) -> ModelDraft + Send + Sync + 'static,
    ) {
        self.entries.insert(
            name.into(),
            ModelEntry {
                foot,
                builder: Arc::new(builder),
            },
        );
    }

    pub fn get(&self, name: &str) -> Option<&ModelEntry> {
        self.entries.get(name)
    }

    pub fn contains(&self, name: &str) -> bool {
        self.entries.contains_key(name)
    }

    pub fn is_foot(&self, name: &str) -> bool {
        self.entries.get(name).map(|e| e.foot).unwrap_or(false)
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.entries.keys().map(|s| s.as_str())
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// 模型缓存键：模型名 + 阵营 + 血量 + 架设状态 + 装备体系 + 步兵姿态。
pub type ModelKey = (String, u8, i32, bool, u8, InfantryState);

/// 预制网格模板的细节级别（原版 / 优化近景 / 远景）。
pub struct TemplateSet {
    pub full: UnitModel,
    pub near: UnitModel,
    pub far: UnitModel,
}

/// 单位模型缓存：同类单位共享同一份网格/材质句柄。
///
/// 预制模板（如 HVM 战车）与血量/阵营/架设状态无关，只按 (模型名, 体系)
/// 保留一份；程序化模型仍按完整 [`ModelKey`] 缓存。
#[derive(Resource, Default)]
pub struct ModelCache {
    cache: HashMap<ModelKey, UnitModel>,
    infantry_recent: VecDeque<ModelKey>,
    templates_full: HashMap<(String, u8), UnitModel>,
    templates_near: HashMap<(String, u8), UnitModel>,
    templates_far: HashMap<(String, u8), UnitModel>,
    /// 模型名 → 已有预制模板的阵营位掩码（供 is_lod_cached 零分配 O(1) 查询）。
    template_factions: HashMap<String, u8>,
    /// 模型名 → 近/远景网格不同、需做距离 LOD 切换的阵营位掩码。
    /// 简化直渲模型在近/远景共享同一完整网格，无需距离切换。
    lod_factions: HashMap<String, u8>,
    /// 模板集合版本号：加载/释放时 +1，单位视图据此重建几何。
    templates_version: u64,
}

impl ModelCache {
    /// 注册一套预制模板（模型包启动/惰性加载时调用）。
    pub fn insert_templates(&mut self, name: &str, faction: u8, set: TemplateSet) {
        let distinct_lod = set.near.body != set.far.body || set.near.turret != set.far.turret;
        self.templates_full
            .insert((name.to_owned(), faction), set.full);
        self.templates_near
            .insert((name.to_owned(), faction), set.near);
        self.templates_far
            .insert((name.to_owned(), faction), set.far);
        if faction < 8 {
            *self.template_factions.entry(name.to_owned()).or_insert(0) |= 1u8 << faction;
            if distinct_lod {
                *self.lod_factions.entry(name.to_owned()).or_insert(0) |= 1u8 << faction;
            } else if let Some(mask) = self.lod_factions.get_mut(name) {
                *mask &= !(1u8 << faction);
            }
        }
        self.templates_version += 1;
    }

    /// 释放全部预制模板句柄（切到低模档时）。
    pub fn clear_templates(&mut self) {
        self.templates_full.clear();
        self.templates_near.clear();
        self.templates_far.clear();
        self.template_factions.clear();
        self.lod_factions.clear();
        self.templates_version += 1;
    }

    pub fn templates_version(&self) -> u64 {
        self.templates_version
    }

    pub fn has_templates(&self) -> bool {
        !self.templates_near.is_empty()
    }

    /// 该模型是否提供远景网格（零分配 O(1) 查询）。
    pub fn has_lod(&self, name: &str, faction: u8, registry: &ModelRegistry) -> bool {
        registry.is_foot(name)
            || (faction < 8
                && self
                    .lod_factions
                    .get(name)
                    .is_some_and(|mask| (mask & (1u8 << faction)) != 0))
    }

    /// 检查给定 LOD 请求是否已在缓存中（避免在单帧内同步构建过多未缓存步兵高模造成帧尖峰）。
    #[allow(clippy::too_many_arguments)]
    pub fn is_lod_cached(
        &self,
        registry: &ModelRegistry,
        name: &str,
        side: u8,
        hp: i32,
        deployed: bool,
        faction: u8,
        detail: ModelDetail,
        near: bool,
        mut infantry: InfantryState,
    ) -> bool {
        if detail.uses_hvm()
            && faction < 8
            && self
                .template_factions
                .get(name)
                .is_some_and(|mask| (mask & (1u8 << faction)) != 0)
        {
            return true;
        }
        let is_foot = registry.is_foot(name);
        infantry.far = is_foot && detail != ModelDetail::High && infantry.far;
        infantry.coarse = is_foot
            && (infantry.far || detail == ModelDetail::Low || (detail.is_optimized() && !near));
        self.cache.contains_key(&(
            name.to_owned(),
            side,
            hp,
            deployed,
            faction,
            infantry,
        ))
    }

    /// 取原版/优化/低模模型（优化档默认近景 LOD）。
    #[allow(clippy::too_many_arguments)]
    pub fn get(
        &mut self,
        registry: &ModelRegistry,
        name: &str,
        side: u8,
        hp: i32,
        deployed: bool,
        faction: u8,
        detail: ModelDetail,
        meshes: &mut Assets<Mesh>,
    ) -> UnitModel {
        self.get_lod(
            registry,
            name,
            side,
            hp,
            deployed,
            faction,
            detail,
            true,
            InfantryState::default(),
            "",
            meshes,
        )
    }

    /// 按设置和距离取模型。`High` 始终用原版模板；`Optimized` 按距离切近/远景；
    /// `Low` 回退程序化 builder。
    #[allow(clippy::too_many_arguments)]
    pub fn get_lod(
        &mut self,
        registry: &ModelRegistry,
        name: &str,
        side: u8,
        hp: i32,
        deployed: bool,
        faction: u8,
        detail: ModelDetail,
        near: bool,
        infantry: InfantryState,
        squad_weapon: &str,
        meshes: &mut Assets<Mesh>,
    ) -> UnitModel {
        if detail.uses_hvm() {
            let map = match detail {
                ModelDetail::High => &self.templates_full,
                ModelDetail::Optimized if near => &self.templates_near,
                ModelDetail::Optimized => &self.templates_far,
                ModelDetail::Low => &self.templates_full,
            };
            if let Some(model) = map.get(&(name.to_owned(), faction)) {
                return model.clone();
            }
        }
        let mut infantry = infantry;
        let is_foot = registry.is_foot(name);
        infantry.far = is_foot && detail != ModelDetail::High && infantry.far;
        infantry.coarse = is_foot
            && (infantry.far || detail == ModelDetail::Low || (detail.is_optimized() && !near));
        let key = (
            name.to_owned(),
            side,
            hp,
            deployed,
            faction,
            infantry,
        );
        if registry.is_foot(name) {
            // 长时间战斗会访问数百种班组/姿态组合。保留足够容量的 LRU 缓存，
            // 避免来回缩放镜头时反复驱逐并重建步兵近/远景网格。
            const RETAINED_SQUADS: usize = 256;
            if let Some(index) = self.infantry_recent.iter().position(|k| *k == key) {
                self.infantry_recent.remove(index);
            } else if self.infantry_recent.len() == RETAINED_SQUADS {
                if let Some(oldest) = self.infantry_recent.pop_front() {
                    self.cache.remove(&oldest);
                }
            }
            self.infantry_recent.push_back(key.clone());
        }
        if let Some(m) = self.cache.get(&key) {
            return m.clone();
        }
        let request = ModelRequest {
            side,
            hp,
            deployed,
            faction,
            infantry,
            squad_weapon: squad_weapon.to_owned(),
        };
        let d = match registry.get(name) {
            Some(entry) => (entry.builder)(&request),
            None => fallback_draft(),
        };
        let model = UnitModel {
            muzzle: d.muzzle,
            body: meshes.add(d.body),
            turret: d.turret.map(|m| meshes.add(m)),
            turret_pivot: d.turret_pivot,
            rotors: d
                .rotors
                .into_iter()
                .map(|r| RotorSpec {
                    blades: meshes.add(r.blades),
                    disc: r.disc.map(|m| meshes.add(m)),
                    offset: r.offset,
                    radius: r.radius,
                    blade_count: r.blade_count,
                    speed: r.speed,
                    phase: r.phase,
                    axis: r.axis,
                })
                .collect(),
            height: d.height,
            foot: d.foot,
        };
        self.cache.insert(key, model.clone());
        model
    }

    /// 显式取车体（残骸等只需要车体）。
    #[allow(clippy::too_many_arguments)]
    pub fn body(
        &mut self,
        registry: &ModelRegistry,
        name: &str,
        side: u8,
        hp: i32,
        deployed: bool,
        faction: u8,
        detail: ModelDetail,
        meshes: &mut Assets<Mesh>,
    ) -> Handle<Mesh> {
        self.get(registry, name, side, hp, deployed, faction, detail, meshes)
            .body
    }
}

/// 未注册模型的占位体（灰色小盒），保证场景仍可渲染。
fn fallback_draft() -> ModelDraft {
    let mut mb = MeshBuilder::new();
    mb.box_(Vec3::new(0.0, 0.8, 0.0), Vec3::new(2.4, 1.6, 1.6), crate::mesh_kit::rgb(0x6d7465));
    ModelDraft {
        muzzle: None,
        body: mb.build(),
        turret: None,
        turret_pivot: Vec3::ZERO,
        rotors: Vec::new(),
        height: 1.6 * UNIT_SCALE,
        foot: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn registry_with(name: &str, foot: bool) -> ModelRegistry {
        let mut r = ModelRegistry::default();
        r.register(name, foot, move |req| {
            let mut mb = MeshBuilder::new();
            mb.box_(
                Vec3::new(0.0, req.hp as f32 * 0.1, 0.0),
                Vec3::new(1.0, 1.0, 1.0),
                Color::WHITE,
            );
            ModelDraft {
                muzzle: None,
                body: mb.build(),
                turret: None,
                turret_pivot: Vec3::ZERO,
                rotors: Vec::new(),
                height: 1.0,
                foot,
            }
        });
        r
    }

    #[test]
    fn registry_lookup_and_foot_flag() {
        let r = registry_with("Walker", true);
        assert!(r.contains("Walker"));
        assert!(r.is_foot("Walker"));
        assert!(!r.contains("Unknown"));
        assert_eq!(r.len(), 1);
    }

    #[test]
    fn cache_shares_meshes_for_same_key() {
        let r = registry_with("Walker", false);
        let mut cache = ModelCache::default();
        let mut meshes = Assets::<Mesh>::default();
        let a = cache.get(&r, "Walker", 0, 2, false, 0, ModelDetail::Low, &mut meshes);
        let b = cache.get(&r, "Walker", 0, 2, false, 0, ModelDetail::Low, &mut meshes);
        assert_eq!(a.body, b.body);
        let c = cache.get(&r, "Walker", 0, 1, false, 0, ModelDetail::Low, &mut meshes);
        assert_ne!(a.body, c.body, "血量变化应重建程序化模型");
    }

    #[test]
    fn unknown_model_falls_back_to_placeholder() {
        let r = ModelRegistry::default();
        let mut cache = ModelCache::default();
        let mut meshes = Assets::<Mesh>::default();
        let m = cache.get(&r, "NoSuch", 0, 1, false, 0, ModelDetail::High, &mut meshes);
        assert!(meshes.get(&m.body).unwrap().count_vertices() > 0);
    }
}