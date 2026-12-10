//! # hexfield-ops
//!
//! 六边形回合制策略游戏（含战争迷雾）的**通用** Rust 算子库。
//!
//! - 不含任何具体游戏内容：无兵种、无阵营枚举、无规则数值；
//!   输入/输出均为纯数值数据（六边形坐标、成本数组、标志位、能力描述符）。
//! - 核心算法为旧参考实现的**逐字移植**，保证结果逐位一致
//!   （差分验证见 `tests/oracle` 独立 crate）。
//!
//! 模块：
//! - [`hex`]：轴向坐标、距离、邻居、偏移转换、标签；
//! - [`grid`]：网格地形标志/海拔、移动成本、桥梁识别；
//! - [`los`]：几何视线（精确整数算术）与海拔 LOS；
//! - [`path`]：通行判定、可达范围（半点预算 Dijkstra）、路径规划；
//! - [`vision`]：统一有效海拔模型的视野/射击视线与阵营聚合；
//! - [`rng`]：ChaCha12 确定性随机流（serde 兼容旧存档）；
//! - [`batch`]：宿主每回合批量调用的 serde 友好 API；
//! - [`search`]：束搜索骨架与多源影响力衰减。

pub mod batch;
pub mod grid;
pub mod hex;
pub mod los;
pub mod path;
pub mod rng;
pub mod search;
pub mod vision;

pub use grid::{Cell, Grid, TerrainFlags, ELEV_MAX, ELEV_MIN};
pub use hex::{axial_from_offset, hex_label, offset_from_axial, parse_label, Hex};
pub use path::{MoverCaps, Occupancy};
pub use rng::Rng;
pub use vision::{Observer, SightBand, VisionResult, VisionTarget};