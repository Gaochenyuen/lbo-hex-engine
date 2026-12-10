//! hexfield-ops → Luau 绑定。
//!
//! 约定：
//! - 每个算子接收**一个命名参数表**，返回 serde 值（mlua serde 转换）。
//! - Hex 一律 `"q,r"` 字符串（与状态 JSON 键一致）。
//! - smoke/occupancy/targets 等为 `"q,r"` 键的对象。
//! - RNG 状态表 {seed:[32], stream, word_pos} 原地更新（与旧存档格式一致）。

use hexfield_ops::{batch, grid, grid::Grid, hex::Hex, path, rng::Rng, search, vision};
use mlua::{Lua, LuaSerdeExt, Result as LuaResult, Table, Value};
use serde::{de::DeserializeOwned, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub fn register_ops(lua: &Lua) -> LuaResult<()> {
    let ops = lua.create_table()?;
    register_hex(lua, &ops)?;
    register_grid(lua, &ops)?;
    register_path(lua, &ops)?;
    register_los(lua, &ops)?;
    register_vision(lua, &ops)?;
    register_batch(lua, &ops)?;
    register_rng(lua, &ops)?;
    register_search(lua, &ops)?;
    lua.globals().set("ops", ops)?;
    Ok(())
}

/// 注册「单表入参 → serde 出参」算子。
fn reg<I, O>(lua: &Lua, t: &Table, name: &str, f: fn(I) -> O) -> LuaResult<()>
where
    I: DeserializeOwned + 'static,
    O: Serialize + 'static,
{
    let func = lua.create_function(move |lua, arg: Value| {
        let input: I = lua.from_value(arg)?;
        let out = f(input);
        lua.to_value(&out)
    })?;
    t.set(name, func)
}

fn sub(lua: &Lua, ops: &Table, name: &str) -> LuaResult<Table> {
    let t = lua.create_table()?;
    ops.set(name, &t)?;
    Ok(t)
}

// ---------------------------------------------------------------------------
// hex
// ---------------------------------------------------------------------------

fn register_hex(lua: &Lua, ops: &Table) -> LuaResult<()> {
    let hex = sub(lua, ops, "hex")?;

    let distance = lua.create_function(|_, (q1, r1, q2, r2): (i32, i32, i32, i32)| {
        Ok(Hex::new(q1, r1).distance(Hex::new(q2, r2)))
    })?;
    hex.set("distance", distance)?;

    let neighbors = lua.create_function(|lua, (q, r): (i32, i32)| {
        let ns = Hex::new(q, r).neighbors();
        let out: Vec<String> = ns.iter().map(|h| format!("{},{}", h.q, h.r)).collect();
        lua.to_value(&out)
    })?;
    hex.set("neighbors", neighbors)?;

    let to_offset = lua.create_function(|_, (q, r): (i32, i32)| {
        Ok(hexfield_ops::hex::offset_from_axial(Hex::new(q, r)))
    })?;
    hex.set("to_offset", to_offset)?;

    let from_offset = lua.create_function(|_, (col, row): (i32, i32)| {
        let h = hexfield_ops::hex::axial_from_offset(col, row);
        Ok((h.q, h.r))
    })?;
    hex.set("from_offset", from_offset)?;

    let label = lua.create_function(|_, (q, r): (i32, i32)| {
        Ok(hexfield_ops::hex::hex_label(Hex::new(q, r)))
    })?;
    hex.set("label", label)?;

    let parse_label = lua.create_function(|lua, text: String| {
        let opt = hexfield_ops::hex::parse_label(&text).map(|h| (h.q, h.r));
        lua.to_value(&opt)
    })?;
    hex.set("parse_label", parse_label)?;
    Ok(())
}

// ---------------------------------------------------------------------------
// grid
// ---------------------------------------------------------------------------

#[derive(serde::Deserialize)]
struct GridHex {
    grid: Grid,
    hex: Hex,
}
#[derive(serde::Deserialize)]
struct GridPair {
    grid: Grid,
    from: Hex,
    to: Hex,
}
#[derive(serde::Deserialize)]
struct GridOnly {
    grid: Grid,
}
#[derive(serde::Deserialize)]
struct CostHalf {
    grid: Grid,
    hex: Hex,
    vehicle: bool,
}
#[derive(serde::Deserialize)]
struct HasFlag {
    grid: Grid,
    hex: Hex,
    flag: String,
}

fn flag_by_name(name: &str) -> Option<grid::TerrainFlags> {
    use grid::TerrainFlags as F;
    Some(match name {
        "obstacle" => F::OBSTACLE,
        "forest" => F::FOREST,
        "building" => F::BUILDING,
        "water" => F::WATER,
        "road" => F::ROAD,
        "bridge" => F::BRIDGE,
        _ => return None,
    })
}

fn register_grid(lua: &Lua, ops: &Table) -> LuaResult<()> {
    let g = sub(lua, ops, "grid")?;

    let new = lua.create_function(|lua, (cols, rows): (i32, i32)| {
        lua.to_value(&Grid::new(cols, rows))
    })?;
    g.set("new", new)?;

    reg(lua, &g, "elevation_at", |a: GridHex| a.grid.elevation_at(a.hex))?;
    reg(lua, &g, "move_cost", |a: GridHex| a.grid.move_cost(a.hex))?;
    reg(lua, &g, "move_cost_half", |a: CostHalf| a.grid.move_cost_half(a.hex, a.vehicle))?;
    reg(lua, &g, "elevation_step_ok", |a: GridPair| a.grid.elevation_step_ok(a.from, a.to))?;
    reg(lua, &g, "contains", |a: GridHex| a.grid.contains(a.hex))?;
    reg(lua, &g, "bridge_hexes", |a: GridOnly| a.grid.bridge_hexes())?;
    reg(lua, &g, "flags_at", |a: GridHex| a.grid.flags_at(a.hex).0)?;

    let has_flag = lua.create_function(|lua, arg: Value| {
        let a: HasFlag = lua.from_value(arg)?;
        let flag = flag_by_name(&a.flag)
            .ok_or_else(|| mlua::Error::external(format!("未知地形标志 {}", a.flag)))?;
        Ok(a.grid.has_flag(a.hex, flag))
    })?;
    g.set("has_flag", has_flag)?;

    let normalize = lua.create_function(|lua, arg: Value| {
        let mut a: GridOnly = lua.from_value(arg)?;
        let n = a.grid.normalize_terrain_overlaps();
        let out = lua.to_value(&a.grid)?;
        Ok((out, n))
    })?;
    g.set("normalize", normalize)?;

    // 常量
    let consts = lua.create_table()?;
    consts.set("ELEV_MIN", grid::ELEV_MIN)?;
    consts.set("ELEV_MAX", grid::ELEV_MAX)?;
    consts.set("OBSTACLE", grid::TerrainFlags::OBSTACLE.0)?;
    consts.set("FOREST", grid::TerrainFlags::FOREST.0)?;
    consts.set("BUILDING", grid::TerrainFlags::BUILDING.0)?;
    consts.set("WATER", grid::TerrainFlags::WATER.0)?;
    consts.set("ROAD", grid::TerrainFlags::ROAD.0)?;
    consts.set("BRIDGE", grid::TerrainFlags::BRIDGE.0)?;
    g.set("flags", consts)?;
    Ok(())
}

// ---------------------------------------------------------------------------
// path
// ---------------------------------------------------------------------------

#[derive(serde::Deserialize)]
struct ReachableArgs {
    grid: Grid,
    from: Hex,
    budget: i32,
    #[serde(default)]
    caps: Option<path::MoverCaps>,
    #[serde(default)]
    occupancy: path::Occupancy,
}
#[derive(serde::Deserialize)]
struct PlanMoveArgs {
    grid: Grid,
    from: Hex,
    target: Hex,
    budget: i32,
    #[serde(default)]
    caps: Option<path::MoverCaps>,
    #[serde(default)]
    avoid_threats: bool,
    #[serde(default)]
    threat: BTreeMap<Hex, f32>,
    #[serde(default)]
    occupancy: path::Occupancy,
}
#[derive(serde::Deserialize)]
struct CanStepArgs {
    grid: Grid,
    hex: Hex,
    #[serde(default)]
    caps: Option<path::MoverCaps>,
    #[serde(default)]
    occupancy: path::Occupancy,
}

fn register_path(lua: &Lua, ops: &Table) -> LuaResult<()> {
    let p = sub(lua, ops, "path")?;
    reg(lua, &p, "reachable", |a: ReachableArgs| {
        let remaining = a.grid.reachable_costs_ex(
            &a.occupancy.ground, &a.occupancy.air, a.from, a.budget, a.caps.as_ref(),
        );
        batch::ReachableResult { hexes: remaining.keys().copied().collect(), remaining_half: remaining }
    })?;
    reg(lua, &p, "plan_move", |a: PlanMoveArgs| {
        a.grid.plan_move(
            &a.occupancy.ground, &a.occupancy.air, a.from, a.target, a.budget,
            a.caps.as_ref(), a.avoid_threats, &a.threat,
        )
    })?;
    reg(lua, &p, "can_step", |a: CanStepArgs| {
        a.grid.can_step_into_ex(a.hex, &a.occupancy.ground, &a.occupancy.air, a.caps.as_ref())
    })?;
    Ok(())
}

// ---------------------------------------------------------------------------
// los
// ---------------------------------------------------------------------------

#[derive(serde::Deserialize)]
struct LosArgs {
    grid: Grid,
    from: Hex,
    to: Hex,
    #[serde(default)]
    smoke: BTreeMap<Hex, i32>,
}
#[derive(serde::Deserialize)]
struct LosGeom {
    grid: Grid,
    from: Hex,
    to: Hex,
}

fn register_los(lua: &Lua, ops: &Table) -> LuaResult<()> {
    let l = sub(lua, ops, "los")?;
    reg(lua, &l, "has_los", |a: LosArgs| a.grid.has_los_ex(a.from, a.to, &a.smoke))?;
    reg(lua, &l, "line_cells", |a: LosGeom| a.grid.los_line_cells(a.from, a.to))?;
    reg(lua, &l, "elevation_blocks", |a: LosGeom| a.grid.elevation_blocks_los(a.from, a.to))?;
    reg(lua, &l, "forest_penalty", |a: LosGeom| a.grid.forest_penalty(a.from, a.to))?;
    reg(lua, &l, "blocker_set", |a: GridOnlySmoke| a.grid.blocker_set(&a.smoke))?;
    Ok(())
}

#[derive(serde::Deserialize)]
struct GridOnlySmoke {
    grid: Grid,
    #[serde(default)]
    smoke: BTreeMap<Hex, i32>,
}

// ---------------------------------------------------------------------------
// vision
// ---------------------------------------------------------------------------

#[derive(serde::Deserialize)]
struct ObserverArgs {
    grid: Grid,
    #[serde(default)]
    smoke: BTreeMap<Hex, i32>,
    observer: vision::Observer,
}
#[derive(serde::Deserialize)]
struct ObserverDistArgs {
    grid: Grid,
    #[serde(default)]
    smoke: BTreeMap<Hex, i32>,
    pos: Hex,
    elevation: i32,
    sight: i32,
}
#[derive(serde::Deserialize)]
struct VisionArgs {
    grid: Grid,
    #[serde(default)]
    smoke: BTreeMap<Hex, i32>,
    observers: Vec<vision::Observer>,
    side: u8,
    #[serde(default)]
    targets: BTreeMap<Hex, vision::VisionTarget>,
    #[serde(default)]
    contact: BTreeSet<Hex>,
}
#[derive(serde::Deserialize)]
struct DirectLosArgs {
    grid: Grid,
    #[serde(default)]
    smoke: BTreeMap<Hex, i32>,
    attacker: vision::Observer,
    attacker_h: Hex,
    target: vision::Observer,
    target_h: Hex,
}
#[derive(serde::Deserialize)]
struct LosBetweenArgs {
    grid: Grid,
    #[serde(default)]
    smoke: BTreeMap<Hex, i32>,
    from: Hex,
    to: Hex,
    #[serde(default)]
    from_observer: Option<vision::Observer>,
    #[serde(default)]
    to_observer: Option<vision::Observer>,
}
#[derive(serde::Deserialize)]
struct CellElevArgs {
    grid: Grid,
    #[serde(default)]
    smoke: BTreeMap<Hex, i32>,
    hex: Hex,
}
#[derive(serde::Deserialize)]
struct ObsElevArgs {
    grid: Grid,
    air: bool,
    rooftop: bool,
    hex: Hex,
}

fn register_vision(lua: &Lua, ops: &Table) -> LuaResult<()> {
    let v = sub(lua, ops, "vision")?;
    let detects = lua.create_function(|_, (vision, distance, concealment): (i32, i32, i32)| {
        Ok(vision::detects_ground(vision, distance, concealment))
    })?;
    v.set("detects_ground", detects)?;
    reg(lua, &v, "observer_elevation_at", |a: ObsElevArgs| {
        vision::observer_elevation_at(&a.grid, a.air, a.rooftop, a.hex)
    })?;
    reg(lua, &v, "shooting_cell_elevation", |a: CellElevArgs| {
        vision::shooting_cell_elevation(&a.grid, &a.smoke, a.hex)
    })?;
    reg(lua, &v, "vision_cell_elevation", |a: CellElevArgs| {
        vision::vision_cell_elevation(&a.grid, a.hex)
    })?;
    reg(lua, &v, "observer_distances", |a: ObserverDistArgs| {
        vision::observer_distances(&a.grid, &a.smoke, a.pos, a.elevation, a.sight)
    })?;
    reg(lua, &v, "unit_sight", |a: ObserverArgs| {
        vision::unit_sight(&a.grid, &a.smoke, &a.observer)
    })?;
    reg(lua, &v, "vision", |a: VisionArgs| {
        vision::vision(&a.grid, &a.smoke, &a.observers, a.side, &a.targets, &a.contact)
    })?;
    reg(lua, &v, "direct_los_ok", |a: DirectLosArgs| {
        vision::direct_los_ok(&a.grid, &a.smoke, &a.attacker, a.attacker_h, &a.target, a.target_h)
    })?;
    reg(lua, &v, "los_ok_between", |a: LosBetweenArgs| {
        vision::los_ok_between(&a.grid, &a.smoke, a.from, a.to, a.from_observer.as_ref(), a.to_observer.as_ref())
    })?;
    let consts = lua.create_table()?;
    consts.set("AIR_ELEVATION_BONUS", vision::AIR_ELEVATION_BONUS)?;
    consts.set("ROOFTOP_ELEVATION_BONUS", vision::ROOFTOP_ELEVATION_BONUS)?;
    consts.set("OBSTACLE_ELEVATION_BONUS", vision::OBSTACLE_ELEVATION_BONUS)?;
    v.set("consts", consts)?;
    Ok(())
}

// ---------------------------------------------------------------------------
// batch
// ---------------------------------------------------------------------------

#[derive(serde::Deserialize)]
struct BatchReachable {
    grid: Grid,
    requests: Vec<batch::ReachableRequest>,
    #[serde(default)]
    occupancy: path::Occupancy,
}
#[derive(serde::Deserialize)]
struct BatchPlan {
    grid: Grid,
    requests: Vec<batch::PlanMoveRequest>,
    #[serde(default)]
    occupancy: path::Occupancy,
}
#[derive(serde::Deserialize)]
struct BatchLos {
    grid: Grid,
    pairs: Vec<batch::LosPair>,
    #[serde(default)]
    smoke: BTreeMap<Hex, i32>,
}
#[derive(serde::Deserialize)]
struct BatchDirectLos {
    grid: Grid,
    #[serde(default)]
    smoke: BTreeMap<Hex, i32>,
    requests: Vec<batch::DirectLosRequest>,
}
#[derive(serde::Deserialize)]
struct BatchVision {
    grid: Grid,
    input: batch::VisionInput,
}

fn register_batch(lua: &Lua, ops: &Table) -> LuaResult<()> {
    let b = sub(lua, ops, "batch")?;
    reg(lua, &b, "reachable", |a: BatchReachable| {
        batch::batch_reachable(&a.grid, &a.requests, &a.occupancy)
    })?;
    reg(lua, &b, "plan_move", |a: BatchPlan| {
        batch::batch_plan_move(&a.grid, &a.requests, &a.occupancy)
    })?;
    reg(lua, &b, "los", |a: BatchLos| batch::batch_los(&a.grid, &a.pairs, &a.smoke))?;
    reg(lua, &b, "direct_los", |a: BatchDirectLos| {
        batch::batch_direct_los(&a.grid, &a.smoke, &a.requests)
    })?;
    reg(lua, &b, "vision", |a: BatchVision| batch::batch_vision(&a.grid, &a.input))?;
    Ok(())
}

// ---------------------------------------------------------------------------
// rng（状态表原地更新；serde 与旧存档 {seed, stream, word_pos} 兼容）
// ---------------------------------------------------------------------------

/// 从 Luau 状态表读 Rng，执行 f，把新状态写回同一张表。
fn with_rng<T>(lua: &Lua, state: &Table, f: impl FnOnce(&mut Rng) -> T) -> LuaResult<T> {
    let json = lua.from_value::<serde_json::Value>(Value::Table(state.clone()))?;
    let mut rng: Rng = serde_json::from_value(json)
        .map_err(|e| mlua::Error::external(format!("rng 状态无效: {e}")))?;
    let out = f(&mut rng);
    let json = serde_json::to_value(&rng).map_err(|e| mlua::Error::external(e.to_string()))?;
    let v = lua.to_value(&json)?;
    if let Value::Table(t) = v {
        for pair in t.pairs::<String, Value>() {
            let (k, val) = pair?;
            state.set(k, val)?;
        }
    }
    Ok(out)
}

fn register_rng(lua: &Lua, ops: &Table) -> LuaResult<()> {
    let r = sub(lua, ops, "rng")?;

    // 种子可为数值或十进制字符串（Luau f64 仅精确到 2^53；大种子用字符串）
    let new = lua.create_function(|lua, seed: Value| {
        let seed: u64 = match seed {
            Value::Integer(i) => i as u64,
            Value::Number(n) => n as u64,
            Value::String(s) => s.to_str()?.parse::<u64>()
                .map_err(|e| mlua::Error::external(format!("种子无效: {e}")))?,
            _ => return Err(mlua::Error::external("种子须为数值或十进制字符串")),
        };
        let rng = Rng::seed_from_u64(seed);
        let json = serde_json::to_value(&rng).map_err(|e| mlua::Error::external(e.to_string()))?;
        lua.to_value(&json)
    })?;
    r.set("new", new)?;

    // 区间抽样：类型必须与旧版调用一致（rand 0.8 按类型宽度采样）。
    macro_rules! range_fn {
        ($name:expr, $ty:ty) => {{
            let f = lua.create_function(|lua, (state, lo, hi): (Table, $ty, $ty)| {
                with_rng(lua, &state, |rng| rng.gen_range(lo..hi))
            })?;
            r.set($name, f)?;
        }};
    }
    range_fn!("range_i32", i32);
    range_fn!("range_u32", u32);
    range_fn!("range_usize", usize);
    range_fn!("range_i64", i64);
    range_fn!("range_u64", u64);
    range_fn!("range_f64", f64);

    macro_rules! gen_fn {
        ($name:expr, $ty:ty) => {{
            let f = lua.create_function(|lua, state: Table| {
                with_rng(lua, &state, |rng| rng.gen::<$ty>())
            })?;
            r.set($name, f)?;
        }};
    }
    gen_fn!("gen_bool", bool);
    gen_fn!("gen_f64", f64);
    gen_fn!("gen_f32", f32);
    gen_fn!("gen_u64", u64);
    gen_fn!("gen_u32", u32);
    gen_fn!("gen_i32", i32);

    let next_u32 = lua.create_function(|lua, state: Table| {
        with_rng(lua, &state, |rng| rand::RngCore::next_u32(rng))
    })?;
    r.set("next_u32", next_u32)?;
    let next_u64 = lua.create_function(|lua, state: Table| {
        with_rng(lua, &state, |rng| rand::RngCore::next_u64(rng))
    })?;
    r.set("next_u64", next_u64)?;

    // 洗牌：原地重排数组并更新状态。元素为任意 Luau 值。
    let shuffle = lua.create_function(|lua, (state, arr): (Table, Table)| {
        let mut items: Vec<Value> = Vec::new();
        for i in 1..=arr.len()? {
            items.push(arr.get(i)?);
        }
        with_rng(lua, &state, |rng| {
            use rand::seq::SliceRandom;
            items.shuffle(rng);
        })?;
        for (i, v) in items.into_iter().enumerate() {
            arr.set(i + 1, v)?;
        }
        Ok(())
    })?;
    r.set("shuffle", shuffle)?;
    Ok(())
}

// ---------------------------------------------------------------------------
// search
// ---------------------------------------------------------------------------

#[derive(serde::Deserialize)]
struct BeamArgs {
    candidates: Vec<search::Scored<serde_json::Value>>,
    width: usize,
}
#[derive(serde::Deserialize)]
struct InfluenceArgs {
    grid: Grid,
    sources: Vec<(Hex, i32)>,
}

fn register_search(lua: &Lua, ops: &Table) -> LuaResult<()> {
    let s = sub(lua, ops, "search")?;
    reg(lua, &s, "beam_select", |a: BeamArgs| {
        search::beam_select(a.candidates, a.width)
    })?;
    reg(lua, &s, "influence_map", |a: InfluenceArgs| {
        search::influence_map(&a.grid, &a.sources)
    })?;
    Ok(())
}