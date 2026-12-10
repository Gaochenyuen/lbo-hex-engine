//! 差分验证（differential oracle）：hexfield-ops 的通用算子 vs 旧参考实现。
//!
//! 旧仓库 /home/qiruigao/spearhead-regiments-codex 为**只读 oracle**：本 crate 通过
//! path 依赖引用其 content/rules crate（default-features = false，不依赖 bevy），
//! 在双方实现上构造等价输入并逐项比较输出。
//!
//! 覆盖：
//! - move_cost / move_cost_half / elevation_at / elevation_step_ok
//! - bridge_hexes / los_line_cells / elevation_blocks_los / forest_penalty
//! - has_los_ex / blocker_set / has_los_with_blockers
//! - reachable_hexes / reachable_hexes_ex / plan_move（含 avoid_threats 危险度路线）
//! - observer_distances（经单观察者 GameState.vision 的 dist 映射）
//! - unit_sight 分档 / vision(team) 聚合（terrain/enemy_units/dist，含接触发现）
//! - unit_elevation_at / shooting_cell_elevation / vision_cell_elevation
//! - direct_los_ok / los_ok_between
//! - ChaCha12 随机流（gen_range/gen/shuffle）与 serde 存档双向兼容
//!
//! 运行：`cargo run --release`（在本目录内）。

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use rand::seq::SliceRandom;
use rand::{Rng, SeedableRng};
use rand_chacha::ChaCha12Rng;

use spearhead_regiments::game::{GameState, SightBand as OldSightBand};
use spearhead_regiments::hex::{self as old_hex, Hex as OldHex};
use spearhead_regiments::map::GameMap;
use spearhead_regiments::unit::{Team, Unit, UnitKind};

use hexfield_ops::grid::{Grid, TerrainFlags};
use hexfield_ops::hex::Hex;
use hexfield_ops::path::{MoverCaps, Occupancy};
use hexfield_ops::vision::{self as ops_vision, Observer, SightBand, VisionTarget};
use hexfield_ops::Rng as OpsRng;

fn side_of(team: Team) -> u8 {
    match team {
        Team::Player => 0,
        Team::Ai => 1,
    }
}

fn to_new(h: OldHex) -> Hex {
    Hex::new(h.q, h.r)
}

fn caps_of(u: &Unit) -> MoverCaps {
    MoverCaps {
        air: u.kind.is_air(),
        vehicle: u.kind.is_vehicle(),
        foot: u.kind.is_foot(),
        side: side_of(u.team),
        stack_layers: false,
    }
}

fn observer_of(g: &GameState, u: &Unit) -> Observer {
    Observer {
        pos: to_new(u.pos),
        side: side_of(u.team),
        sight: g.vision_of(u),
        air: u.kind.is_air(),
        rooftop: u.rooftop,
    }
}

fn ground_kinds() -> [UnitKind; 3] {
    [UnitKind::Tank, UnitKind::AaInfantry, UnitKind::bunker_grenade_squad()]
}

fn air_kinds() -> [UnitKind; 3] {
    [UnitKind::AttackHeli, UnitKind::Drone, UnitKind::TransportHeli]
}

struct World {
    old: GameMap,
    new: Grid,
    smoke: BTreeMap<OldHex, i32>,
    smoke_new: BTreeMap<Hex, i32>,
    units: BTreeMap<OldHex, Unit>,
    air_units: BTreeMap<OldHex, Unit>,
    occ: Occupancy,
}

fn rand_hex(rng: &mut ChaCha12Rng, cols: i32, rows: i32) -> OldHex {
    old_hex::axial_from_offset(rng.gen_range(0..cols), rng.gen_range(0..rows))
}

/// 生成随机小地图 + 烟雾 + 双层占用（双方表示逐格等价）。
fn gen_world(rng: &mut ChaCha12Rng) -> World {
    let cols = rng.gen_range(6..15);
    let rows = rng.gen_range(5..11);
    let mut old = GameMap::new(cols, rows);
    let mut new = Grid::new(cols, rows);
    for c in 0..cols {
        for r in 0..rows {
            let h = old_hex::axial_from_offset(c, r);
            let hn = to_new(h);
            if rng.gen_range(0..100) < 8 {
                old.add_obstacle(c, r);
                new.add_flag(hn, TerrainFlags::OBSTACLE);
            }
            if rng.gen_range(0..100) < 15 {
                old.add_forest(c, r);
                new.add_flag(hn, TerrainFlags::FOREST);
            }
            if rng.gen_range(0..100) < 8 {
                old.add_building(c, r);
                new.add_flag(hn, TerrainFlags::BUILDING);
            }
            if rng.gen_range(0..100) < 12 {
                old.add_water(c, r);
                new.add_flag(hn, TerrainFlags::WATER);
            }
            if rng.gen_range(0..100) < 15 {
                old.add_road(c, r);
                new.add_flag(hn, TerrainFlags::ROAD);
            }
            if rng.gen_range(0..100) < 30 {
                let e = rng.gen_range(-2..=5);
                old.set_elevation(h, e);
                new.set_elevation(hn, e);
            }
        }
    }
    let mut smoke = BTreeMap::new();
    for _ in 0..rng.gen_range(0..5) {
        smoke.insert(rand_hex(rng, cols, rows), 2);
    }
    let smoke_new: BTreeMap<Hex, i32> = smoke.iter().map(|(h, v)| (to_new(*h), *v)).collect();

    let mut units: BTreeMap<OldHex, Unit> = BTreeMap::new();
    let mut air_units: BTreeMap<OldHex, Unit> = BTreeMap::new();
    let mut occ = Occupancy::default();
    let n_ground = rng.gen_range(0..7);
    for _ in 0..n_ground {
        let h = rand_hex(rng, cols, rows);
        if units.contains_key(&h) {
            continue;
        }
        let kinds = ground_kinds();
        let kind = kinds[rng.gen_range(0..kinds.len())];
        let team = if rng.gen::<bool>() { Team::Player } else { Team::Ai };
        let mut u = Unit::new(kind, team, h);
        u.rooftop = rng.gen_range(0..100) < 20;
        occ.ground.insert(to_new(h), side_of(team));
        units.insert(h, u);
    }
    let n_air = rng.gen_range(0..4);
    for _ in 0..n_air {
        let h = rand_hex(rng, cols, rows);
        if air_units.contains_key(&h) {
            continue;
        }
        let kinds = air_kinds();
        let kind = kinds[rng.gen_range(0..kinds.len())];
        let team = if rng.gen::<bool>() { Team::Player } else { Team::Ai };
        let u = Unit::new(kind, team, h);
        occ.air.insert(to_new(h), side_of(team));
        air_units.insert(h, u);
    }
    World { old, new, smoke, smoke_new, units, air_units, occ }
}

/// 旧 danger_at 的等价外置计算（火力规则属游戏内容，故在 oracle 侧复算）。
fn danger_map(w: &World, mover: &Unit) -> BTreeMap<Hex, f32> {
    let mut out = BTreeMap::new();
    let night = w.old.time_of_day.is_night();
    for c in 0..w.old.cols {
        for r in 0..w.old.rows {
            let h = old_hex::axial_from_offset(c, r);
            let mut d = 0.0f32;
            for u in w.units.values().chain(w.air_units.values()) {
                if u.team == mover.team {
                    continue;
                }
                if OldHex::distance(u.pos, h) <= u.eff_range_at(night) && u.can_damage(mover) {
                    d += 1.0;
                }
            }
            out.insert(to_new(h), d);
        }
    }
    out
}

fn check_geometry(w: &World, rng: &mut ChaCha12Rng, round: usize) {
    // 每格成本 / 海拔
    for c in 0..w.old.cols {
        for r in 0..w.old.rows {
            let h = old_hex::axial_from_offset(c, r);
            let hn = to_new(h);
            assert_eq!(w.old.move_cost(h), w.new.move_cost(hn), "move_cost r{round} {h:?}");
            for v in [false, true] {
                assert_eq!(
                    w.old.move_cost_half(h, v),
                    w.new.move_cost_half(hn, v),
                    "move_cost_half r{round} {h:?} vehicle={v}"
                );
            }
            assert_eq!(w.old.elevation_at(h), w.new.elevation_at(hn), "elevation r{round} {h:?}");
        }
    }
    // 相邻格海拔通行 + 随机对
    for _ in 0..60 {
        let a = rand_hex(rng, w.old.cols, w.old.rows);
        let b = rand_hex(rng, w.old.cols, w.old.rows);
        assert_eq!(
            w.old.elevation_step_ok(a, b),
            w.new.elevation_step_ok(to_new(a), to_new(b)),
            "elevation_step_ok r{round} {a:?}->{b:?}"
        );
    }
    // 桥梁识别
    let b_old: Vec<Hex> = w.old.bridge_hexes().into_iter().map(to_new).collect();
    assert_eq!(b_old, w.new.bridge_hexes(), "bridge_hexes r{round}");

    // LOS 系列
    let blockers_old = w.old.blocker_set(&w.smoke);
    let blockers_new = w.new.blocker_set(&w.smoke_new);
    let bo: HashSet<Hex> = blockers_old.iter().copied().map(to_new).collect();
    assert_eq!(bo, blockers_new, "blocker_set r{round}");
    for _ in 0..60 {
        let a = rand_hex(rng, w.old.cols, w.old.rows);
        let b = rand_hex(rng, w.old.cols, w.old.rows);
        let (an, bn) = (to_new(a), to_new(b));
        let line_old: Vec<Hex> = w.old.los_line_cells(a, b).into_iter().map(to_new).collect();
        assert_eq!(line_old, w.new.los_line_cells(an, bn), "los_line_cells r{round} {a:?}->{b:?}");
        assert_eq!(
            w.old.elevation_blocks_los(a, b),
            w.new.elevation_blocks_los(an, bn),
            "elevation_blocks_los r{round} {a:?}->{b:?}"
        );
        assert_eq!(
            w.old.forest_penalty(a, b),
            w.new.forest_penalty(an, bn),
            "forest_penalty r{round} {a:?}->{b:?}"
        );
        assert_eq!(
            w.old.has_los_ex(a, b, &w.smoke),
            w.new.has_los_ex(an, bn, &w.smoke_new),
            "has_los_ex r{round} {a:?}->{b:?}"
        );
        assert_eq!(
            w.old.has_los_with_blockers(a, b, &blockers_old),
            w.new.has_los_with_blockers(an, bn, &blockers_new),
            "has_los_with_blockers r{round} {a:?}->{b:?}"
        );
    }
}

fn check_movement(w: &World, rng: &mut ChaCha12Rng, round: usize) {
    let all_units: Vec<Unit> = w.units.values().chain(w.air_units.values()).cloned().collect();
    for q in 0..12 {
        let start = rand_hex(rng, w.old.cols, w.old.rows);
        let target = rand_hex(rng, w.old.cols, w.old.rows);
        let budget = rng.gen_range(0..9);
        let mover: Option<Unit> = if all_units.is_empty() || rng.gen_range(0..4) == 0 {
            None
        } else {
            Some(all_units[rng.gen_range(0..all_units.len())].clone())
        };
        let caps = mover.as_ref().map(caps_of);
        let (sn, tn) = (to_new(start), to_new(target));

        // reachable_hexes（无空中层）
        let mut r_old: Vec<Hex> = w
            .old
            .reachable_hexes(&w.units, start, budget, mover.as_ref())
            .into_iter()
            .map(to_new)
            .collect();
        let mut r_new = w.new.reachable_hexes(&w.occ.ground, sn, budget, caps.as_ref());
        r_old.sort();
        r_new.sort();
        assert_eq!(r_old, r_new, "reachable_hexes r{round} q{q} start={start:?} b={budget} mover={mover:?}");

        // reachable_hexes_ex（含空中层）
        let mut r_old: Vec<Hex> = w
            .old
            .reachable_hexes_ex(&w.units, &w.air_units, start, budget, mover.as_ref())
            .into_iter()
            .map(to_new)
            .collect();
        let mut r_new =
            w.new.reachable_hexes_ex(&w.occ.ground, &w.occ.air, sn, budget, caps.as_ref());
        r_old.sort();
        r_new.sort();
        assert_eq!(r_old, r_new, "reachable_hexes_ex r{round} q{q} start={start:?} b={budget} mover={mover:?}");

        // plan_move（无危险度）
        let p_old: Vec<Hex> = w
            .old
            .plan_move(&w.units, &w.air_units, start, target, budget, mover.clone(), false)
            .into_iter()
            .map(to_new)
            .collect();
        let p_new = w.new.plan_move(
            &w.occ.ground,
            &w.occ.air,
            sn,
            tn,
            budget,
            caps.as_ref(),
            false,
            &BTreeMap::new(),
        );
        assert_eq!(p_old, p_new, "plan_move r{round} q{q} {start:?}->{target:?} b={budget} mover={mover:?}");

        // plan_move（avoid_threats：危险度图由 oracle 按旧 danger_at 公式复算）
        if let Some(m) = mover.as_ref() {
            let danger = danger_map(w, m);
            let p_old: Vec<Hex> = w
                .old
                .plan_move(&w.units, &w.air_units, start, target, budget, mover.clone(), true)
                .into_iter()
                .map(to_new)
                .collect();
            let p_new = w.new.plan_move(
                &w.occ.ground,
                &w.occ.air,
                sn,
                tn,
                budget,
                caps.as_ref(),
                true,
                &danger,
            );
            assert_eq!(p_old, p_new, "plan_move(avoid) r{round} q{q} {start:?}->{target:?} mover={mover:?}");
        }
    }
}

fn band_old_to_new(b: OldSightBand) -> SightBand {
    match b {
        OldSightBand::Ground1 => SightBand::Ground1,
        OldSightBand::Ground2 => SightBand::Ground2,
        OldSightBand::Ground4 => SightBand::Ground4,
    }
}

fn sorted_dist(m: &HashMap<OldHex, (i32, i32)>) -> BTreeMap<Hex, (i32, i32)> {
    m.iter().map(|(h, v)| (to_new(*h), *v)).collect()
}

fn check_vision(w: &World, rng: &mut ChaCha12Rng, round: usize) {
    let mut g = GameState::new_seeded(0x5EED + round as u64);
    g.map = w.old.clone();
    g.smoke = w.smoke.clone();
    g.units = w.units.clone();
    g.air_units = w.air_units.clone();
    // 随机接触发现
    let mut contact_player: BTreeSet<OldHex> = BTreeSet::new();
    for _ in 0..rng.gen_range(0..4) {
        contact_player.insert(rand_hex(rng, w.old.cols, w.old.rows));
    }
    g.revealed_by_contact.insert(Team::Player, contact_player.clone());
    let contact_new: BTreeSet<Hex> = contact_player.iter().copied().map(to_new).collect();

    // 每格射击/视野海拔
    for c in 0..w.old.cols {
        for r in 0..w.old.rows {
            let h = old_hex::axial_from_offset(c, r);
            let hn = to_new(h);
            assert_eq!(
                g.shooting_cell_elevation(h),
                ops_vision::shooting_cell_elevation(&w.new, &w.smoke_new, hn),
                "shooting_cell_elevation r{round} {h:?}"
            );
            assert_eq!(
                g.vision_cell_elevation(h),
                ops_vision::vision_cell_elevation(&w.new, hn),
                "vision_cell_elevation r{round} {h:?}"
            );
        }
    }

    let all_units: Vec<Unit> = w.units.values().chain(w.air_units.values()).cloned().collect();
    let observers: Vec<Observer> = all_units.iter().map(|u| observer_of(&g, u)).collect();

    // 目标描述符（unit_at：地面优先，其次空中）
    let mut targets: BTreeMap<Hex, VisionTarget> = BTreeMap::new();
    for (h, u) in w.units.iter().chain(w.air_units.iter()) {
        targets.entry(to_new(*h)).or_insert(VisionTarget {
            side: side_of(u.team),
            rooftop: u.rooftop,
            concealment: u.kind.concealment(),
            cover_concealment: u.kind.rules().cover_concealment,
        });
    }

    for u in &all_units {
        // 有效海拔（任意格）
        for _ in 0..6 {
            let h = rand_hex(rng, w.old.cols, w.old.rows);
            assert_eq!(
                g.unit_elevation_at(u, h),
                ops_vision::observer_elevation_at(&w.new, u.kind.is_air(), u.rooftop, to_new(h)),
                "unit_elevation_at r{round} {u:?} {h:?}"
            );
        }

        // 单观察者状态：observer_distances（经 vision.dist）与 unit_sight
        let mut g1 = g.clone();
        g1.units.clear();
        g1.air_units.clear();
        if u.kind.is_air() {
            g1.air_units.insert(u.pos, u.clone());
        } else {
            g1.units.insert(u.pos, u.clone());
        }
        let v = g1.vision_of(u);
        let old_dist = sorted_dist(&g1.vision(u.team).dist);
        let new_dist = ops_vision::observer_distances(
            &w.new,
            &w.smoke_new,
            to_new(u.pos),
            g.unit_elevation(u),
            v,
        );
        let new_dist_v: BTreeMap<Hex, (i32, i32)> =
            new_dist.iter().map(|(h, d)| (*h, (*d, v))).collect();
        assert_eq!(old_dist, new_dist_v, "observer_distances r{round} u={u:?} v={v}");

        let old_sight: BTreeMap<Hex, SightBand> = g1
            .unit_sight(u)
            .into_iter()
            .map(|(h, b)| (to_new(h), band_old_to_new(b)))
            .collect();
        let new_sight = ops_vision::unit_sight(&w.new, &w.smoke_new, &observer_of(&g, u));
        assert_eq!(old_sight, new_sight, "unit_sight r{round} u={u:?}");
    }

    // 双方完整视野聚合
    for team in [Team::Player, Team::Ai] {
        let old_v = g.vision(team);
        let contact = if team == Team::Player { &contact_new } else { &BTreeSet::new() };
        let new_v = ops_vision::vision(
            &w.new,
            &w.smoke_new,
            &observers,
            side_of(team),
            &targets,
            contact,
        );
        let old_terrain: BTreeSet<Hex> = old_v.terrain.iter().copied().map(to_new).collect();
        let old_enemies: BTreeSet<Hex> = old_v.enemy_units.iter().copied().map(to_new).collect();
        assert_eq!(old_terrain, new_v.terrain, "vision.terrain r{round} team={team:?}");
        assert_eq!(old_enemies, new_v.enemy_units, "vision.enemy_units r{round} team={team:?}");
        assert_eq!(sorted_dist(&old_v.dist), new_v.dist, "vision.dist r{round} team={team:?}");
    }

    // 直射 LOS（统一海拔模型）
    if all_units.len() >= 2 {
        for _ in 0..30 {
            let a = &all_units[rng.gen_range(0..all_units.len())];
            let t = &all_units[rng.gen_range(0..all_units.len())];
            let ok_old = g.direct_los_ok(a, a.pos, t, t.pos);
            let ok_new = ops_vision::direct_los_ok(
                &w.new,
                &w.smoke_new,
                &observer_of(&g, a),
                to_new(a.pos),
                &observer_of(&g, t),
                to_new(t.pos),
            );
            assert_eq!(ok_old, ok_new, "direct_los_ok r{round} {:?}->{:?}", a.pos, t.pos);
        }
    }
    // 裸端点预览 LOS
    for _ in 0..30 {
        let a = rand_hex(rng, w.old.cols, w.old.rows);
        let b = rand_hex(rng, w.old.cols, w.old.rows);
        let oa = g.unit_at(a).map(|u| observer_of(&g, u));
        let ob = g.unit_at(b).map(|u| observer_of(&g, u));
        assert_eq!(
            g.los_ok_between(a, b),
            ops_vision::los_ok_between(&w.new, &w.smoke_new, to_new(a), to_new(b), oa.as_ref(), ob.as_ref()),
            "los_ok_between r{round} {a:?}->{b:?}"
        );
    }
}

fn check_rng() {
    for seed in [0u64, 1, 42, 99, 0xDEAD_BEEF, u64::MAX] {
        let mut old = ChaCha12Rng::seed_from_u64(seed);
        let mut new = OpsRng::seed_from_u64(seed);
        for i in 0..300 {
            assert_eq!(old.gen_range(0..100), new.gen_range(0..100), "gen_range i32 seed={seed} i={i}");
            assert_eq!(
                old.gen_range(0..100000u32),
                new.gen_range(0..100000u32),
                "gen_range u32 seed={seed} i={i}"
            );
            let n = 1 + (i % 17);
            assert_eq!(
                old.gen_range(0..n),
                new.gen_range(0..n),
                "gen_range usize seed={seed} i={i}"
            );
            assert_eq!(
                old.gen::<f64>().to_bits(),
                new.gen::<f64>().to_bits(),
                "gen f64 seed={seed} i={i}"
            );
            assert_eq!(
                old.gen::<f32>().to_bits(),
                new.gen::<f32>().to_bits(),
                "gen f32 seed={seed} i={i}"
            );
            assert_eq!(old.gen::<bool>(), new.gen::<bool>(), "gen bool seed={seed} i={i}");
            assert_eq!(old.gen::<u64>(), new.gen::<u64>(), "gen u64 seed={seed} i={i}");
            let mut va: Vec<i32> = (0..20).collect();
            let mut vb = va.clone();
            va.shuffle(&mut old);
            vb.shuffle(&mut new);
            assert_eq!(va, vb, "shuffle seed={seed} i={i}");
        }
        // serde 存档双向兼容：旧 → 新 继续抽样一致
        let json = serde_json::to_string(&old).unwrap();
        let mut resumed: OpsRng = serde_json::from_str(&json).unwrap();
        for i in 0..100 {
            assert_eq!(old.gen_range(0..100), resumed.gen_range(0..100), "resume old->new seed={seed} i={i}");
        }
        // 新 → 旧
        let json = serde_json::to_string(&resumed).unwrap();
        let mut old2: ChaCha12Rng = serde_json::from_str(&json).unwrap();
        for i in 0..100 {
            assert_eq!(resumed.gen_range(0..100), old2.gen_range(0..100), "resume new->old seed={seed} i={i}");
        }
    }
    println!("rng: OK (6 seeds × 300 mixed draws + serde round-trips)");
}

mod dump;

fn main() {
    // 旧 content 目录解析（只读 oracle）；dump 模式也需要先设置。
    std::env::set_var("SPEARHEAD_DATA_ROOT", std::env::var("LBO_ORACLE_ROOT").unwrap_or_else(|_| "/home/qiruigao/spearhead-regiments-codex".into()));
    if std::env::args().any(|a| a == "--dump-maps") {
        println!("{}", serde_json::to_string(&dump::dump_maps()).unwrap());
        return;
    }
    if std::env::args().any(|a| a == "--dump-catalog") {
        println!("{}", serde_json::to_string(&dump::dump_catalog()).unwrap());
        return;
    }
    spearhead_regiments::initialize_content();

    let mut rng = ChaCha12Rng::seed_from_u64(0xC0FFEE_1234);
    let rounds = 200;
    for round in 0..rounds {
        let w = gen_world(&mut rng);
        check_geometry(&w, &mut rng, round);
        check_movement(&w, &mut rng, round);
        check_vision(&w, &mut rng, round);
        if round % 10 == 9 {
            println!("round {}/{} OK", round + 1, rounds);
        }
    }
    check_rng();
    println!("ALL ORACLE CHECKS PASSED ({rounds} random worlds)");
}