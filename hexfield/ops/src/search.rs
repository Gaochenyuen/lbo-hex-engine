//! 通用搜索骨架：束搜索（beam search）候选筛选与多源影响力衰减。
//!
//! 供 AI 策略层扩展使用；不含有任何具体游戏的评估规则。

use crate::grid::Grid;
use crate::hex::Hex;
use std::collections::{BTreeMap, VecDeque};

/// 带分数的候选项。
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Scored<T> {
    pub score: f32,
    pub item: T,
}

/// 束筛选：按 (分数降序, 插入序号升序) 稳定排序后取前 `width` 个。
///
/// 确定性平局裁决：同分候选按输入顺序保留，保证回放/联机一致。
/// NaN 分数视为负无穷（排在最后），不会破坏确定性。
pub fn beam_select<T>(candidates: impl IntoIterator<Item = Scored<T>>, width: usize) -> Vec<T> {
    let key = |s: f32| if s.is_nan() { f32::NEG_INFINITY } else { s };
    let mut indexed: Vec<(usize, Scored<T>)> = candidates.into_iter().enumerate().collect();
    indexed.sort_by(|a, b| {
        key(b.1.score)
            .total_cmp(&key(a.1.score))
            .then_with(|| a.0.cmp(&b.0))
    });
    indexed.truncate(width);
    indexed.into_iter().map(|(_, s)| s.item).collect()
}

/// 多源影响力衰减（通用辅助，非旧内核移植）：
/// 每个源 `(hex, strength)` 以每格 1 的步耗向外扩散，格值为
/// `max(strength - 六边形最短路程)`，仅保留 > 0 的格（源格需 strength > 0）。
/// 只统计地图内格子；多个源取最大值。
pub fn influence_map(grid: &Grid, sources: &[(Hex, i32)]) -> BTreeMap<Hex, i32> {
    let mut out: BTreeMap<Hex, i32> = BTreeMap::new();
    for &(src, strength) in sources {
        if strength <= 0 || !grid.contains(src) {
            continue;
        }
        let mut best: BTreeMap<Hex, i32> = BTreeMap::new();
        let mut queue: VecDeque<(Hex, i32)> = VecDeque::new();
        best.insert(src, strength);
        queue.push_back((src, strength));
        while let Some((h, val)) = queue.pop_front() {
            if val <= 1 {
                continue; // 下一步衰减到 0，不再扩展
            }
            for n in h.neighbors() {
                if !grid.contains(n) {
                    continue;
                }
                let nv = val - 1;
                if nv > best.get(&n).copied().unwrap_or(0) {
                    best.insert(n, nv);
                    queue.push_back((n, nv));
                }
            }
        }
        for (h, v) in best {
            let e = out.entry(h).or_insert(0);
            *e = (*e).max(v);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn beam_tie_break_by_insertion_order() {
        let cands = vec![
            Scored { score: 1.0, item: "a" },
            Scored { score: 3.0, item: "b" },
            Scored { score: 3.0, item: "c" },
            Scored { score: 2.0, item: "d" },
        ];
        assert_eq!(beam_select(cands.clone(), 2), vec!["b", "c"]);
        assert_eq!(beam_select(cands.clone(), 3), vec!["b", "c", "d"]);
        assert_eq!(beam_select(cands, 0), Vec::<&str>::new());
    }

    #[test]
    fn beam_nan_deterministic() {
        let cands = vec![
            Scored { score: f32::NAN, item: 0 },
            Scored { score: 1.0, item: 1 },
        ];
        assert_eq!(beam_select(cands, 1), vec![1]);
    }

    #[test]
    fn influence_falloff() {
        let grid = Grid::new(10, 8);
        let src = crate::hex::axial_from_offset(4, 3);
        let m = influence_map(&grid, &[(src, 3)]);
        assert_eq!(m[&src], 3);
        for n in src.neighbors() {
            assert_eq!(m[&n], 2);
        }
        assert_eq!(m.len(), 1 + 6 + 12); // 半径 2 的 hex 球（地图内）
        // 多源取最大
        let src2 = crate::hex::axial_from_offset(5, 3);
        let m2 = influence_map(&grid, &[(src, 3), (src2, 1)]);
        assert_eq!(m2[&src2], 2);
    }
}