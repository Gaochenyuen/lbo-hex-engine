//! 视野与射击视线：统一"有效海拔"模型。
//!
//! - 观察者有效海拔 = 地面海拔 + 空中 +3 / 屋顶 +1；
//! - 射击 LOS 中间格：烟雾/森林/岩石/楼房 = 地面 +1；
//! - 视野中间格：岩石/楼房 = 地面 +1（可见但不可穿透）；
//!   森林/烟雾不抬升海拔，只增加穿透步耗（每格 2 步）。
//!
//! 阵营以通用 `side: u8` 表示；目标的隐蔽值等内容由调用方以描述符传入。

use crate::grid::{Grid, TerrainFlags};
use crate::hex::Hex;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap};

/// 空中单位相对所在格地面的海拔加成。
pub const AIR_ELEVATION_BONUS: i32 = 3;
/// 屋顶单位相对所在格地面的海拔加成。
pub const ROOFTOP_ELEVATION_BONUS: i32 = 1;
/// 射击 LOS 中，烟雾/森林/岩石/楼房所在格相对地面的海拔加成。
pub const OBSTACLE_ELEVATION_BONUS: i32 = 1;

/// 发现判定：BFS 路程 ≤ 视野/隐蔽值。
pub fn detects_ground(vision: i32, distance: i32, concealment: i32) -> bool {
    distance <= vision / concealment
}

/// 观察者描述符：位置、阵营、视野值与海拔相关能力。
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Observer {
    pub pos: Hex,
    pub side: u8,
    /// 视野值（调用方按昼夜等规则预先折算）。
    pub sight: i32,
    /// 空中层：有效海拔 +3。
    #[serde(default)]
    pub air: bool,
    /// 屋顶状态：位于楼房格时有效海拔 +1。
    #[serde(default)]
    pub rooftop: bool,
}

/// 观察者在 `h` 处的有效海拔：地面海拔 + 空中 +3 / 屋顶 +1。
/// 站在烟雾、森林、岩石、楼房中时**不**获得地貌的 +1（障碍加成只用于中间格）。
pub fn observer_elevation_at(grid: &Grid, air: bool, rooftop: bool, h: Hex) -> i32 {
    let base = grid.elevation_at(h);
    if air {
        base + AIR_ELEVATION_BONUS
    } else if rooftop && grid.has_flag(h, TerrainFlags::BUILDING) {
        base + ROOFTOP_ELEVATION_BONUS
    } else {
        base
    }
}

impl Observer {
    /// 观察者在 `h` 处的有效海拔。
    pub fn elevation_at(&self, grid: &Grid, h: Hex) -> i32 {
        observer_elevation_at(grid, self.air, self.rooftop, h)
    }

    /// 观察者在其当前所在格的有效海拔。
    pub fn elevation(&self, grid: &Grid) -> i32 {
        self.elevation_at(grid, self.pos)
    }
}

/// 计算**射击 LOS** 时，某格作为"中间格"的有效海拔：
/// 烟雾/森林/岩石/楼房视为地面海拔 +1 的障碍，其余格取地面海拔。
pub fn shooting_cell_elevation(grid: &Grid, smoke: &BTreeMap<Hex, i32>, h: Hex) -> i32 {
    let f = grid.flags_at(h);
    let obstacle = f.contains(TerrainFlags::OBSTACLE)
        || f.contains(TerrainFlags::BUILDING)
        || f.contains(TerrainFlags::FOREST)
        || smoke.contains_key(&h);
    grid.elevation_at(h)
        + if obstacle {
            OBSTACLE_ELEVATION_BONUS
        } else {
            0
        }
}

/// 计算**视野**时，某格作为"中间格"的有效海拔：
/// 岩石/楼房视为地面海拔 +1 的障碍；森林/烟雾不抬升海拔，只增加穿透步耗。
pub fn vision_cell_elevation(grid: &Grid, h: Hex) -> i32 {
    let f = grid.flags_at(h);
    let obstacle = f.contains(TerrainFlags::OBSTACLE) || f.contains(TerrainFlags::BUILDING);
    grid.elevation_at(h)
        + if obstacle {
            OBSTACLE_ELEVATION_BONUS
        } else {
            0
        }
}

/// 沿两格中心连线判定视线是否通畅：中间格有效海拔严格高于两端较高者时被阻挡。
pub fn line_sight_clear(
    grid: &Grid,
    from: Hex,
    to: Hex,
    from_alt: i32,
    to_alt: i32,
    cell_elevation: impl Fn(Hex) -> i32,
) -> bool {
    let threshold = from_alt.max(to_alt);
    for h in grid.los_line_cells(from, to) {
        if h == from || h == to || !grid.contains(h) {
            continue;
        }
        if cell_elevation(h) > threshold {
            return false;
        }
    }
    true
}

/// 直射攻击是否满足视线（LOS）要求。
///
/// 统一规则：两端按各自**有效海拔**（地面 / 空中 +3 / 屋顶 +1）；
/// 连线经过的中间格按**射击海拔**（烟雾/森林/岩石/楼房为地面 +1，其余为地面）。
/// 中间格严格高于两端较高者时视线被阻挡，否则通畅。
pub fn direct_los_ok(
    grid: &Grid,
    smoke: &BTreeMap<Hex, i32>,
    attacker: &Observer,
    attacker_h: Hex,
    target: &Observer,
    target_h: Hex,
) -> bool {
    line_sight_clear(
        grid,
        attacker_h,
        target_h,
        attacker.elevation_at(grid, attacker_h),
        target.elevation_at(grid, target_h),
        |h| shooting_cell_elevation(grid, smoke, h),
    )
}

/// 两点之间的直射视线（端点有观察者时按其有效海拔，否则按裸地形；中间格按射击海拔）。
/// 供测距器/悬停提示等预览使用。
pub fn los_ok_between(
    grid: &Grid,
    smoke: &BTreeMap<Hex, i32>,
    from: Hex,
    to: Hex,
    from_observer: Option<&Observer>,
    to_observer: Option<&Observer>,
) -> bool {
    let from_alt = from_observer
        .map(|o| o.elevation_at(grid, from))
        .unwrap_or_else(|| grid.elevation_at(from));
    let to_alt = to_observer
        .map(|o| o.elevation_at(grid, to))
        .unwrap_or_else(|| grid.elevation_at(to));
    line_sight_clear(grid, from, to, from_alt, to_alt, |h| {
        shooting_cell_elevation(grid, smoke, h)
    })
}

/// 单个观察者沿地形扩展的最短路程（加权 Dijkstra），包括仅能发现空中单位的外围。
///
/// 森林/烟雾每格 2 步，其余地形 1 步；岩石/楼房按"地面 +1"的障碍海拔处理：
/// 高于观察者时可见但不可穿透；森林/烟雾只消耗视野步数，不阻断穿透。
pub fn observer_distances(
    grid: &Grid,
    smoke: &BTreeMap<Hex, i32>,
    pos: Hex,
    observer_elevation: i32,
    v: i32,
) -> BTreeMap<Hex, i32> {
    use std::cmp::Reverse;

    if v <= 0 {
        return BTreeMap::from([(pos, 0)]);
    }
    let mut dist: BTreeMap<Hex, i32> = BTreeMap::new();
    let mut heap: BinaryHeap<Reverse<(i32, Hex)>> = BinaryHeap::new();
    dist.insert(pos, 0);
    heap.push(Reverse((0, pos)));
    while let Some(Reverse((d, h))) = heap.pop() {
        if d > dist.get(&h).copied().unwrap_or(i32::MAX) {
            continue;
        }
        if d >= v {
            continue;
        }
        for n in h.neighbors() {
            if !grid.contains(n) {
                continue;
            }
            // 森林/烟雾增加视线穿透难度：进入该格消耗 2 点视野。
            let step = if grid.has_flag(n, TerrainFlags::FOREST) || smoke.contains_key(&n) {
                2
            } else {
                1
            };
            let nd = d + step;
            if nd > v || nd >= dist.get(&n).copied().unwrap_or(i32::MAX) {
                continue;
            }
            dist.insert(n, nd);
            // 岩石/楼房按"地面 +1"的障碍海拔处理：高于观察者时可见但不可穿透。
            if vision_cell_elevation(grid, n) <= observer_elevation {
                heap.push(Reverse((nd, n)));
            }
        }
    }
    dist
}

/// 观察者对六边形内目标的可见程度（按目标隐蔽值分档）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum SightBand {
    Ground1,
    Ground2,
    Ground4,
}

/// 单个观察者独立观察各格的能力；各档按目标的隐蔽值标注。
pub fn unit_sight(
    grid: &Grid,
    smoke: &BTreeMap<Hex, i32>,
    observer: &Observer,
) -> BTreeMap<Hex, SightBand> {
    let vision = observer.sight;
    observer_distances(grid, smoke, observer.pos, observer.elevation(grid), vision)
        .into_iter()
        .map(|(h, distance)| {
            let band = if detects_ground(vision, distance, 4) {
                SightBand::Ground4
            } else if detects_ground(vision, distance, 2) {
                SightBand::Ground2
            } else {
                SightBand::Ground1
            };
            (h, band)
        })
        .collect()
}

/// 视野目标描述符：某格上的单位（地面优先，其次空中；由调用方合并）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct VisionTarget {
    pub side: u8,
    #[serde(default)]
    pub rooftop: bool,
    /// 基础隐蔽值（1 = 无隐蔽，2 = 需视野/2，…）。
    pub concealment: i32,
    /// 位于森林/楼房时的替代隐蔽值（无则沿用基础隐蔽值）。
    #[serde(default)]
    pub cover_concealment: Option<i32>,
}

/// 一方视野聚合结果。
///
/// `terrain` 为地形可见格（BFS 路程 ≤ 视野）；`enemy_units` 为考虑隐蔽与
/// 接触发现后的敌方单位所在格；`dist` 记录每格最近己方观察者的
/// (BFS 路程, 视野值)，用于分层迷雾。
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct VisionResult {
    pub terrain: BTreeSet<Hex>,
    pub enemy_units: BTreeSet<Hex>,
    pub dist: BTreeMap<Hex, (i32, i32)>,
}

/// 聚合 `side` 方全部观察者的视野。
///
/// `targets`：格 → 目标描述符（对应旧实现的 unit_at：地面优先，其次空中）。
/// `contact_revealed`：进入烟雾遭遇等接触发现的格集合（立即计入敌军视野）。
pub fn vision(
    grid: &Grid,
    smoke: &BTreeMap<Hex, i32>,
    observers: &[Observer],
    side: u8,
    targets: &BTreeMap<Hex, VisionTarget>,
    contact_revealed: &BTreeSet<Hex>,
) -> VisionResult {
    let mut terrain = BTreeSet::new();
    let mut enemy_units = BTreeSet::new();
    let mut dist_map: BTreeMap<Hex, (i32, i32)> = BTreeMap::new();
    for u in observers.iter().filter(|u| u.side == side) {
        let v = u.sight;
        let dist = observer_distances(grid, smoke, u.pos, u.elevation(grid), v);
        for (h, d) in &dist {
            if *d <= v {
                terrain.insert(*h);
            }
            // 分层迷雾数据：记录每格最近己方观察者的 (BFS 路程, 视野)
            match dist_map.get(h) {
                Some((od, ov)) if *od < *d || (*od == *d && *ov >= v) => {}
                _ => {
                    dist_map.insert(*h, (*d, v));
                }
            }
            if let Some(e) = targets.get(h) {
                if e.side != side {
                    // 发现条件：BFS 路程 ≤ 视野/隐蔽值。
                    // 屋顶目标放弃房屋/森林的隐蔽加成（暴露在外）。
                    let conceal = if e.rooftop {
                        e.concealment
                    } else if grid.has_flag(*h, TerrainFlags::FOREST)
                        || grid.has_flag(*h, TerrainFlags::BUILDING)
                    {
                        e.cover_concealment.unwrap_or(e.concealment)
                    } else {
                        e.concealment
                    };
                    if detects_ground(v, *d, conceal) {
                        enemy_units.insert(*h);
                    }
                }
            }
        }
    }
    // 合并"进入烟雾遭遇"接触发现的敌方单位（该单位立即进入视野）
    for h in contact_revealed {
        if let Some(e) = targets.get(h) {
            if e.side != side {
                enemy_units.insert(*h);
            }
        }
    }
    VisionResult {
        terrain,
        enemy_units,
        dist: dist_map,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hex;

    fn obs(pos: Hex, side: u8, sight: i32) -> Observer {
        Observer { pos, side, sight, air: false, rooftop: false }
    }

    fn target(side: u8, concealment: i32) -> VisionTarget {
        VisionTarget { side, rooftop: false, concealment, cover_concealment: None }
    }

    /// 视野 4 的观察者：4 格外的目标可见，5 格外不可见；
    /// 中间森林（步耗 2）缩短发现距离；中间楼房（地面 +1 障碍）阻挡地面观察者。
    #[test]
    fn test_detection_range_forest_building() {
        let mut grid = Grid::new(15, 11);
        let me = hex::axial_from_offset(4, 5);
        let foe = hex::axial_from_offset(8, 5);
        let foe2 = hex::axial_from_offset(9, 5);
        let observers = [obs(me, 0, 4)];
        let mut targets = BTreeMap::new();
        targets.insert(foe, target(1, 1));
        targets.insert(foe2, target(1, 1));
        let empty = BTreeMap::new();
        let contact = BTreeSet::new();

        let v = vision(&grid, &empty, &observers, 0, &targets, &contact);
        assert!(v.enemy_units.contains(&foe), "视野 4 应发现 4 格远的目标");
        assert!(!v.enemy_units.contains(&foe2), "5 格远超出视野 4 → 不可见");

        // 中间有森林（步耗 2）→ 发现距离缩短
        grid.add_forest(6, 5);
        let v = vision(&grid, &empty, &observers, 0, &targets, &contact);
        assert!(!v.enemy_units.contains(&foe), "中间森林消耗视野，4 格处的目标不再可见");

        // 中间有楼房 → 按地面 +1 障碍阻挡地面观察者
        grid.remove_flag(hex::axial_from_offset(6, 5), TerrainFlags::FOREST);
        grid.add_building(6, 5);
        let v = vision(&grid, &empty, &observers, 0, &targets, &contact);
        assert!(!v.enemy_units.contains(&foe), "中间楼房 → 阻挡地面观察者视野");

        // 楼房清除后恢复可见
        grid.remove_flag(hex::axial_from_offset(6, 5), TerrainFlags::BUILDING);
        let v = vision(&grid, &empty, &observers, 0, &targets, &contact);
        assert!(v.enemy_units.contains(&foe), "平原恢复 → 4 格内目标可见");
    }

    /// 屋顶观察者（地面 +1）对同为 +1 的楼房/岩石/森林/烟雾：视线通畅；
    /// 中间是海拔 +2 的山脊 → 仍然阻断。
    #[test]
    fn test_rooftop_los_uses_elevation_plus_one() {
        let mut grid = Grid::new(15, 11);
        let me = hex::axial_from_offset(4, 5);
        let mid = hex::axial_from_offset(5, 5);
        let foe = hex::axial_from_offset(6, 5);
        grid.add_building(4, 5);
        let a = Observer { pos: me, side: 0, sight: 4, air: false, rooftop: true };
        let t = obs(foe, 1, 4);
        let mut smoke = BTreeMap::new();
        for kind in ["building", "rock", "forest", "smoke"] {
            grid.set_flags(mid, TerrainFlags::EMPTY);
            smoke.clear();
            match kind {
                "building" => grid.add_flag(mid, TerrainFlags::BUILDING),
                "rock" => grid.add_flag(mid, TerrainFlags::OBSTACLE),
                "forest" => grid.add_flag(mid, TerrainFlags::FOREST),
                _ => {
                    smoke.insert(mid, 2);
                }
            }
            assert!(
                direct_los_ok(&grid, &smoke, &a, me, &t, foe),
                "屋顶（+1）不应被同为 +1 的 {kind} 阻挡"
            );
        }
        // 中间是海拔 +2 的山脊 → 高于屋顶，仍然阻断。
        grid.set_flags(mid, TerrainFlags::EMPTY);
        smoke.clear();
        grid.set_elevation(mid, 2);
        assert!(!direct_los_ok(&grid, &smoke, &a, me, &t, foe), "更高的山脊应阻断屋顶视线");
    }

    #[test]
    fn test_observer_distances_step_costs() {
        let mut grid = Grid::new(12, 7);
        let me = hex::axial_from_offset(2, 3);
        let empty = BTreeMap::new();
        // 平地：距离 = 六边形距离
        let d = observer_distances(&grid, &empty, me, 0, 4);
        assert_eq!(d[&hex::axial_from_offset(6, 3)], 4);
        assert!(!d.contains_key(&hex::axial_from_offset(7, 3)));
        // 森林格步耗 2
        grid.add_forest(4, 3);
        let d = observer_distances(&grid, &empty, me, 0, 4);
        // 精确：me(2,3)→(3,3)=1，(4,3) 森林=+2 → 3，(5,3)=+1 → 4，(6,3) 超预算
        assert_eq!(d[&hex::axial_from_offset(5, 3)], 4);
        assert!(!d.contains_key(&hex::axial_from_offset(6, 3)));
        // 岩石墙（地面 +1）高于观察者：墙面可见但不可穿透
        let mut g2 = Grid::new(12, 7);
        for r in 0..7 {
            g2.add_obstacle(4, r);
        }
        let d = observer_distances(&g2, &empty, me, 0, 4);
        assert_eq!(d[&hex::axial_from_offset(4, 3)], 2);
        assert!(!d.contains_key(&hex::axial_from_offset(5, 3)), "岩石墙后方不可穿透");
        // 观察者海拔 +1（屋顶）：可穿透同为 +1 的岩石
        let d = observer_distances(&g2, &empty, me, 1, 4);
        assert!(d.contains_key(&hex::axial_from_offset(5, 3)));
        // v <= 0：只有自身格
        let d = observer_distances(&grid, &empty, me, 0, 0);
        assert_eq!(d.len(), 1);
        assert_eq!(d[&me], 0);
    }

    #[test]
    fn test_unit_sight_bands() {
        let grid = Grid::new(12, 7);
        let me = hex::axial_from_offset(2, 3);
        let o = obs(me, 0, 4);
        let empty = BTreeMap::new();
        let s = unit_sight(&grid, &empty, &o);
        assert_eq!(s[&me], SightBand::Ground4); // 0 ≤ 4/4
        assert_eq!(s[&hex::axial_from_offset(3, 3)], SightBand::Ground4); // 1 ≤ 1
        assert_eq!(s[&hex::axial_from_offset(4, 3)], SightBand::Ground2); // 2 ≤ 2
        assert_eq!(s[&hex::axial_from_offset(6, 3)], SightBand::Ground1); // 4 > 2
    }

    #[test]
    fn test_vision_dist_merge_and_contact() {
        let grid = Grid::new(12, 7);
        let a = obs(hex::axial_from_offset(2, 3), 0, 4);
        let b = obs(hex::axial_from_offset(8, 3), 0, 2);
        let foe = hex::axial_from_offset(5, 3);
        let far = hex::axial_from_offset(11, 3);
        let mut targets = BTreeMap::new();
        targets.insert(foe, target(1, 2)); // 隐蔽 2：需路程 ≤ 视野/2
        targets.insert(far, target(1, 1));
        let empty = BTreeMap::new();
        let mut contact = BTreeSet::new();
        let v = vision(&grid, &empty, &[a, b], 0, &targets, &contact);
        // a 到 foe 路程 3 > 4/2=2 → 不可发现；b 到 foe 路程 3 > 2/2=1 → 不可发现
        assert!(!v.enemy_units.contains(&foe));
        // 接触发现立即计入
        contact.insert(far);
        let v = vision(&grid, &empty, &[a, b], 0, &targets, &contact);
        assert!(v.enemy_units.contains(&far));
        // dist 合并：取最短路程，同路程取更大视野
        assert_eq!(v.dist[&foe], (3, 4));
        assert_eq!(v.dist[&hex::axial_from_offset(9, 3)], (1, 2));
        // 地形可见：路程 ≤ 视野
        assert!(v.terrain.contains(&foe));
        assert!(!v.terrain.contains(&far)); // b 视野 2，far 路程 3 → 不可见
    }

    #[test]
    fn test_cell_elevations() {
        let mut grid = Grid::new(8, 6);
        let h = hex::axial_from_offset(2, 2);
        let mut smoke = BTreeMap::new();
        assert_eq!(shooting_cell_elevation(&grid, &smoke, h), 0);
        assert_eq!(vision_cell_elevation(&grid, h), 0);
        grid.add_forest(2, 2);
        assert_eq!(shooting_cell_elevation(&grid, &smoke, h), 1);
        assert_eq!(vision_cell_elevation(&grid, h), 0); // 森林不抬升视野海拔
        grid.remove_flag(h, TerrainFlags::FOREST);
        smoke.insert(h, 2);
        assert_eq!(shooting_cell_elevation(&grid, &smoke, h), 1);
        assert_eq!(vision_cell_elevation(&grid, h), 0);
        smoke.clear();
        grid.add_obstacle(2, 2);
        grid.set_elevation(h, 2);
        assert_eq!(shooting_cell_elevation(&grid, &smoke, h), 3);
        assert_eq!(vision_cell_elevation(&grid, h), 3);
        // 空中 +3 / 屋顶 +1
        assert_eq!(observer_elevation_at(&grid, true, false, h), 5);
        grid.remove_flag(h, TerrainFlags::OBSTACLE);
        grid.add_building(2, 2);
        assert_eq!(observer_elevation_at(&grid, false, true, h), 3);
        assert_eq!(observer_elevation_at(&grid, false, false, h), 2);
    }
}