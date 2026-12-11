//! 内容包自定义地块表（`assets/terrain.json`）。
//!
//! 引擎只负责颜色、高度和可选装饰物；地图上的规则语义由内容包把该类型
//! 映射到一个内置 `base`（plain/forest/building/rock/water/road）实现。
//! 新增普通地块只需新增本文件条目和地图中的 `terrain` 数据，无需重新编译。

use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::Path;

/// 自定义地块可选的程序化装饰物。
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Decor {
    #[default]
    None,
    Tree,
    Rock,
}

/// 一种自定义地块的渲染定义。
#[derive(Clone, Debug, Deserialize)]
pub struct TerrainDef {
    /// 中文显示名（编辑器/宿主使用；引擎渲染不需要）。
    #[serde(default)]
    pub label: String,
    /// sRGB 颜色。
    pub color: [u8; 3],
    /// 相对基准地表的抬升高度（米）。
    #[serde(default)]
    pub height: f32,
    /// 程序化装饰物。
    #[serde(default)]
    pub decor: Decor,
    /// 规则基础类型：plain/forest/building/rock/water/road。
    #[serde(default)]
    pub base: Option<String>,
}

impl TerrainDef {
    pub fn safe_height(&self) -> f32 {
        if self.height.is_finite() {
            self.height.clamp(-1.0, 2.0)
        } else {
            0.0
        }
    }
}

#[derive(Debug, Default, Deserialize)]
pub struct TerrainCatalog {
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub types: BTreeMap<String, TerrainDef>,
}

impl TerrainCatalog {
    /// 文件不存在时返回空表：旧内容包不需要增加 `terrain.json`。
    pub fn load(root: &Path) -> Result<Self, String> {
        let path = root.join("terrain.json");
        let bytes = match std::fs::read(&path) {
            Ok(bytes) => bytes,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(err) => return Err(format!("{}: {err}", path.display())),
        };
        let catalog: Self =
            serde_json::from_slice(&bytes).map_err(|err| format!("{}: {err}", path.display()))?;
        if catalog.version != 1 {
            return Err(format!("{}: expected terrain version 1", path.display()));
        }
        Ok(catalog)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_file_is_empty() {
        let dir = std::env::temp_dir().join("lbo-terrain-style-missing");
        let _ = std::fs::create_dir_all(&dir);
        let cat = TerrainCatalog::load(&dir).unwrap();
        assert!(cat.types.is_empty());
    }

    #[test]
    fn parses_swamp_and_clamps_height() {
        let raw = r#"{
          "version": 1,
          "types": {
            "swamp": {"label":"沼泽","color":[62,83,52],"height":9.0,"decor":"tree","base":"forest"}
          }
        }"#;
        let cat: TerrainCatalog = serde_json::from_str(raw).unwrap();
        let swamp = cat.types.get("swamp").unwrap();
        assert_eq!(swamp.label, "沼泽");
        assert_eq!(swamp.decor, Decor::Tree);
        assert_eq!(swamp.base.as_deref(), Some("forest"));
        assert_eq!(swamp.safe_height(), 2.0);
    }
}
