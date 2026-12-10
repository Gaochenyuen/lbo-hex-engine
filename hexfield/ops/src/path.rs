//! 移动通行判定、可达范围（Dijkstra/半点预算）与路径规划。
//!
//! 基础算法与旧参考实现一致。占用以「格 → 阵营 id (u8)」的通用映射传入；
//! 移动者能力以 `MoverCaps` 描述（仅携带算法实际读取的标志）。地面层与
//! 空中层默认沿用旧规则；`stack_layers` 可开启两层自由同格（游戏按需启用）。

use crate::grid::{Grid, TerrainFlags};
use crate::hex::Hex;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// 移动者能力描述：仅携带通行/成本算法实际读取的标志。
/// - `air`：空中层——地形不限、不受海拔落差限制、每格固定 2 半点；
///   只受同层空中占用限制，地面单位（无论阵营）不阻挡空中移动。
/// - `vehicle`：车辆类——道路 0.5 成本。
/// - `foot`：步兵类——可进入楼房。
/// - `stack_layers`：允许空中移动进入有地面单位的格（地面单位不阻挡空中）。
///   默认 false 保持旧行为；游戏可按规则开启。
/// - `side`：阵营 id，仅在 `stack_layers == false` 时用于敌方地面占用判定。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct MoverCaps {
    #[serde(default)]
    pub air: bool,
    #[serde(default)]
    pub vehicle: bool,
    #[serde(default)]
    pub foot: bool,
    #[serde(default)]
    pub side: u8,
    #[serde(default)]
    pub stack_layers: bool,
}

/// 双层占用：格 → 阵营 id。地面层与空中层分开（同格可各有 1 个单位）。
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Occupancy {
    #[serde(default)]
    pub ground: BTreeMap<Hex, u8>,
    #[serde(default)]
    pub air: BTreeMap<Hex, u8>,
}

impl Grid {
    /// 能否进入 h 格（兼容入口，不含空中层占用信息，等同空 air）。
    /// 需要精确判断空中单位能否通行时请用 can_step_into_ex。
    pub fn can_step_into(
        &self,
        h: Hex,
        ground: &BTreeMap<Hex, u8>,
        mover: Option<&MoverCaps>,
    ) -> bool {
        self.can_step_into_ex(h, ground, &BTreeMap::new(), mover)
    }

    /// 与 can_step_into 同义，但额外接收空中层占用 air。
    ///
    /// 空中单位的通行规则：
    /// - 地形不限（可飞越岩石/森林/楼房/水域）；
    /// - 同层不重叠：不能进入已有空中单位的格；
    /// - `stack_layers == true` 时，地面单位无论阵营都可同格停留；
    ///   否则沿用旧规则，不能飞入敌方地面单位所在格。
    pub fn can_step_into_ex(
        &self,
        h: Hex,
        ground: &BTreeMap<Hex, u8>,
        air: &BTreeMap<Hex, u8>,
        mover: Option<&MoverCaps>,
    ) -> bool {
        if !self.contains(h) {
            return false;
        }
        if let Some(m) = mover {
            if m.air {
                // 空中层：不能与其它空中单位同格
                if air.contains_key(&h) {
                    return false;
                }
                if m.stack_layers {
                    return true; // 地面单位（任意阵营）不阻挡
                }
                // 兼容旧规则：不能飞入敌方地面单位所在格。
                if let Some(occ) = ground.get(&h) {
                    if *occ != m.side {
                        return false;
                    }
                }
                return true; // 其余地形对空中单位不限
            }
            if self.has_flag(h, TerrainFlags::WATER) {
                return false; // 水域：陆军单位不可进入
            }
            if self.has_flag(h, TerrainFlags::BUILDING) && !m.foot {
                return false; // 楼房：只有步兵类能进入
            }
        }
        !self.has_flag(h, TerrainFlags::OBSTACLE) && !ground.contains_key(&h)
    }

    /// 该格是否不可通过：有岩石或被占用（占用以通用格集合传入）。
    pub fn is_blocked(&self, h: Hex, occupied: &BTreeSet<Hex>) -> bool {
        self.has_flag(h, TerrainFlags::OBSTACLE) || occupied.contains(&h)
    }

    /// 从 start 出发、最多 budget 点行动力内能到达的全部格子（不含起点）。
    /// 森林每格消耗 2 点行动力；剩余 1 点时可向上取整进入最后一格（进入后止步）。
    pub fn reachable_hexes(
        &self,
        ground: &BTreeMap<Hex, u8>,
        start: Hex,
        budget: i32,
        mover: Option<&MoverCaps>,
    ) -> Vec<Hex> {
        self.reachable_hexes_ex(ground, &BTreeMap::new(), start, budget, mover)
    }

    /// 与 reachable_hexes 同义，但额外接收空中层占用 air，
    /// 使空中单位的可达范围与真实移动规则一致。
    pub fn reachable_hexes_ex(
        &self,
        ground: &BTreeMap<Hex, u8>,
        air: &BTreeMap<Hex, u8>,
        start: Hex,
        budget: i32,
        mover: Option<&MoverCaps>,
    ) -> Vec<Hex> {
        let best = self.reachable_best(ground, air, start, budget, mover);
        best.keys().filter(|h| **h != start).copied().collect()
    }

    /// 与 reachable_hexes_ex 同一内核，但返回每格到达时的最大剩余行动力
    /// （半点；不含起点）。供批量 API 输出成本信息。
    pub fn reachable_costs_ex(
        &self,
        ground: &BTreeMap<Hex, u8>,
        air: &BTreeMap<Hex, u8>,
        start: Hex,
        budget: i32,
        mover: Option<&MoverCaps>,
    ) -> BTreeMap<Hex, i32> {
        let mut best = self.reachable_best(ground, air, start, budget, mover);
        best.remove(&start);
        best
    }

    /// 可达性内核：best[h] = 到达 h 时的最大剩余行动力（半点；-1 = 未到达）。
    fn reachable_best(
        &self,
        ground: &BTreeMap<Hex, u8>,
        air: &BTreeMap<Hex, u8>,
        start: Hex,
        budget: i32,
        mover: Option<&MoverCaps>,
    ) -> BTreeMap<Hex, i32> {
        let air_mover = mover.map(|m| m.air).unwrap_or(false);
        let vehicle = mover.map(|m| m.vehicle).unwrap_or(false);
        // 行动力以半点为内部单位（2 半 = 1 点），以支持道路 0.5 成本。
        let budget_half = budget.saturating_mul(2);
        let mut best: BTreeMap<Hex, i32> = BTreeMap::new();
        let mut queue: VecDeque<(Hex, i32)> = VecDeque::new();
        best.insert(start, budget_half);
        queue.push_back((start, budget_half));
        while let Some((h, rem)) = queue.pop_front() {
            if rem <= 0 {
                continue;
            }
            for n in h.neighbors() {
                if !air_mover && !self.elevation_step_ok(h, n) {
                    continue; // 地面单位相邻格海拔落差 > 1：路线不可通行
                }
                if !self.can_step_into_ex(n, ground, air, mover) {
                    continue;
                }
                let cost = if air_mover {
                    2
                } else {
                    self.move_cost_half(n, vehicle)
                };
                let mut new_rem = rem - cost;
                if new_rem < 0 {
                    // 向上取整：剩任意余量（含 0.5 点）也能进入最后一格（进入后即止步）
                    if rem >= 1 {
                        new_rem = 0;
                    } else {
                        continue;
                    }
                }
                if new_rem > best.get(&n).copied().unwrap_or(-1) {
                    best.insert(n, new_rem);
                    queue.push_back((n, new_rem));
                }
            }
        }
        best
    }

    /// 规划从 start 向 target 的移动，最多消耗 budget 点行动力。
    /// 返回路径，path[0] == start。目标不可达（或行动力不够）时尽可能接近目标。
    ///
    /// `avoid_threats = true` 时，在同样接近目标的前提下优先选择更安全的路线。
    /// 危险度由调用方预计算为每格数值 `danger`（旧实现的 danger_at 依赖具体
    /// 兵种火力规则，属游戏内容，故外置为输入；同一 mover 的每格危险度与路径无关）。
    pub fn plan_move(
        &self,
        ground: &BTreeMap<Hex, u8>,
        air: &BTreeMap<Hex, u8>,
        start: Hex,
        target: Hex,
        budget: i32,
        mover: Option<&MoverCaps>,
        avoid_threats: bool,
        danger: &BTreeMap<Hex, f32>,
    ) -> Vec<Hex> {
        let air_mover = mover.map(|m| m.air).unwrap_or(false);
        let vehicle = mover.map(|m| m.vehicle).unwrap_or(false);
        // 行动力以半点为内部单位（2 半 = 1 点），以支持道路 0.5 成本。
        let budget_half = budget.saturating_mul(2);
        // best[h] = 到达 h 时的最大剩余行动力（半点；-1 = 未到达）
        let mut best: BTreeMap<Hex, i32> = BTreeMap::new();
        let mut prev: BTreeMap<Hex, Hex> = BTreeMap::new();
        let mut danger_acc: BTreeMap<Hex, f32> = BTreeMap::new();
        let mut queue: VecDeque<Hex> = VecDeque::new();
        best.insert(start, budget_half);
        danger_acc.insert(start, 0.0);
        queue.push_back(start);
        while let Some(h) = queue.pop_front() {
            let rem = best[&h];
            if rem <= 0 {
                continue;
            }
            for n in h.neighbors() {
                if !air_mover && !self.elevation_step_ok(h, n) {
                    continue; // 地面单位相邻格海拔落差 > 1：路线不可通行
                }
                if !self.can_step_into_ex(n, ground, air, mover) {
                    continue;
                }
                let cost = if air_mover {
                    2
                } else {
                    self.move_cost_half(n, vehicle)
                };
                let mut new_rem = rem - cost;
                if new_rem < 0 {
                    if rem >= 1 {
                        new_rem = 0;
                    } else {
                        continue;
                    }
                }
                if new_rem <= best.get(&n).copied().unwrap_or(-1) {
                    continue;
                }
                let extra = if avoid_threats && mover.is_some() {
                    danger.get(&n).copied().unwrap_or(0.0)
                } else {
                    0.0
                };
                best.insert(n, new_rem);
                prev.insert(n, h);
                danger_acc.insert(n, danger_acc[&h] + extra);
                queue.push_back(n);
            }
        }

        // 最优终点：优先离目标更近（权重 100 主导），其次路径总危险度更小，
        // 再次剩余行动力更多（便于移动后攻击）。
        let mut best_end = start;
        let mut best_score = f32::INFINITY;
        for (h, rem) in &best {
            let score =
                Hex::distance(*h, target) as f32 * 100.0 + danger_acc[h] - (*rem as f32) * 0.5;
            if score < best_score {
                best_score = score;
                best_end = *h;
            }
        }

        // 重建路径
        let mut path = vec![best_end];
        while let Some(&p) = prev.get(path.last().unwrap()) {
            path.push(p);
        }
        path.reverse();
        path
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hex;

    fn vehicle(side: u8) -> MoverCaps {
        MoverCaps { air: false, vehicle: true, foot: false, side, stack_layers: false }
    }

    fn foot(side: u8) -> MoverCaps {
        MoverCaps { air: false, vehicle: false, foot: true, side, stack_layers: false }
    }

    fn air(side: u8) -> MoverCaps {
        MoverCaps { air: true, vehicle: false, foot: false, side, stack_layers: false }
    }

    fn air_stack(side: u8) -> MoverCaps {
        MoverCaps { air: true, vehicle: false, foot: false, side, stack_layers: true }
    }

    #[test]
    fn test_forest_move_cost() {
        let mut map = Grid::new(15, 9);
        for (c, r) in [(2, 3), (3, 3), (4, 3)] {
            map.add_forest(c, r);
        }
        let units: BTreeMap<Hex, u8> = BTreeMap::new();
        let start = hex::axial_from_offset(1, 3);
        // 2 点行动力：只能进 1 格森林
        let r2 = map.reachable_hexes(&units, start, 2, None);
        assert!(r2.contains(&hex::axial_from_offset(2, 3)));
        assert!(!r2.contains(&hex::axial_from_offset(3, 3)));
        // 3 点行动力（向上取整）：可走 2 格森林
        let r3 = map.reachable_hexes(&units, start, 3, None);
        assert!(r3.contains(&hex::axial_from_offset(2, 3)));
        assert!(r3.contains(&hex::axial_from_offset(3, 3)));
        assert!(!r3.contains(&hex::axial_from_offset(4, 3)));
        // 5 点行动力：可走 3 格森林
        let r5 = map.reachable_hexes(&units, start, 5, None);
        assert!(r5.contains(&hex::axial_from_offset(4, 3)));
        // 普通地形不受影响：1 点行动力/格
        assert!(r3.contains(&hex::axial_from_offset(1, 4)));
        assert!(r3.contains(&hex::axial_from_offset(1, 2)));
    }

    #[test]
    fn test_road_vehicle_half_cost() {
        let mut map = Grid::new(20, 6);
        for c in 1..=8 {
            map.add_road(c, 2);
        }
        let start = hex::axial_from_offset(0, 2);
        let units: BTreeMap<Hex, u8> = BTreeMap::new();
        // 车辆：行动力 3 → 沿道路可走 6 格（每格 0.5）
        let tank = vehicle(0);
        let reach = map.reachable_hexes(&units, start, 3, Some(&tank));
        assert!(reach.contains(&hex::axial_from_offset(6, 2)), "车辆沿道路可走 6 格");
        assert!(!reach.contains(&hex::axial_from_offset(7, 2)), "车辆沿道路最多 6 格");
        // 半行动点成本
        assert_eq!(map.move_cost_half(hex::axial_from_offset(1, 2), true), 1);
        assert_eq!(map.move_cost_half(hex::axial_from_offset(1, 2), false), 2);
        assert_eq!(map.move_cost_half(hex::axial_from_offset(1, 3), true), 2);
        // 非车辆（行动力 1）在道路上仍只走 1 格
        let inf = foot(0);
        let r2 = map.reachable_hexes(&units, start, 1, Some(&inf));
        assert!(r2.contains(&hex::axial_from_offset(1, 2)));
        assert!(!r2.contains(&hex::axial_from_offset(2, 2)), "步兵道路仍 1 格/行动力");
        // 森林成本仍为 2（半行动点 4），车辆道路叠加森林也不打折
        let mut m2 = Grid::new(20, 6);
        m2.add_road(2, 2);
        m2.add_forest(2, 2);
        assert_eq!(m2.move_cost_half(hex::axial_from_offset(2, 2), true), 4);
    }

    #[test]
    fn test_building_foot_only() {
        let mut map = Grid::new(15, 9);
        map.add_building(3, 3);
        let units: BTreeMap<Hex, u8> = BTreeMap::new();
        let start = hex::axial_from_offset(2, 3);
        // 车辆不能进入楼房
        let tank = vehicle(0);
        let r = map.reachable_hexes(&units, start, 3, Some(&tank));
        assert!(!r.contains(&hex::axial_from_offset(3, 3)));
        // 步兵可以进入楼房
        let inf = foot(0);
        let r2 = map.reachable_hexes(&units, start, 3, Some(&inf));
        assert!(r2.contains(&hex::axial_from_offset(3, 3)));
        // 空中单位不受楼房限制
        let heli = air(0);
        let r4 = map.reachable_hexes(&units, start, 8, Some(&heli));
        assert!(r4.contains(&hex::axial_from_offset(3, 3)));
        // 森林 + 楼房组合：车辆不能进楼房但可进森林
        map.add_forest(2, 4);
        let r5 = map.reachable_hexes(&units, start, 3, Some(&tank));
        assert!(r5.contains(&hex::axial_from_offset(2, 4)));
    }

    /// 兼容模式（stack_layers=false）：空中单位避开已有空中单位与敌方地面单位，
    /// 但可飞越己方地面单位。
    #[test]
    fn test_air_path_avoids_occupied_hexes() {
        let map = Grid::new(15, 9);
        let start = hex::axial_from_offset(0, 4);
        let heli = air(0);
        let mut air_occ: BTreeMap<Hex, u8> = BTreeMap::new();
        air_occ.insert(start, 0);

        // 正东 (1,4) 有一架己方空中单位：路径不得穿过它
        let air_blk = hex::axial_from_offset(1, 4);
        air_occ.insert(air_blk, 0);
        let target = hex::axial_from_offset(3, 4);
        let path = map.plan_move(
            &BTreeMap::new(),
            &air_occ,
            start,
            target,
            8,
            Some(&heli),
            false,
            &BTreeMap::new(),
        );
        assert!(!path.contains(&air_blk), "空中路径不应穿过已有空中单位所在格：{:?}", path);

        // 敌方地面单位所在格不可飞入（兼容旧规则）
        let empty_air = BTreeMap::new();
        let mut units: BTreeMap<Hex, u8> = BTreeMap::new();
        let enemy_hex = hex::axial_from_offset(1, 4);
        units.insert(enemy_hex, 1);
        let path2 = map.plan_move(
            &units,
            &empty_air,
            start,
            target,
            8,
            Some(&heli),
            false,
            &BTreeMap::new(),
        );
        assert!(!path2.contains(&enemy_hex), "兼容模式不应飞入敌方地面单位格：{:?}", path2);

        // 己方地面单位可以飞越
        let mut units3: BTreeMap<Hex, u8> = BTreeMap::new();
        let friend_hex = hex::axial_from_offset(1, 4);
        units3.insert(friend_hex, 0);
        let path3 = map.plan_move(
            &units3,
            &empty_air,
            start,
            target,
            8,
            Some(&heli),
            false,
            &BTreeMap::new(),
        );
        assert!(path3.contains(&friend_hex), "兼容模式应可飞越己方地面单位：{:?}", path3);
    }

    /// 开启 stack_layers 后：空中单位可停在任意地面单位（不分阵营）上方；
    /// 地面单位本来就不受空中单位阻挡。
    #[test]
    fn test_air_and_ground_layers_can_stack_when_enabled() {
        let map = Grid::new(15, 9);
        let start = hex::axial_from_offset(0, 4);
        let target = hex::axial_from_offset(3, 4);
        let heli = air_stack(0);
        let empty_air = BTreeMap::new();

        for (side, label) in [(1u8, "敌方"), (0u8, "己方")] {
            let mut units: BTreeMap<Hex, u8> = BTreeMap::new();
            let ground_hex = hex::axial_from_offset(1, 4);
            units.insert(ground_hex, side);
            let path = map.plan_move(
                &units,
                &empty_air,
                start,
                target,
                8,
                Some(&heli),
                false,
                &BTreeMap::new(),
            );
            assert!(path.contains(&ground_hex), "空中路径不应被{label}地面单位阻挡：{:?}", path);
        }

        let mut air_occ: BTreeMap<Hex, u8> = BTreeMap::new();
        let air_hex = hex::axial_from_offset(1, 4);
        air_occ.insert(air_hex, 1);
        let path = map.plan_move(
            &BTreeMap::new(),
            &air_occ,
            start,
            target,
            8,
            Some(&foot(0)),
            false,
            &BTreeMap::new(),
        );
        assert!(path.contains(&air_hex), "地面路径不应被空中单位阻挡：{:?}", path);
    }

    /// 海拔移动：相邻格落差 > 1 不可通行；允许分成多步累计爬升/下降。
    #[test]
    fn test_elevation_step_limit_in_pathfinding() {
        let mut map = Grid::new(12, 5);
        let start = hex::axial_from_offset(0, 2);
        let units: BTreeMap<Hex, u8> = BTreeMap::new();
        let inf = foot(0);

        // (1,2) 比起点高 2 级：一步不可达
        map.add_elevation(1, 2, 2);
        let reach = map.reachable_hexes(&units, start, 4, Some(&inf));
        assert!(!reach.contains(&hex::axial_from_offset(1, 2)));
        assert!(!map.elevation_step_ok(start, hex::axial_from_offset(1, 2)));

        // 改成每步 +1：(0,2)0 → (1,2)1 → (2,2)2 → (3,2)3 可累计爬升 3 级
        map.add_elevation(1, 2, 1);
        map.add_elevation(2, 2, 2);
        map.add_elevation(3, 2, 3);
        let reach = map.reachable_hexes(&units, start, 3, Some(&inf));
        assert!(reach.contains(&hex::axial_from_offset(3, 2)));
        let path = map.plan_move(
            &units,
            &BTreeMap::new(),
            start,
            hex::axial_from_offset(3, 2),
            3,
            Some(&inf),
            false,
            &BTreeMap::new(),
        );
        assert_eq!(path.last().copied(), Some(hex::axial_from_offset(3, 2)));
        for w in path.windows(2) {
            assert!(map.elevation_step_ok(w[0], w[1]));
        }

        // 空中单位不受海拔落差限制：可一步飞上 +2 断崖
        map.set_elevation(hex::axial_from_offset(1, 2), 2);
        let flyer = air(0);
        let air_reach = map.reachable_hexes(&units, start, 1, Some(&flyer));
        assert!(air_reach.contains(&hex::axial_from_offset(1, 2)));
        let air_path = map.plan_move(
            &units,
            &BTreeMap::new(),
            start,
            hex::axial_from_offset(1, 2),
            1,
            Some(&flyer),
            false,
            &BTreeMap::new(),
        );
        assert_eq!(air_path.last().copied(), Some(hex::axial_from_offset(1, 2)));
    }

    #[test]
    fn test_is_blocked_and_water() {
        let mut m = Grid::new(8, 6);
        m.add_obstacle(2, 2);
        m.add_water(3, 2);
        let rock = hex::axial_from_offset(2, 2);
        let water = hex::axial_from_offset(3, 2);
        let mut occ = BTreeSet::new();
        occ.insert(hex::axial_from_offset(4, 2));
        assert!(m.is_blocked(rock, &occ));
        assert!(m.is_blocked(hex::axial_from_offset(4, 2), &occ));
        assert!(!m.is_blocked(water, &occ));
        // 水域：地面（含车辆/步兵）不可进入，空中可进入
        assert!(!m.can_step_into(water, &BTreeMap::new(), Some(&foot(0))));
        assert!(!m.can_step_into(water, &BTreeMap::new(), Some(&vehicle(0))));
        assert!(m.can_step_into(water, &BTreeMap::new(), Some(&air(0))));
        // mover = None：不做水域/楼房限制（与旧实现一致）
        assert!(m.can_step_into(water, &BTreeMap::new(), None));
    }
}