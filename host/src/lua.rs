//! Luau VM 装配：模块加载器、宿主 API、命令分发。
//!
//! 游戏脚本唯一权威持有游戏状态；宿主只做三件事：
//! 1. 把输入/命令送进脚本；2. 把脚本产出的视图送进引擎；3. 提供算子绑定。

use crate::game::GameManifest;
use mlua::{Lua, LuaSerdeExt, Result as LuaResult, Table, Value};
use std::path::{Path, PathBuf};

pub struct GameVm {
    pub lua: Lua,
    /// main.luau 返回的游戏表（command/snapshot/get_view/...）。
    pub game: Table,
}

impl GameVm {
    pub fn new(entry: &Path, root: &Path, manifest: &GameManifest) -> LuaResult<Self> {
        let lua = Lua::new();
        lua.sandbox(true)?;
        // 模块根 = 入口脚本所在目录；game/main.luau 的 require("rules.x")
        // 仍然落在 game/rules/x.luau。不同游戏可以把入口放到别的目录。
        let module_root = entry.parent().unwrap_or(root);
        install_require(&lua, module_root)?;
        install_host_api(&lua, root, manifest)?;
        crate::bind::register_ops(&lua)?;
        let game = load_main(&lua, entry)?;
        Ok(Self { lua, game })
    }



    /// 调用游戏命令（与旧版 rule_methods 操作同名）。返回 JSON。
    pub fn command(&self, op: &str, args: &serde_json::Value) -> serde_json::Value {
        let result: LuaResult<Value> = (|| {
            let command: mlua::Function = self.game.get("command")?;
            let args_v = sanitize(self.lua.to_value(args)?)?;
            command.call((op, args_v))
        })();
        match result {
            Ok(v) => match self.lua.from_value::<serde_json::Value>(v) {
                Ok(j) => j,
                Err(e) => serde_json::json!({"err": format!("结果转换失败: {e}")}),
            },
            Err(e) => serde_json::json!({"err": format!("{e}")}),
        }
    }

    /// 取当前状态快照（GameSnapshot 同构 JSON）。
    /// 校验当前 get_ui 能否被引擎 UiTree 反序列化（菜单/回放 HUD 自检用）。
    pub fn ui_validate(&self) -> Result<hexfield_render::ui::UiTree, String> {
        let result: LuaResult<Value> = (|| {
            let f: mlua::Function = self.game.get("get_ui")?;
            f.call(())
        })();
        match result {
            Ok(v) => self.lua.from_value::<hexfield_render::ui::UiTree>(v)
                .map_err(|e| e.to_string()),
            Err(e) => Err(e.to_string()),
        }
    }

    pub fn snapshot(&self) -> serde_json::Value {
        let mut v = self.snapshot_raw();
        fix_arrays(&mut v);
        v
    }

    fn snapshot_raw(&self) -> serde_json::Value {
        let result: LuaResult<Value> = (|| {
            let f: mlua::Function = self.game.get("snapshot")?;
            f.call(())
        })();
        match result {
            Ok(v) => self.lua.from_value::<serde_json::Value>(v).unwrap_or_else(|e| {
                serde_json::json!({"err": format!("快照转换失败: {e}")})
            }),
            Err(e) => serde_json::json!({"err": format!("{e}")}),
        }
    }
}

fn load_main(lua: &Lua, entry: &Path) -> LuaResult<Table> {
    let src = std::fs::read_to_string(entry)
        .map_err(|e| mlua::Error::external(format!("读取 {} 失败: {e}", entry.display())))?;
    lua.load(&src)
        .set_name(format!("@{}", entry.display()))
        .call(())
}

/// Luau 空表无法区分数组/对象；写出的存档中已知数组字段空时规范为 []。
const ARRAY_FIELDS: &[&str] = &[
    "event_log", "battle_events", "killed_hexes", "deployed_platoons", "support_pending",
    "passengers", "kills", "blast", "targets", "killed_units", "damaged_units", "aa_shots",
    "obstacles", "forests", "buildings", "water", "roads", "groups", "cargo", "cells",
    "path", "accepts", "ai_roles", "effects", "enemy_units",
    "ai_cells", "player_cells", "player_cols", "ai_cols",
];
/// 值为数组的映射字段（team → Vec）。
const VALUE_ARRAY_MAPS: &[&str] = &["notices", "deploy_regions"];

fn fix_arrays(v: &mut serde_json::Value) {
    fix_at(v, "");
}

fn fix_at(v: &mut serde_json::Value, path: &str) {
    match v {
        serde_json::Value::Object(m) => {
            for (k, val) in m.iter_mut() {
                let sub = format!("{path}.{k}");
                let is_array_field = ARRAY_FIELDS.contains(&k.as_str())
                    // fog.terrain 是 Vec<Hex>；map.terrain 是对象
                    || (k == "terrain" && path.ends_with(".fog"))
                    // custom.elevations 是 Vec<(c,r,e)>；map.elevations 是对象
                    || (k == "elevations" && path.ends_with(".custom"));
                if is_array_field {
                    if let serde_json::Value::Object(empty) = val {
                        if empty.is_empty() {
                            *val = serde_json::Value::Array(Vec::new());
                            continue;
                        }
                    }
                }
                if VALUE_ARRAY_MAPS.contains(&k.as_str()) {
                    if let serde_json::Value::Object(inner) = val {
                        for (_, item) in inner.iter_mut() {
                            if let serde_json::Value::Object(empty) = item {
                                if empty.is_empty() {
                                    *item = serde_json::Value::Array(Vec::new());
                                }
                            }
                            fix_at(item, &sub);
                        }
                        continue;
                    }
                }
                // vis_cache: team → [turn, BTreeSet]；空集合在索引 1
                if k == "vis_cache" {
                    if let serde_json::Value::Object(inner) = val {
                        for (_, item) in inner.iter_mut() {
                            if let serde_json::Value::Array(pair) = item {
                                if let Some(second) = pair.get_mut(1) {
                                    if let serde_json::Value::Object(empty) = second {
                                        if empty.is_empty() {
                                            *second = serde_json::Value::Array(Vec::new());
                                        }
                                    }
                                }
                            }
                        }
                        continue;
                    }
                }
                fix_at(val, &sub);
            }
        }
        serde_json::Value::Array(a) => {
            for (i, val) in a.iter_mut().enumerate() {
                fix_at(val, &format!("{path}[{i}]"));
            }
        }
        _ => {}
    }
}

/// 把 mlua 的 null（LightUserData 空指针）递归替换为 nil：
/// JSON null 在 Luau 侧应表现为键缺失，与 serde Option 语义一致。
fn sanitize(value: Value) -> LuaResult<Value> {
    if let Value::Table(t) = &value {
        let pairs: Vec<(Value, Value)> = t.clone().pairs::<Value, Value>().collect::<LuaResult<_>>()?;
        for (k, v) in pairs {
            if v.is_null() {
                t.set(k, Value::Nil)?;
            } else if matches!(v, Value::Table(_)) {
                let cleaned = sanitize(v)?;
                t.set(k, cleaned)?;
            }
        }
    }
    Ok(value)
}

/// Luau 没有内建 require；实现点分模块名 → game/<path>.luau 的加载器。
fn install_require(lua: &Lua, game_dir: &Path) -> LuaResult<()> {
    let dir = game_dir.to_path_buf();
    let cache = lua.create_table()?;
    let require = lua.create_function(move |lua, name: String| {
        if let Some(cached) = cache.get::<Option<Value>>(name.as_str())? {
            return Ok(cached);
        }
        let rel = name.replace('.', "/");
        let candidates = [
            dir.join(format!("{rel}.luau")),
            dir.join(format!("{rel}/init.luau")),
        ];
        let path = candidates.iter().find(|p| p.exists()).ok_or_else(|| {
            mlua::Error::external(format!("模块 {name} 未找到（{}）", dir.display()))
        })?;
        let src = std::fs::read_to_string(path)
            .map_err(|e| mlua::Error::external(format!("读取 {path:?} 失败: {e}")))?;
        let chunk = lua.load(&src).set_name(format!("@{name}"));
        let result = chunk.call::<Value>(())?;
        let result = if matches!(result, Value::Nil) { Value::Boolean(true) } else { result };
        cache.set(name.as_str(), result.clone())?;
        Ok(result)
    })?;
    lua.globals().set("require", require)?;
    Ok(())
}

/// 宿主基础 API：日志、数据目录、JSON 编解码、文件读取（内容加载用）。
fn install_host_api(lua: &Lua, root: &Path, manifest: &GameManifest) -> LuaResult<()> {
    let host = lua.create_table()?;

    let log = lua.create_function(|_, msg: String| {
        eprintln!("[game] {msg}");
        Ok(())
    })?;
    host.set("log", log)?;

    // 数据根目录（units/ maps/ assets/ 的父目录），由启动器解析后传入。
    let root = root.to_path_buf();
    host.set("data_root", root.to_string_lossy().to_string())?;
    // 通用游戏清单：脚本可以完全不读 LBO_* 环境变量，只读 host.game。
    host.set("game", lua.to_value(&manifest.to_lua_config())?)?;
    host.set("config", lua.to_value(&manifest.to_lua_config())?)?;
    host.set("host_abi", crate::game::HOST_ABI)?;
    // 保留 LBO 的旧启动变量；新游戏应优先使用 host.game.start。
    host.set("ai_choice", std::env::var("LBO_AI").unwrap_or_else(|_| manifest.start.ai.clone().unwrap_or_else(|| "v2".into())))?;
    host.set("start_op", std::env::var("LBO_START_OP").unwrap_or_else(|_| manifest.start.op.clone().unwrap_or_else(|| "menu".into())))?;
    let _ = host.set("debug_ai", std::env::var("LBO_DEBUG_AI").is_ok());
    host.set("start_seed", std::env::var("LBO_START_SEED").ok().and_then(|s| s.parse::<u64>().ok()).or(manifest.start.seed).unwrap_or(42))?;

    let root2 = root.clone();
    let root3 = root.clone();
    let read_file = lua.create_function(move |_, path: String| {
        let p = if Path::new(&path).is_absolute() {
            PathBuf::from(&path)
        } else {
            PathBuf::from(&root2).join(&path)
        };
        std::fs::read_to_string(&p).map_err(|e| mlua::Error::external(format!("读取 {p:?}: {e}")))
    })?;
    host.set("read_file", read_file)?;

    let list_dir = lua.create_function(move |lua, path: String| {
        let p = if Path::new(&path).is_absolute() {
            PathBuf::from(&path)
        } else {
            PathBuf::from(&root).join(&path)
        };
        let mut out = Vec::new();
        let rd = std::fs::read_dir(&p).map_err(|e| mlua::Error::external(format!("列目录 {p:?}: {e}")))?;
        for entry in rd.flatten() {
            out.push(entry.file_name().to_string_lossy().to_string());
        }
        out.sort();
        lua.to_value(&out)
    })?;
    host.set("list_dir", list_dir)?;

    let write_file = lua.create_function(move |_, (path, content): (String, String)| {
        let p = if Path::new(&path).is_absolute() {
            PathBuf::from(&path)
        } else {
            PathBuf::from(&root3).join(&path)
        };
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| mlua::Error::external(format!("创建目录 {parent:?}: {e}")))?;
        }
        std::fs::write(&p, content)
            .map_err(|e| mlua::Error::external(format!("写入 {p:?}: {e}")))
    })?;
    host.set("write_file", write_file)?;

    let json_decode = lua.create_function(|lua, text: String| {
        let v: serde_json::Value = serde_json::from_str(&text)
            .map_err(|e| mlua::Error::external(format!("JSON 解析: {e}")))?;
        sanitize(lua.to_value(&v)?)
    })?;
    host.set("json_decode", json_decode)?;

    let json_encode = lua.create_function(|lua, v: Value| {
        let mut j: serde_json::Value = lua.from_value(v)?;
        fix_arrays(&mut j);
        serde_json::to_string(&j).map_err(|e| mlua::Error::external(e.to_string()))
    })?;
    host.set("json_encode", json_encode)?;

    lua.globals().set("host", host)?;
    Ok(())
}