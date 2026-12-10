//! 批量算子：宿主每回合以大数组一次性调用，减少跨语言往返。
//!
//! 全部输入/输出均为 serde 友好的纯数据结构（可直接 JSON 化，
//! 或后续映射为 Luau 原生表）。单个算子函数同样公开（见各模块）。

use crate::grid::Grid;
use crate::hex::Hex;
use crate::path::{MoverCaps, Occupancy};
use crate::vision::{self, Observer, VisionResult, VisionTarget};
use std::collections::{BTreeMap, BTreeSet};

// ---------------------------------------------------------------------------
// 可达范围
// ---------------------------------------------------------------------------

/// 单个移动者的可达查询。`caps = None` 时与旧实现的 `mover = None` 一致
/// （不做水域/楼房/空中层判定，按地面非车辆成本）。
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct ReachableRequest {
    pub from: Hex,
    pub budget: i32,
    #[serde(default)]
    pub caps: Option<MoverCaps>,
}

/// 可达结果：格子集合（不含起点，按坐标排序）与每格最大剩余行动力（半点）。
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct ReachableResult {
    pub hexes: Vec<Hex>,
    pub remaining_half: BTreeMap<Hex, i32>,
}

/// 批量可达范围（Dijkstra，半点预算）。
pub fn batch_reachable(
    grid: &Grid,
    requests: &[ReachableRequest],
    occupancy: &Occupancy,
) -> Vec<ReachableResult> {
    requests
        .iter()
        .map(|r| {
            let remaining_half = grid.reachable_costs_ex(
                &occupancy.ground,
                &occupancy.air,
                r.from,
                r.budget,
                r.caps.as_ref(),
            );
            ReachableResult {
                hexes: remaining_half.keys().copied().collect(),
                remaining_half,
            }
        })
        .collect()
}

// ---------------------------------------------------------------------------
// 路径规划
// ---------------------------------------------------------------------------

/// 单条路径规划请求。`threat` 为调用方预计算的每格危险度
/// （仅 `avoid_threats` 时读取；见 `Grid::plan_move`）。
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct PlanMoveRequest {
    pub from: Hex,
    pub target: Hex,
    pub budget: i32,
    #[serde(default)]
    pub caps: Option<MoverCaps>,
    #[serde(default)]
    pub avoid_threats: bool,
    #[serde(default)]
    pub threat: BTreeMap<Hex, f32>,
}

/// 批量路径规划：path[0] == from；目标不可达时尽可能接近目标。
pub fn batch_plan_move(
    grid: &Grid,
    requests: &[PlanMoveRequest],
    occupancy: &Occupancy,
) -> Vec<Vec<Hex>> {
    requests
        .iter()
        .map(|r| {
            grid.plan_move(
                &occupancy.ground,
                &occupancy.air,
                r.from,
                r.target,
                r.budget,
                r.caps.as_ref(),
                r.avoid_threats,
                &r.threat,
            )
        })
        .collect()
}

// ---------------------------------------------------------------------------
// 视线
// ---------------------------------------------------------------------------

/// 一对格子（几何 LOS）。
#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub struct LosPair {
    pub from: Hex,
    pub to: Hex,
}

/// 批量几何视线（岩石/楼房/烟雾内部遮挡 + 缝隙判定；端点格不阻挡）。
pub fn batch_los(grid: &Grid, pairs: &[LosPair], smoke: &BTreeMap<Hex, i32>) -> Vec<bool> {
    let blockers = grid.blocker_set(smoke);
    pairs
        .iter()
        .map(|p| grid.has_los_with_blockers(p.from, p.to, &blockers))
        .collect()
}

/// 一条直射视线请求（统一海拔模型；两端按观察者有效海拔）。
#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub struct DirectLosRequest {
    pub attacker: Observer,
    pub attacker_h: Hex,
    pub target: Observer,
    pub target_h: Hex,
}

/// 批量直射视线（射击海拔模型：烟雾/森林/岩石/楼房中间格 +1）。
pub fn batch_direct_los(
    grid: &Grid,
    smoke: &BTreeMap<Hex, i32>,
    requests: &[DirectLosRequest],
) -> Vec<bool> {
    requests
        .iter()
        .map(|r| vision::direct_los_ok(grid, smoke, &r.attacker, r.attacker_h, &r.target, r.target_h))
        .collect()
}

// ---------------------------------------------------------------------------
// 视野
// ---------------------------------------------------------------------------

/// 批量视野输入：全部观察者（含双方）、烟雾层、目标描述符、接触发现。
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct VisionInput {
    pub observers: Vec<Observer>,
    #[serde(default)]
    pub smoke: BTreeMap<Hex, i32>,
    /// 格 → 目标（地面优先、其次空中，由调用方合并）。
    #[serde(default)]
    pub targets: BTreeMap<Hex, VisionTarget>,
    /// 阵营 → 接触发现的格集合。
    #[serde(default)]
    pub contact: BTreeMap<u8, BTreeSet<Hex>>,
    /// 需要计算视野的阵营列表。
    pub sides: Vec<u8>,
}

/// 批量视野：每阵营一份可见格集合（含分层迷雾距离数据）。
pub fn batch_vision(grid: &Grid, input: &VisionInput) -> BTreeMap<u8, VisionResult> {
    let empty = BTreeSet::new();
    input
        .sides
        .iter()
        .map(|side| {
            let contact = input.contact.get(side).unwrap_or(&empty);
            (
                *side,
                vision::vision(grid, &input.smoke, &input.observers, *side, &input.targets, contact),
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hex;
    use crate::vision::SightBand;

    #[test]
    fn batch_reachable_matches_single() {
        let mut grid = Grid::new(12, 8);
        grid.add_forest(3, 3);
        for c in 1..=6 {
            grid.add_road(c, 4);
        }
        let occ = Occupancy::default();
        let caps = MoverCaps { air: false, vehicle: true, foot: false, side: 0, stack_layers: false };
        let reqs = vec![
            ReachableRequest { from: hex::axial_from_offset(0, 4), budget: 3, caps: Some(caps) },
            ReachableRequest { from: hex::axial_from_offset(2, 3), budget: 2, caps: None },
        ];
        let out = batch_reachable(&grid, &reqs, &occ);
        for (r, o) in reqs.iter().zip(&out) {
            let single = grid.reachable_hexes_ex(
                &occ.ground,
                &occ.air,
                r.from,
                r.budget,
                r.caps.as_ref(),
            );
            let mut sorted = single.clone();
            sorted.sort();
            assert_eq!(o.hexes, sorted);
            for h in &o.hexes {
                assert!(o.remaining_half.contains_key(h));
            }
        }
        // JSON 往返
        let j = serde_json::to_string(&out).unwrap();
        let back: Vec<ReachableResult> = serde_json::from_str(&j).unwrap();
        assert_eq!(back.len(), out.len());
        assert_eq!(back[0].hexes, out[0].hexes);
    }

    #[test]
    fn batch_plan_and_los() {
        let mut grid = Grid::new(12, 8);
        grid.add_obstacle(3, 3);
        let occ = Occupancy::default();
        let reqs = vec![PlanMoveRequest {
            from: hex::axial_from_offset(1, 3),
            target: hex::axial_from_offset(6, 3),
            budget: 6,
            caps: None,
            avoid_threats: false,
            threat: BTreeMap::new(),
        }];
        let paths = batch_plan_move(&grid, &reqs, &occ);
        assert_eq!(paths[0][0], reqs[0].from);
        assert_eq!(*paths[0].last().unwrap(), reqs[0].target);

        let smoke = BTreeMap::new();
        let pairs = vec![
            LosPair { from: hex::axial_from_offset(1, 3), to: hex::axial_from_offset(5, 3) },
            LosPair { from: hex::axial_from_offset(1, 3), to: hex::axial_from_offset(2, 3) },
        ];
        let los = batch_los(&grid, &pairs, &smoke);
        assert_eq!(los, vec![false, true]);
    }

    #[test]
    fn batch_vision_two_sides() {
        let grid = Grid::new(12, 8);
        let a = Observer { pos: hex::axial_from_offset(2, 3), side: 0, sight: 4, air: false, rooftop: false };
        let b = Observer { pos: hex::axial_from_offset(6, 3), side: 1, sight: 4, air: false, rooftop: false };
        let mut targets = BTreeMap::new();
        targets.insert(b.pos, VisionTarget { side: 1, rooftop: false, concealment: 1, cover_concealment: None });
        targets.insert(a.pos, VisionTarget { side: 0, rooftop: false, concealment: 1, cover_concealment: None });
        let input = VisionInput {
            observers: vec![a, b],
            smoke: BTreeMap::new(),
            targets,
            contact: BTreeMap::new(),
            sides: vec![0, 1],
        };
        let out = batch_vision(&grid, &input);
        assert!(out[&0].enemy_units.contains(&b.pos));
        assert!(out[&1].enemy_units.contains(&a.pos));
        assert!(!out[&0].enemy_units.contains(&a.pos));
        // JSON 往返（u8 键 → 字符串键）
        let j = serde_json::to_string(&input).unwrap();
        let back: VisionInput = serde_json::from_str(&j).unwrap();
        assert_eq!(back.sides, vec![0, 1]);
        let _ = SightBand::Ground1;
    }
}