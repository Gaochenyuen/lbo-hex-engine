//! 游戏清单（game.json）：把“游戏是什么”从 Rust 宿主中抽离出来。
//!
//! 宿主只依赖这里定义的通用字段：入口脚本、资源目录、窗口/快捷方式名称、
//! 启动默认值、截图命令和模型包。具体游戏规则仍全部在 Luau 中。
//!
//! `game.json` 示例见内容仓库根目录；缺省时兼容旧布局
//! `game/main.luau` + `assets/`，方便迁移。

use bevy::prelude::Resource;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// 当前宿主实现的 ABI 版本。游戏清单的 `host_abi` 高于它时拒绝启动。
pub const HOST_ABI: u32 = 1;

/// 已解析的内容根（供运行时插件读取相对路径）。
#[derive(Resource, Clone, Debug)]
pub struct ContentRoot(pub PathBuf);

#[derive(Clone, Debug, Resource, Serialize, Deserialize)]
#[serde(default)]
pub struct GameManifest {
    /// 固定为 `lbo-game`；缺失时按旧布局兼容。
    pub format: String,
    pub version: u32,
    pub host_abi: u32,
    pub id: String,
    pub name: String,
    /// 窗口标题；缺省用 `name`。
    pub window_title: Option<String>,
    /// 快捷方式显示名；缺省用 `name`。
    pub shortcut_name: Option<String>,
    /// 相对内容根的入口脚本。
    pub entry: String,
    /// 相对内容根的美术资源目录。
    pub assets: String,
    /// 窗口默认尺寸（像素）。
    pub window_width: Option<u32>,
    pub window_height: Option<u32>,
    pub start: StartConfig,
    pub models: ModelsConfig,
    /// `lbo shot` 的默认参数；不提供时仍可用命令行显式指定。
    pub screenshot: Option<ScreenshotConfig>,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct StartConfig {
    pub op: Option<String>,
    pub seed: Option<u64>,
    pub ai: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct ModelsConfig {
    /// `builtin`（宿主内置模型包）、`hvm`（运行时 HVM 包）或 `none`。
    pub kind: String,
    /// HVM 包目录，相对内容根。
    pub dir: Option<String>,
    /// 模型键 → 阵营编号 → HVM 文件名。
    pub bindings: BTreeMap<String, BTreeMap<String, String>>,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct ScreenshotConfig {
    pub module: Option<String>,
    pub op: Option<String>,
    pub seed: Option<u64>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub viewer: Option<String>,
}

impl Default for GameManifest {
    fn default() -> Self {
        Self {
            format: "lbo-game".into(),
            version: 1,
            host_abi: HOST_ABI,
            id: "game".into(),
            name: "Game".into(),
            window_title: None,
            shortcut_name: None,
            entry: "game/main.luau".into(),
            assets: "assets".into(),
            window_width: None,
            window_height: None,
            start: StartConfig::default(),
            models: ModelsConfig {
                kind: "none".into(),
                dir: None,
                bindings: BTreeMap::new(),
            },
            screenshot: None,
        }
    }
}

impl GameManifest {
    /// 读取内容根下的 `game.json`；不存在时返回兼容旧布局的清单。
    pub fn load(root: &Path) -> Result<Self, String> {
        let path = root.join("game.json");
        if !path.is_file() {
            let mut manifest = Self::legacy(root);
            if !cfg!(feature = "military-models") {
                manifest.models.kind = "none".into();
            }
            return Ok(manifest);
        }
        let bytes = std::fs::read(&path)
            .map_err(|e| format!("读取 {} 失败：{e}", path.display()))?;
        let mut manifest: Self = serde_json::from_slice(&bytes)
            .map_err(|e| format!("解析 {} 失败：{e}", path.display()))?;
        manifest.normalize(root)?;
        Ok(manifest)
    }

    fn legacy(root: &Path) -> Self {
        let name = root
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "Game".into());
        Self {
            id: "legacy".into(),
            name: name.clone(),
            window_title: Some(name.clone()),
            shortcut_name: Some(name),
            models: ModelsConfig {
                kind: "builtin".into(),
                ..Default::default()
            },
            ..Default::default()
        }
    }

    fn normalize(&mut self, root: &Path) -> Result<(), String> {
        if self.format.is_empty() {
            self.format = "lbo-game".into();
        }
        if self.format != "lbo-game" {
            return Err(format!("不支持的清单格式：{}", self.format));
        }
        if self.version == 0 {
            self.version = 1;
        }
        if self.version > 1 {
            return Err(format!("不支持的 game.json version：{}", self.version));
        }
        if self.host_abi == 0 {
            self.host_abi = HOST_ABI;
        }
        if self.host_abi > HOST_ABI {
            return Err(format!(
                "game.json 需要 host_abi {}，当前 lbo 只支持到 {}；请升级 lbo。",
                self.host_abi, HOST_ABI
            ));
        }
        if self.id.trim().is_empty() {
            self.id = "game".into();
        }
        if self.name.trim().is_empty() {
            self.name = root
                .file_name()
                .map(|s| s.to_string_lossy().to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| self.id.clone());
        }
        if self.entry.trim().is_empty() {
            self.entry = "game/main.luau".into();
        }
        if self.assets.trim().is_empty() {
            self.assets = "assets".into();
        }
        match self.models.kind.as_str() {
            "" => self.models.kind = "none".into(),
            "builtin" | "none" | "hvm" => {}
            other => {
                return Err(format!(
                    "未知 models.kind：{other}（可选 builtin/none/hvm）"
                ))
            }
        }
        if self.models.kind == "hvm" {
            if self.models.dir.as_deref().unwrap_or("").trim().is_empty() {
                return Err("models.kind=hvm 时必须提供 models.dir".into());
            }
            if self.models.bindings.is_empty() {
                return Err("models.kind=hvm 时必须提供 models.bindings".into());
            }
        }
        Ok(())
    }

    pub fn entry_path(&self, root: &Path) -> PathBuf {
        root.join(&self.entry)
    }

    pub fn assets_path(&self, root: &Path) -> PathBuf {
        root.join(&self.assets)
    }

    pub fn models_dir(&self, root: &Path) -> Option<PathBuf> {
        self.models.dir.as_ref().map(|dir| root.join(dir))
    }

    pub fn title(&self) -> &str {
        self.window_title.as_deref().unwrap_or(&self.name)
    }

    pub fn shortcut_display_name(&self) -> &str {
        self.shortcut_name.as_deref().unwrap_or(&self.name)
    }

    /// 传给 Luau 的 `host.game` 表；脚本可据此读取游戏 id/名称/启动默认值等。
    pub fn to_lua_config(&self) -> serde_json::Value {
        serde_json::to_value(self).unwrap_or_else(|_| serde_json::json!({}))
    }
}
