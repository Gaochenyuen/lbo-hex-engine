//! 通用六边形网格：地形标志、海拔、移动成本与桥梁识别。
//!
//! 算法与旧参考实现（`GameMap`）逐字一致：地形用每格标志位表示
//! （障碍/森林/楼房/水域/道路，可叠加），海拔为每格 i32。
//! 本模块不含任何具体游戏内容（兵种、阵营、昼夜等均由调用方描述）。

use crate::hex::{self, Hex};
use std::collections::{BTreeMap, BTreeSet};

/// 格子海拔取值范围（含）。
pub const ELEV_MIN: i32 = -2;
pub const ELEV_MAX: i32 = 5;

/// 每格地形标志位（可叠加，与旧实现的多个集合语义一致）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct TerrainFlags(pub u8);

impl TerrainFlags {
    /// 岩石/障碍：不可通行，几何 LOS 遮挡。
    pub const OBSTACLE: TerrainFlags = TerrainFlags(1 << 0);
    /// 森林：进入消耗 2 行动力；视野穿透步耗 2；几何 LOS 不遮挡。
    pub const FOREST: TerrainFlags = TerrainFlags(1 << 1);
    /// 楼房：仅步兵类可进入；几何 LOS 遮挡。
    pub const BUILDING: TerrainFlags = TerrainFlags(1 << 2);
    /// 水域：非空中单位不可进入；不阻挡射击视野。
    pub const WATER: TerrainFlags = TerrainFlags(1 << 3);
    /// 道路：车辆类进入只消耗 0.5 行动力；可与其它地形叠加。
    pub const ROAD: TerrainFlags = TerrainFlags(1 << 4);
    /// 桥面标记：供调用方标注，核心算法不读取（桥梁识别见 `Grid::bridge_hexes`）。
    pub const BRIDGE: TerrainFlags = TerrainFlags(1 << 5);

    pub const EMPTY: TerrainFlags = TerrainFlags(0);

    pub fn contains(self, other: TerrainFlags) -> bool {
        self.0 & other.0 == other.0
    }

    pub fn insert(&mut self, other: TerrainFlags) {
        self.0 |= other.0;
    }

    pub fn remove(&mut self, other: TerrainFlags) {
        self.0 &= !other.0;
    }

    pub fn is_empty(self) -> bool {
        self.0 == 0
    }
}

impl std::ops::BitOr for TerrainFlags {
    type Output = TerrainFlags;
    fn bitor(self, rhs: TerrainFlags) -> TerrainFlags {
        TerrainFlags(self.0 | rhs.0)
    }
}

/// 单格数据：地形标志 + 海拔。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Cell {
    #[serde(default)]
    pub flags: TerrainFlags,
    #[serde(default)]
    pub elevation: i32,
}

/// 通用网格：cols × rows（奇数列偏移坐标），按行优先稠密存储。
/// 地图外的格子视为空地形、海拔 0（与旧实现的稀疏集合语义一致）。
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Grid {
    pub cols: i32,
    pub rows: i32,
    /// 行优先：index = row * cols + col（偏移坐标）。
    pub cells: Vec<Cell>,
}

impl Grid {
    pub fn new(cols: i32, rows: i32) -> Self {
        Grid {
            cols,
            rows,
            cells: vec![Cell::default(); (cols.max(0) * rows.max(0)) as usize],
        }
    }

    pub fn contains(&self, h: Hex) -> bool {
        let (c, r) = hex::offset_from_axial(h);
        c >= 0 && c < self.cols && r >= 0 && r < self.rows
    }

    fn index(&self, h: Hex) -> Option<usize> {
        let (c, r) = hex::offset_from_axial(h);
        if c >= 0 && c < self.cols && r >= 0 && r < self.rows {
            Some((r * self.cols + c) as usize)
        } else {
            None
        }
    }

    /// 某格地形标志（地图外为空）。
    pub fn flags_at(&self, h: Hex) -> TerrainFlags {
        self.index(h).map(|i| self.cells[i].flags).unwrap_or_default()
    }

    pub fn has_flag(&self, h: Hex, flag: TerrainFlags) -> bool {
        self.flags_at(h).contains(flag)
    }

    /// 覆盖某格全部地形标志（地图外忽略）。
    pub fn set_flags(&mut self, h: Hex, flags: TerrainFlags) {
        if let Some(i) = self.index(h) {
            self.cells[i].flags = flags;
        }
    }

    pub fn add_flag(&mut self, h: Hex, flag: TerrainFlags) {
        if let Some(i) = self.index(h) {
            self.cells[i].flags.insert(flag);
        }
    }

    pub fn remove_flag(&mut self, h: Hex, flag: TerrainFlags) {
        if let Some(i) = self.index(h) {
            self.cells[i].flags.remove(flag);
        }
    }

    /// 以偏移坐标添加一个障碍（岩石）。
    pub fn add_obstacle(&mut self, col: i32, row: i32) {
        self.add_flag(hex::axial_from_offset(col, row), TerrainFlags::OBSTACLE);
    }

    /// 以偏移坐标添加一片森林。
    pub fn add_forest(&mut self, col: i32, row: i32) {
        self.add_flag(hex::axial_from_offset(col, row), TerrainFlags::FOREST);
    }

    /// 以偏移坐标添加一栋楼房。
    pub fn add_building(&mut self, col: i32, row: i32) {
        self.add_flag(hex::axial_from_offset(col, row), TerrainFlags::BUILDING);
    }

    /// 以偏移坐标添加一格水域。
    pub fn add_water(&mut self, col: i32, row: i32) {
        self.add_flag(hex::axial_from_offset(col, row), TerrainFlags::WATER);
    }

    /// 以偏移坐标添加一格道路。
    pub fn add_road(&mut self, col: i32, row: i32) {
        self.add_flag(hex::axial_from_offset(col, row), TerrainFlags::ROAD);
    }

    /// 按偏移坐标行优先遍历全部格子的坐标。
    pub fn hexes(&self) -> impl Iterator<Item = Hex> + '_ {
        (0..self.rows).flat_map(move |r| (0..self.cols).map(move |c| hex::axial_from_offset(c, r)))
    }

    /// 兜底：水域 > 楼房 > 森林 > 道路，消除地貌重叠。返回移除的标志数。
    pub fn normalize_terrain_overlaps(&mut self) -> usize {
        let mut removed = 0usize;
        for cell in &mut self.cells {
            let f = cell.flags;
            if f.contains(TerrainFlags::WATER) {
                for b in [TerrainFlags::BUILDING, TerrainFlags::FOREST, TerrainFlags::ROAD] {
                    if f.contains(b) {
                        cell.flags.remove(b);
                        removed += 1;
                    }
                }
            } else if f.contains(TerrainFlags::BUILDING) {
                for b in [TerrainFlags::FOREST, TerrainFlags::ROAD] {
                    if f.contains(b) {
                        cell.flags.remove(b);
                        removed += 1;
                    }
                }
            } else if f.contains(TerrainFlags::FOREST) && f.contains(TerrainFlags::ROAD) {
                cell.flags.remove(TerrainFlags::ROAD);
                removed += 1;
            }
        }
        removed
    }

    /// 设置某格海拔（夹紧到 `ELEV_MIN..=ELEV_MAX`）。
    pub fn set_elevation(&mut self, h: Hex, elevation: i32) {
        if let Some(i) = self.index(h) {
            self.cells[i].elevation = elevation.clamp(ELEV_MIN, ELEV_MAX);
        }
    }

    /// 以偏移坐标设置某格海拔。
    pub fn add_elevation(&mut self, col: i32, row: i32, elevation: i32) {
        self.set_elevation(hex::axial_from_offset(col, row), elevation);
    }

    /// 某格海拔（缺省 0）。
    pub fn elevation_at(&self, h: Hex) -> i32 {
        self.index(h).map(|i| self.cells[i].elevation).unwrap_or(0)
    }

    /// 相邻两格之间地面移动是否允许：海拔落差必须为 0 或 ±1。
    /// 空中移动不受此限制（见 `reachable_hexes_ex` / `plan_move`）。
    pub fn elevation_step_ok(&self, from: Hex, to: Hex) -> bool {
        (self.elevation_at(to) - self.elevation_at(from)).abs() <= 1
    }

    /// 进入 h 格的行动力成本（整数行动点，仅用于兼容/显示）：森林 2，其余 1。
    /// 道路对车辆的 0.5 成本见 move_cost_half。
    pub fn move_cost(&self, h: Hex) -> i32 {
        if self.has_flag(h, TerrainFlags::FOREST) {
            2
        } else {
            1
        }
    }

    /// 进入 h 格的半行动点成本（2 半 = 1 点行动力）：
    /// - 森林：4（=2 行动力）
    /// - 道路且 mover 为车辆：1（=0.5 行动力）
    /// - 其余：2（=1 行动力）
    pub fn move_cost_half(&self, h: Hex, vehicle: bool) -> i32 {
        if self.has_flag(h, TerrainFlags::FOREST) {
            4
        } else if vehicle && self.has_flag(h, TerrainFlags::ROAD) {
            1
        } else {
            2
        }
    }

    /// 桥梁识别：返回"桥面格"——河流（水域带）被陆地断开/压缩的**渡河通道**。
    ///
    /// 两种判据：
    /// ① **横向桥**（河床陆地行）：某行无水域、上下行有水域，且上下行水域段的
    ///    投影并集较窄（宽 ≤ 4 格，排除宽阔河床/河岸）→ 该行投影内的陆地格。
    /// ② **斜向桥链**（河流拐弯处的对角陆地通道）：陆地格被水域对立两侧夹住，
    ///    且与同类格互为 6 邻（成链）；链外扩 1 层贴水陆地邻格（链端）。
    ///
    /// 按 6 邻连通分组即为独立桥梁的座数。
    pub fn bridge_hexes(&self) -> Vec<Hex> {
        let mut bridges: BTreeSet<Hex> = BTreeSet::new();
        let land = |h: Hex| -> bool {
            self.contains(h)
                && !self.has_flag(h, TerrainFlags::WATER)
                && !self.has_flag(h, TerrainFlags::OBSTACLE)
        };
        let row_water_cols = |r: i32| -> Vec<i32> {
            (0..self.cols)
                .filter(|c| self.has_flag(hex::axial_from_offset(*c, r), TerrainFlags::WATER))
                .collect()
        };
        // —— ① 横向桥：无水域行 + 上下行有水域 + 投影并集窄（宽 ≤ 4） ——
        for r in 0..self.rows {
            if !row_water_cols(r).is_empty() {
                continue;
            }
            let up = if r > 0 {
                row_water_cols(r - 1)
            } else {
                Vec::new()
            };
            let down = if r + 1 < self.rows {
                row_water_cols(r + 1)
            } else {
                Vec::new()
            };
            if up.is_empty() && down.is_empty() {
                continue;
            }
            let mut union: Vec<i32> = up;
            union.extend(down);
            union.sort_unstable();
            union.dedup();
            let (cmin, cmax) = (*union.first().unwrap(), *union.last().unwrap());
            if cmax - cmin <= 4 {
                for c in cmin..=cmax {
                    let h = hex::axial_from_offset(c, r);
                    if land(h) {
                        bridges.insert(h);
                    }
                }
            }
        }
        // —— ② 斜向桥链（河流拐弯处的对角陆地通道） ——
        let water_at = |h: Hex| -> bool { self.has_flag(h, TerrainFlags::WATER) };
        let opposite = |h: Hex| -> bool {
            land(h)
                && ((water_at(hex::axial_from_offset(
                    hex::offset_from_axial(h).0,
                    hex::offset_from_axial(h).1 - 1,
                )) && water_at(hex::axial_from_offset(
                    hex::offset_from_axial(h).0,
                    hex::offset_from_axial(h).1 + 1,
                ))) || (water_at(hex::axial_from_offset(
                    hex::offset_from_axial(h).0 + 1,
                    hex::offset_from_axial(h).1,
                )) && water_at(hex::axial_from_offset(
                    hex::offset_from_axial(h).0 - 1,
                    hex::offset_from_axial(h).1,
                ))))
        };
        let water_neighbors = |h: Hex| -> usize {
            h.neighbors()
                .iter()
                .filter(|n| self.has_flag(**n, TerrainFlags::WATER))
                .count()
        };
        let mut opp_set: BTreeSet<Hex> = BTreeSet::new();
        for c in 0..self.cols {
            for r in 0..self.rows {
                let h = hex::axial_from_offset(c, r);
                if land(h) && opposite(h) && !bridges.contains(&h) {
                    opp_set.insert(h);
                }
            }
        }
        // 成组：对立贴水格必须互为 6 邻（孤立河中陆地/半岛不算桥）
        let mut chain: BTreeSet<Hex> = BTreeSet::new();
        for &h in &opp_set {
            if h.neighbors().iter().any(|n| opp_set.contains(n)) {
                chain.insert(h);
            }
        }
        // 组外扩 1 层：链端（L 形贴水的陆地邻格，如河流拐弯的端点）
        let mut extra: BTreeSet<Hex> = BTreeSet::new();
        for &h in &chain {
            for n in h.neighbors() {
                if land(n) && water_neighbors(n) >= 1 && !chain.contains(&n) {
                    extra.insert(n);
                }
            }
        }
        for h in chain.into_iter().chain(extra) {
            bridges.insert(h);
        }
        bridges.into_iter().collect()
    }
}

/// 从候选格中取出一片六邻接、同类别（`kinds` 标签，缺省 0）的区域。
/// 剩余格可继续用于枚举其他区域。`take_building_region` 的通用化版本。
pub fn take_region(
    remaining: &mut BTreeSet<Hex>,
    kinds: &BTreeMap<Hex, u8>,
    start: Hex,
) -> Vec<Hex> {
    if !remaining.remove(&start) {
        return Vec::new();
    }
    let kind = kinds.get(&start).copied().unwrap_or_default();
    let mut cells = vec![start];
    let mut i = 0;
    while i < cells.len() {
        for neighbor in cells[i].neighbors() {
            if remaining.contains(&neighbor)
                && kinds.get(&neighbor).copied().unwrap_or_default() == kind
            {
                remaining.remove(&neighbor);
                cells.push(neighbor);
            }
        }
        i += 1;
    }
    cells
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_bridge_hexes_identification() {
        let m = Grid::new(20, 10);
        assert!(m.bridge_hexes().is_empty(), "无水域地图无桥");
        // 简单桥：col 8..12 的 row 4/6 水域（row 5 留作桥面）
        let mut m2 = Grid::new(20, 10);
        for c in 8..12 {
            for r in 0..10 {
                if r != 5 {
                    m2.add_water(c, r);
                }
            }
        }
        let b = m2.bridge_hexes();
        assert!(b.contains(&hex::axial_from_offset(8, 5)), "桥面西端应识别");
        assert!(b.contains(&hex::axial_from_offset(11, 5)), "桥面东端应识别");
        assert!(
            !b.contains(&hex::axial_from_offset(7, 4)),
            "河岸格（仅一侧邻水域）不算桥面"
        );
        assert!(
            !b.contains(&hex::axial_from_offset(3, 3)),
            "不与水域相邻的内陆格不识别"
        );
    }

    #[test]
    fn test_move_costs() {
        let mut m = Grid::new(10, 6);
        m.add_forest(2, 2);
        m.add_road(3, 2);
        m.add_road(2, 2); // 森林 + 道路叠加：森林优先
        let f = hex::axial_from_offset(2, 2);
        let r = hex::axial_from_offset(3, 2);
        let p = hex::axial_from_offset(4, 2);
        assert_eq!(m.move_cost(f), 2);
        assert_eq!(m.move_cost(r), 1);
        assert_eq!(m.move_cost_half(f, true), 4);
        assert_eq!(m.move_cost_half(r, true), 1);
        assert_eq!(m.move_cost_half(r, false), 2);
        assert_eq!(m.move_cost_half(p, true), 2);
    }

    #[test]
    fn test_elevation_clamp_and_step() {
        let mut m = Grid::new(6, 4);
        let a = hex::axial_from_offset(0, 2);
        let b = hex::axial_from_offset(1, 2);
        m.set_elevation(b, 99);
        assert_eq!(m.elevation_at(b), ELEV_MAX);
        m.set_elevation(b, -99);
        assert_eq!(m.elevation_at(b), ELEV_MIN);
        m.set_elevation(b, 1);
        assert!(m.elevation_step_ok(a, b));
        m.set_elevation(b, 2);
        assert!(!m.elevation_step_ok(a, b));
        // 地图外海拔 0
        assert_eq!(m.elevation_at(hex::axial_from_offset(-1, 2)), 0);
    }

    #[test]
    fn test_normalize_overlaps() {
        let mut m = Grid::new(4, 4);
        let h = hex::axial_from_offset(1, 1);
        m.set_flags(
            h,
            TerrainFlags::WATER | TerrainFlags::BUILDING | TerrainFlags::FOREST | TerrainFlags::ROAD,
        );
        let h2 = hex::axial_from_offset(2, 1);
        m.set_flags(h2, TerrainFlags::BUILDING | TerrainFlags::FOREST | TerrainFlags::ROAD);
        let h3 = hex::axial_from_offset(3, 1);
        m.set_flags(h3, TerrainFlags::FOREST | TerrainFlags::ROAD);
        assert_eq!(m.normalize_terrain_overlaps(), 3 + 2 + 1);
        assert_eq!(m.flags_at(h), TerrainFlags::WATER);
        assert_eq!(m.flags_at(h2), TerrainFlags::BUILDING);
        assert_eq!(m.flags_at(h3), TerrainFlags::FOREST);
    }

    #[test]
    fn test_take_region() {
        let mut remaining: BTreeSet<Hex> = (0..4).map(|c| hex::axial_from_offset(c, 1)).collect();
        let mut kinds = BTreeMap::new();
        kinds.insert(hex::axial_from_offset(2, 1), 1u8);
        kinds.insert(hex::axial_from_offset(3, 1), 1u8);
        let region = take_region(&mut remaining, &kinds, hex::axial_from_offset(0, 1));
        assert_eq!(region.len(), 2);
        assert_eq!(remaining.len(), 2);
        let region2 = take_region(&mut remaining, &kinds, hex::axial_from_offset(2, 1));
        assert_eq!(region2.len(), 2);
        assert!(remaining.is_empty());
    }
}