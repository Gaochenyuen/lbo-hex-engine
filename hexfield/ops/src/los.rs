//! 视线（Line of Sight）几何计算（精确整数算术）与海拔 LOS。
//!
//! 采用缩放坐标系：点用 (√3·X, Y) 表示，X、Y 均为整数（真实坐标的 2 倍）。
//! 六边形中心与顶点都落在这个整数格点上，叉积 = √3·(整数)，符号完全精确，
//! 因此"恰好擦过边/顶点"的切线情形可以零误差判定。
//!
//! 注意：规则层（视野与射击 LOS）已统一改用"有效海拔"模型（见 `vision` 模块），
//! 本模块的几何遮挡判定仅供地图工具与几何测试使用。

use crate::grid::{Grid, TerrainFlags};
use crate::hex::{self, Hex};
use std::collections::{BTreeMap, HashSet};

type Pt = (i64, i64);

impl Grid {
    /// 几何视线工具：两格中心连线不得穿过任何岩石/楼房/烟雾**内部**。
    /// 仅擦过边或顶点不算阻挡；端点所在遮挡格不阻挡。
    pub fn has_los(&self, from: Hex, to: Hex) -> bool {
        self.has_los_ex(from, to, &BTreeMap::new())
    }

    /// 带烟雾的视线检查（烟雾与楼房一样：穿过其内部即阻断直射，
    /// 但端点格——攻击者/目标所在格——不阻挡）。
    pub fn has_los_ex(&self, from: Hex, to: Hex, smoke: &BTreeMap<Hex, i32>) -> bool {
        let blockers = self.blocker_set(smoke);
        self.has_los_with_blockers(from, to, &blockers)
    }

    /// 两格中心连线经过的格子序列（含两端，可能含连续重复的同一格）。
    /// 供规则层按有效海拔判定视野/射击视线，替代旧的几何遮挡集合。
    pub fn los_line_cells(&self, from: Hex, to: Hex) -> Vec<Hex> {
        hex_line_cells(from, to)
    }

    /// 预计算遮挡物集合（岩石+楼房+烟雾），供几何视线工具/测试复用。
    pub fn blocker_set(&self, smoke: &BTreeMap<Hex, i32>) -> HashSet<Hex> {
        self.hexes()
            .filter(|h| {
                let f = self.flags_at(*h);
                f.contains(TerrainFlags::OBSTACLE) || f.contains(TerrainFlags::BUILDING)
            })
            .chain(smoke.keys().copied())
            .collect()
    }

    /// 使用预计算遮挡物集合的视线检查（语义与 has_los_ex 完全一致）。
    pub fn has_los_with_blockers(&self, from: Hex, to: Hex, blockers: &HashSet<Hex>) -> bool {
        if from == to {
            return true;
        }
        let a = hex_center_xy(from);
        let b = hex_center_xy(to);
        // ① 穿越任意遮挡格**内部** → 禁止
        for o in blockers {
            if *o == from || *o == to {
                continue;
            }
            if segment_crosses_hex_int(a, b, hex_center_xy(*o)) {
                return false;
            }
        }
        // ② 堵住"遮挡缝隙"：线段沿两个**互相接触**的遮挡物（岩石/楼房/烟雾）
        //    公共边穿过（不穿任何一格内部，但被夹在中间）→ 同样禁止开火。
        for o in blockers {
            if *o == from || *o == to {
                continue;
            }
            let oc = hex_center_xy(*o);
            for n in o.neighbors() {
                if !blockers.contains(&n) || n == from || n == to {
                    continue;
                }
                let (e1, e2) = shared_edge_offset(*o, n);
                let p1 = (oc.0 + e1.0, oc.1 + e1.1);
                let p2 = (oc.0 + e2.0, oc.1 + e2.1);
                if segs_intersect(a, b, p1, p2) {
                    return false;
                }
            }
        }
        true
    }

    /// 海拔 LOS 禁阻：A/B 连线经过的中间格（不含两端）若海拔 **严格大于**
    /// MAX(x,y)，则视线被山脊阻挡；等于两端较高者时不算阻挡。
    pub fn elevation_blocks_los(&self, from: Hex, to: Hex) -> bool {
        let threshold = self.elevation_at(from).max(self.elevation_at(to));
        for h in hex_line_cells(from, to).into_iter().skip(1) {
            if h == to {
                break;
            }
            if !self.contains(h) {
                continue;
            }
            if self.elevation_at(h) > threshold {
                return true;
            }
        }
        false
    }

    /// 森林对视野的减弱：线段（含两端点所在格）穿过的森林格数，每格使
    /// 有效视野距离 -1。即：站在森林里、看森林里的目标、或视线穿过森林，
    /// 都会削弱侦察距离。
    pub fn forest_penalty(&self, from: Hex, to: Hex) -> i32 {
        if from == to {
            return if self.has_flag(from, TerrainFlags::FOREST) { 1 } else { 0 };
        }
        let a = hex_center_xy(from);
        let b = hex_center_xy(to);
        self.hexes()
            .filter(|f| {
                self.has_flag(*f, TerrainFlags::FOREST)
                    && segment_crosses_hex_int(a, b, hex_center_xy(*f))
            })
            .count() as i32
    }
}

/// 相邻遮挡格（六边形邻居）之间的公共边端点（相对 o 中心的缩放坐标偏移）。
/// 方向按轴向邻居 (dq, dr)。
fn shared_edge_offset(o: Hex, n: Hex) -> (Pt, Pt) {
    let (dq, dr) = (n.q - o.q, n.r - o.r);
    match (dq, dr) {
        (1, 0) => ((1, 1), (1, -1)),
        (0, 1) => ((0, 2), (1, 1)),
        (-1, 1) => ((-1, 1), (0, 2)),
        (-1, 0) => ((-1, 1), (-1, -1)),
        (0, -1) => ((0, -2), (1, -1)),
        (1, -1) => ((1, -1), (0, -2)),
        _ => unreachable!("非相邻格: {:?} -> {:?}", o, n),
    }
}

/// 立方坐标取整：把插值得到的浮点轴向坐标吸附到最近的六边形。
fn hex_round(q: f64, r: f64) -> Hex {
    let s = -q - r;
    let mut rq = q.round();
    let mut rr = r.round();
    let rs = s.round();
    let dq = (rq - q).abs();
    let dr = (rr - r).abs();
    let ds = (rs - s).abs();
    if dq > dr && dq > ds {
        rq = -rr - rs;
    } else if dr > ds {
        rr = -rq - rs;
    }
    Hex::new(rq as i32, rr as i32)
}

/// 两格中心连线经过的格子序列（含两端，结果可能含连续重复的同一格）。
/// 用于海拔 LOS 判定——与几何遮挡不同，海拔只看「连线经过哪些格」。
pub fn hex_line_cells(from: Hex, to: Hex) -> Vec<Hex> {
    let n = from.distance(to);
    if n <= 0 {
        return vec![from];
    }
    let (aq, ar) = (from.q as f64, from.r as f64);
    let (bq, br) = (to.q as f64, to.r as f64);
    let mut out = Vec::with_capacity(n as usize + 1);
    for i in 0..=n {
        let t = i as f64 / n as f64;
        // 微量偏移避免插值恰好落在两格公共边时因浮点误差偏向另一侧
        let h = hex_round(aq + (bq - aq) * t + 1.0e-9, ar + (br - ar) * t + 1.0e-9);
        if out.last() != Some(&h) {
            out.push(h);
        }
    }
    out
}

/// 六边形中心（缩放坐标）。
fn hex_center_xy(h: Hex) -> Pt {
    let (col, row) = hex::offset_from_axial(h);
    (2 * col as i64 + (row % 2) as i64, 3 * row as i64)
}

/// 顶点相对中心的偏移（缩放坐标）：(2cosθ, 2sinθ)，θ = 30°,90°,...,330°。
const VERTEX_OFFSETS: [Pt; 6] = [(1, 1), (0, 2), (-1, 1), (-1, -1), (0, -2), (1, -1)];

/// 叉积（√3·整数，符号即真实叉积符号）。
fn cross_int(u: Pt, v: Pt) -> i64 {
    u.0 * v.1 - u.1 * v.0
}

/// 有理数 t（分母 > 0），用于线段参数区间。
type Frac = (i64, i64);

fn frac_less(a: Frac, b: Frac) -> bool {
    a.0 * b.1 < b.0 * a.1
}

/// 线段 p1-p2 与 q1-q2 是否相交（含共线重叠；坐标均为缩放坐标整数）。
fn segs_intersect(p1: Pt, p2: Pt, q1: Pt, q2: Pt) -> bool {
    let d1 = (p2.0 - p1.0, p2.1 - p1.1);
    let d2 = (q2.0 - q1.0, q2.1 - q1.1);
    let r = cross_int(d1, d2);
    let qp = (q1.0 - p1.0, q1.1 - p1.1);
    if r != 0 {
        // 不平行：t = cross(qp,d2)/r, u = cross(qp,d1)/r，均需在 [0,1]
        let t_num = cross_int(qp, d2);
        let u_num = cross_int(qp, d1);
        let in_unit = |num: i64, den: i64| -> bool {
            if den > 0 {
                num >= 0 && num <= den
            } else {
                num <= 0 && num >= den
            }
        };
        in_unit(t_num, r) && in_unit(u_num, r)
    } else {
        // 平行：不共线则不相交
        if cross_int(qp, d1) != 0 {
            return false;
        }
        // 共线：x 与 y 区间均重叠即线段重叠
        let x_overlap = p1.0.min(p2.0) <= q1.0.max(q2.0) && q1.0.min(q2.0) <= p1.0.max(p2.0);
        let y_overlap = p1.1.min(p2.1) <= q1.1.max(q2.1) && q1.1.min(q2.1) <= p1.1.max(p2.1);
        x_overlap && y_overlap
    }
}

/// 线段 a→b 是否穿过以 c 为中心的六边形**内部**。
/// 仅擦过六边形的边或顶点（切线情形）不算穿过。
///
/// 原理：六边形内部是 6 条有向边内侧（cross > 0）的交集；
/// 对线段 P(t) = a + t·d（t∈[0,1]），每条边给出一个关于 t 的线性约束，
/// 求满足全部约束的 t 区间。区间长度 > 0（存在线段内部的点在六边形内部）
/// 才算穿过；区间退化为单点（恰好擦边/擦顶点）则不阻挡。
fn segment_crosses_hex_int(a: Pt, b: Pt, c: Pt) -> bool {
    let d = (b.0 - a.0, b.1 - a.1);
    let mut t_lo: Frac = (0, 1);
    let mut t_hi: Frac = (1, 1);
    for i in 0..6 {
        let v1 = (c.0 + VERTEX_OFFSETS[i].0, c.1 + VERTEX_OFFSETS[i].1);
        let v2 = (
            c.0 + VERTEX_OFFSETS[(i + 1) % 6].0,
            c.1 + VERTEX_OFFSETS[(i + 1) % 6].1,
        );
        let e = (v2.0 - v1.0, v2.1 - v1.1);
        let c0 = cross_int(e, (a.0 - v1.0, a.1 - v1.1)); // t=0 时的有向距离
        let c1 = cross_int(e, d); // 沿线段方向的变化率
        if c1 > 0 {
            // 约束 t > -c0/c1
            let bound = (-c0, c1);
            if frac_less(t_lo, bound) {
                t_lo = bound;
            }
        } else if c1 < 0 {
            // 约束 t < -c0/c1 = c0/(-c1)
            let bound = (c0, -c1);
            if frac_less(bound, t_hi) {
                t_hi = bound;
            }
        } else if c0 <= 0 {
            // 与边平行且不在内侧（含共线擦边）：不可能穿过
            return false;
        }
        if !frac_less(t_lo, t_hi) {
            return false;
        }
    }
    frac_less(t_lo, t_hi)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_segs_intersect_cases() {
        // 相交
        assert!(segs_intersect((0, 0), (4, 4), (0, 4), (4, 0)));
        // 共线重叠（缝隙场景核心）
        assert!(segs_intersect((0, 2), (0, 8), (0, 4), (0, 6)));
        // 共线但不相接
        assert!(!segs_intersect((0, 2), (0, 4), (0, 6), (0, 8)));
        // 平行不共线
        assert!(!segs_intersect((0, 0), (2, 0), (0, 1), (2, 1)));
        // 只接触端点
        assert!(segs_intersect((0, 0), (2, 2), (2, 2), (4, 4)));
    }

    #[test]
    fn test_segment_crosses_hex_cases() {
        let c = (0i64, 0i64);
        assert!(segment_crosses_hex_int((-2, 0), (2, 0), c));
        assert!(segment_crosses_hex_int((-2, 1), (2, 1), c));
        assert!(!segment_crosses_hex_int((0, 2), (2, 0), c));
        assert!(!segment_crosses_hex_int((0, -2), (2, 0), c));
        assert!(!segment_crosses_hex_int((1, 1), (3, 1), c));
        assert!(segment_crosses_hex_int((2, 2), (0, 0), c));
        assert!(!segment_crosses_hex_int((-2, 2), (2, 2), c));
        assert!(!segment_crosses_hex_int((5, 5), (6, 6), c));
    }

    fn from_gap() -> Hex {
        hex::axial_from_offset(4, 2)
    }

    fn to_gap() -> Hex {
        hex::axial_from_offset(4, 4)
    }

    #[test]
    fn test_los_blocked_by_adjacent_building_gap() {
        // 两栋相邻楼房 (3,3)/(4,3)：从 (4,2) 到 (4,4) 的连线恰好沿两楼
        // 公共边（建筑缝隙）穿过——不穿任何一栋内部，但被两楼夹住 → 禁止。
        let mut map = Grid::new(20, 10);
        map.add_building(3, 3);
        map.add_building(4, 3);
        assert!(
            !map.has_los(from_gap(), to_gap()),
            "沿两相邻楼房公共边的连线应被禁止（堵缝隙）"
        );
        // 单栋楼房：沿其一边擦过仍不阻挡（原规则保留）
        let mut map2 = Grid::new(20, 10);
        map2.add_building(4, 3);
        assert!(map2.has_los(from_gap(), to_gap()), "单栋楼房擦边不应阻挡");
    }

    #[test]
    fn test_gap_blocked_for_rock_and_smoke() {
        // 岩石缝隙
        let mut m1 = Grid::new(20, 10);
        m1.add_obstacle(3, 3);
        m1.add_obstacle(4, 3);
        assert!(!m1.has_los(from_gap(), to_gap()), "岩石缝隙应禁止");

        // 烟雾缝隙
        let m2 = Grid::new(20, 10);
        let mut smoke: BTreeMap<Hex, i32> = BTreeMap::new();
        smoke.insert(hex::axial_from_offset(3, 3), 2);
        smoke.insert(hex::axial_from_offset(4, 3), 2);
        assert!(
            !m2.has_los_ex(from_gap(), to_gap(), &smoke),
            "烟雾缝隙应禁止"
        );

        // 跨类型缝隙：岩石 (3,3) + 楼房 (4,3) 相邻 → 同样禁止
        let mut m3 = Grid::new(20, 10);
        m3.add_obstacle(3, 3);
        m3.add_building(4, 3);
        assert!(!m3.has_los(from_gap(), to_gap()), "岩石+楼房缝隙应禁止");

        // 对照：单格岩石擦边不挡（原规则）
        let mut m4 = Grid::new(20, 10);
        m4.add_obstacle(4, 3);
        assert!(m4.has_los(from_gap(), to_gap()), "单格岩石擦边不应阻挡");
    }

    #[test]
    fn test_los_on_map() {
        // 岩石 (3,4)：缩放坐标中心 (6,12)
        let mut map = Grid::new(15, 9);
        map.add_obstacle(3, 4);
        assert!(!map.has_los(hex::axial_from_offset(1, 4), hex::axial_from_offset(5, 4)));
        assert!(map.has_los(hex::axial_from_offset(1, 4), hex::axial_from_offset(2, 4)));
        assert!(map.has_los(hex::axial_from_offset(2, 4), hex::axial_from_offset(3, 3)));
        assert!(!map.has_los(hex::axial_from_offset(1, 2), hex::axial_from_offset(5, 6)));
        assert!(map.has_los(hex::axial_from_offset(1, 3), hex::axial_from_offset(5, 3)));
        assert!(map.has_los(hex::axial_from_offset(1, 4), hex::axial_from_offset(5, 2)));

        // 连续岩石完全挡死一条直线
        let mut wall = Grid::new(15, 9);
        wall.add_obstacle(4, 4);
        wall.add_obstacle(5, 4);
        wall.add_obstacle(6, 4);
        assert!(!wall.has_los(hex::axial_from_offset(2, 4), hex::axial_from_offset(8, 4)));
        // 岩石在线路之外（上下各一块），视线从中间穿过 → 畅通
        let mut gap = Grid::new(15, 9);
        gap.add_obstacle(3, 3);
        gap.add_obstacle(5, 5);
        assert!(gap.has_los(hex::axial_from_offset(2, 4), hex::axial_from_offset(8, 4)));
        // 相邻格永远畅通
        let mut adj = Grid::new(15, 9);
        adj.add_obstacle(3, 4);
        assert!(adj.has_los(hex::axial_from_offset(2, 4), hex::axial_from_offset(2, 3)));
    }

    /// 海拔 LOS：连线中间格海拔**严格大于** MAX(两端) 时才被山脊禁阻。
    #[test]
    fn test_elevation_blocks_los() {
        let map = Grid::new(10, 5);
        let a = hex::axial_from_offset(0, 2);
        let b = hex::axial_from_offset(4, 2);
        assert!(!map.elevation_blocks_los(a, b), "全 0 平地不应被海拔阻挡");

        let mut m = map.clone();
        m.add_elevation(2, 2, 1);
        assert!(m.elevation_blocks_los(a, b), "中间有 +1 山脊应阻挡 0→0 视线");

        // 两端更高（2 级）时，+1 的中间格低于 MAX，不阻挡
        m.add_elevation(0, 2, 2);
        m.add_elevation(4, 2, 2);
        assert!(!m.elevation_blocks_los(a, b), "中间格低于两端较高者不应阻挡");

        // 中间格与高端同高（2）→ 严格大于才阻挡，等于 MAX 不阻挡
        m.add_elevation(2, 2, 2);
        assert!(!m.elevation_blocks_los(a, b), "中间格海拔等于 MAX 不应阻挡");

        // 中间格再高一级（3）→ 阻挡
        m.add_elevation(2, 2, 3);
        assert!(m.elevation_blocks_los(a, b), "中间格海拔大于 MAX 应阻挡");

        // 端点格本身不参与禁阻
        m.set_elevation(a, 5);
        m.set_elevation(b, 5);
        m.set_elevation(hex::axial_from_offset(2, 2), 0);
        assert!(!m.elevation_blocks_los(a, b));
    }

    #[test]
    fn test_forest_penalty() {
        let mut m = Grid::new(10, 5);
        let a = hex::axial_from_offset(0, 2);
        let b = hex::axial_from_offset(4, 2);
        assert_eq!(m.forest_penalty(a, b), 0);
        m.add_forest(2, 2);
        assert_eq!(m.forest_penalty(a, b), 1);
        // 端点森林计入
        m.add_forest(0, 2);
        assert_eq!(m.forest_penalty(a, b), 2);
        assert_eq!(m.forest_penalty(a, a), 1);
        assert_eq!(m.forest_penalty(b, b), 0);
    }
}