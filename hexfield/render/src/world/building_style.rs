//! 建筑外观风格表（assets/style.json）：地形调色板 + 建筑纹理绑定。
//!
//! 三个维度依次为建筑类型（字符串键）、表面（外墙 / 屋顶）和变体（A / B）。
//! 引擎按键加载纹理；具体建筑类型集由游戏内容/资产包决定。

use serde::Deserialize;
use std::{collections::BTreeMap, path::Path};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TerrainPalette {
    pub water: [u8; 3],
    pub rock: [u8; 3],
    pub forest: [u8; 3],
    pub building: [u8; 3],
    pub road: [u8; 3],
    pub plain_light: [u8; 3],
    pub plain_dry: [u8; 3],
    pub plain: [u8; 3],
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Style {
    version: u32,
    pub terrain: TerrainPalette,
    pub buildings: BTreeMap<String, [String; 4]>,
}

impl Style {
    pub fn load(root: &Path) -> Result<Self, String> {
        let path = root.join("style.json");
        let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let style: Self =
            serde_json::from_slice(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
        if style.version != 1 || !style.buildings.contains_key("residential") {
            return Err(format!(
                "{}: expected style version 1 and a default 'residential' building texture set",
                path.display()
            ));
        }
        Ok(style)
    }
}