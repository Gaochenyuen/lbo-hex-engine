//! 运行时模型包：让同一个 lbo 二进制按 game.json 加载不同游戏的 HVM 静态网格。
//!
//! `game.json` 的 `models` 段：
//! ```json
//! {
//!   "kind": "hvm",
//!   "dir": "assets/models/vehicles",
//!   "bindings": {
//!     "Tank": { "0": "tank_us.hvm", "1": "tank_ru.hvm" }
//!   }
//! }
//! ```
//! 模型键由游戏 Luau 放进 `UnitView.model`；引擎只按字符串键取模板。
//! HVM 车体/炮塔格式与内置军事模型包一致，但包内容完全在内容仓库。

use crate::game::{ContentRoot, GameManifest};
use bevy::prelude::*;
use hexfield_render::hvm::{load_template, VehicleTemplate};
use hexfield_render::registry::{ModelCache, TemplateSet, UnitModel};

pub struct RuntimeModelsPlugin;

impl Plugin for RuntimeModelsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<GameManifest>()
            .add_systems(Startup, load_runtime_models);
    }
}

fn load_runtime_models(
    manifest: Res<GameManifest>,
    root: Option<Res<ContentRoot>>,
    mut cache: ResMut<ModelCache>,
    mut meshes: ResMut<Assets<Mesh>>,
) {
    if manifest.models.kind != "hvm" {
        return;
    }
    let Some(root) = root else {
        warn!("运行时模型包缺少内容根，跳过");
        return;
    };
    let Some(dir) = manifest.models_dir(&root.0) else {
        warn!("运行时模型包缺少 models.dir，跳过");
        return;
    };
    let mut loaded = 0usize;
    for (name, factions) in &manifest.models.bindings {
        for (faction_text, file) in factions {
            let Ok(faction) = faction_text.parse::<u8>() else {
                warn!("模型 {name} 的阵营键 {faction_text:?} 不是 u8，跳过");
                continue;
            };
            let path = dir.join(file);
            let template = match load_template(&path) {
                Ok(template) => template,
                Err(error) => {
                    warn!("运行时模型不可用 {}：{error}", path.display());
                    continue;
                }
            };
            cache.insert_templates(name, faction, template_set(template, &mut meshes));
            loaded += 1;
        }
    }
    if loaded > 0 {
        info!("已加载游戏运行时 HVM 模型 {loaded} 个（{}）", dir.display());
    }
}

fn template_set(template: VehicleTemplate, meshes: &mut Assets<Mesh>) -> TemplateSet {
    let VehicleTemplate {
        body_full,
        turret_full,
        body,
        turret,
        turret_pivot,
        height,
        uses_simplified,
    } = template;
    let mut make = |body: Mesh, turret: Option<Mesh>| UnitModel {
        muzzle: None,
        body: meshes.add(body),
        turret: turret.map(|mesh| meshes.add(mesh)),
        turret_pivot,
        rotors: Vec::new(),
        height,
        foot: false,
    };
    let full = make(body_full, turret_full);
    let opt = if uses_simplified {
        make(body, turret)
    } else {
        full.clone()
    };
    TemplateSet {
        full,
        near: opt.clone(),
        far: opt,
    }
}
