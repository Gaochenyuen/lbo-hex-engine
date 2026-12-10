# hexfield-ops 交付报告

通用六边形回合制策略算子库（LBO 项目）。核心算法为旧参考实现
（/home/qiruigao/spearhead-regiments-codex，只读 oracle）的**逐字移植**，
差分验证逐位一致。库内无任何游戏内容（无兵种、无 Team 枚举、无规则数值）。

## 1. 模块与公开 API

### `hex`（content/src/hex.rs 逐字移植）
- `Hex { q, r }`：`new`、`ZERO`、`distance`、`neighbors`；serde 为 `"q,r"` 字符串（与旧存档一致）
- `offset_from_axial` / `axial_from_offset` / `hex_label` / `parse_label`

### `grid`（GameMap 的通用数据模型 + 成本/桥梁内核）
- `ELEV_MIN = -2`、`ELEV_MAX = 5`
- `TerrainFlags(u8)`：`OBSTACLE / FOREST / BUILDING / WATER / ROAD / BRIDGE`（可叠加；BRIDGE 为供宿主标注的备用位，内核不读取）
- `Grid { cols, rows, cells: Vec<Cell> }`（行优先稠密存储；地图外 = 空地形、海拔 0）
  - `contains / flags_at / has_flag / set_flags / add_flag / remove_flag / hexes`
  - `add_obstacle / add_forest / add_building / add_water / add_road`（偏移坐标）
  - `set_elevation`（夹紧）/ `add_elevation` / `elevation_at` / `elevation_step_ok`
  - `move_cost`（森林 2 其余 1）/ `move_cost_half`（森林 4；车辆+道路 1；其余 2）
  - `bridge_hexes`（横向桥 + 斜向桥链，逐字移植）
  - `normalize_terrain_overlaps`（水 > 楼 > 森林 > 道路，通用标志位版）
- `take_region(remaining, kinds: &BTreeMap<Hex,u8>, start)`：`take_building_region` 的通用化（类别标签 u8）

### `los`（几何视线，精确整数算术，逐字移植）
- `Grid::has_los / has_los_ex(smoke) / los_line_cells / blocker_set(smoke) / has_los_with_blockers / elevation_blocks_los / forest_penalty`
- `hex_line_cells(from, to)`（公开自由函数；含 1e-9 偏移与去重语义）
- 内部：`hex_round / hex_center_xy / segs_intersect / segment_crosses_hex_int / shared_edge_offset` 原样保留

### `path`（通行/可达/规划，逐字移植）
- `MoverCaps { air, vehicle, foot, side: u8 }` —— 恰好携带旧 `can_step_into_ex`/`reachable_hexes_ex`/`plan_move` 读取的能力位（旧代码只读 is_air/is_foot/is_vehicle/team；无 amphibious 读取，故未设）
- `Occupancy { ground: BTreeMap<Hex,u8>, air: BTreeMap<Hex,u8> }`（格 → 阵营 id）
- `Grid::can_step_into / can_step_into_ex`（mover: `Option<&MoverCaps>`，None 语义与旧一致）
- `Grid::is_blocked(h, occupied: &BTreeSet<Hex>)`
- `Grid::reachable_hexes / reachable_hexes_ex`（半点预算 BFS/Dijkstra，向上取整进入最后一格）
- `Grid::reachable_costs_ex`（同一内核，额外返回每格最大剩余半点，供批量输出）
- `Grid::plan_move(ground, air, start, target, budget, mover, avoid_threats, danger: &BTreeMap<Hex,f32>)`
  —— 终点评分 `dist*100 + danger - rem*0.5`、BTreeMap 遍历序、prev 重建全部原样

### `vision`（rules/game/decisions.rs 视野内核，逐字移植）
- 常量 `AIR_ELEVATION_BONUS=3 / ROOFTOP_ELEVATION_BONUS=1 / OBSTACLE_ELEVATION_BONUS=1`
- `detects_ground(vision, distance, concealment)`
- `Observer { pos, side, sight, air, rooftop }`（sight 由调用方按昼夜等预折算）
- `observer_elevation_at(grid, air, rooftop, h)` / `Observer::elevation_at / elevation`
- `shooting_cell_elevation(grid, smoke, h)`（烟/森/岩/楼 +1）
- `vision_cell_elevation(grid, h)`（岩/楼 +1；森/烟只加步耗）
- `line_sight_clear(grid, from, to, from_alt, to_alt, cell_elevation)`
- `direct_los_ok(grid, smoke, attacker, attacker_h, target, target_h)`
- `los_ok_between(grid, smoke, from, to, Option<&Observer> ×2)`
- `observer_distances(grid, smoke, pos, observer_elevation, v) -> BTreeMap<Hex,i32>`（森林/烟雾 2 步；障碍格可见不可穿透）
- `SightBand { Ground1, Ground2, Ground4 }`、`unit_sight(grid, smoke, &Observer)`
- `VisionTarget { side, rooftop, concealment, cover_concealment: Option<i32> }`
- `vision(grid, smoke, observers, side, targets, contact_revealed) -> VisionResult { terrain, enemy_units, dist }`

### `rng`（rand 0.8.8 + rand_chacha 0.3.1，serde1）
- `Rng(ChaCha12Rng)`（`#[serde(transparent)]`，与裸 ChaCha12Rng 存档双向兼容）
- `seed_from_u64 / from_inner / inner / inner_mut / into_inner`
- `gen_range`（直接委托 rand 0.8 `Rng::gen_range`）、`gen::<T>`、`shuffle`（委托 `SliceRandom`）
- 实现 `RngCore + SeedableRng`，可接入 rand 生态

### `batch`（宿主每回合批量调用，全部 serde Serialize+Deserialize）
- `batch_reachable(grid, &[ReachableRequest{from,budget,caps}], &Occupancy) -> Vec<ReachableResult{hexes, remaining_half}>`
- `batch_plan_move(grid, &[PlanMoveRequest{from,target,budget,caps,avoid_threats,threat}], &Occupancy) -> Vec<Vec<Hex>>`
- `batch_los(grid, &[LosPair], smoke) -> Vec<bool>`（几何 LOS，blocker_set 预计算一次）
- `batch_direct_los(grid, smoke, &[DirectLosRequest]) -> Vec<bool>`（射击海拔模型）
- `batch_vision(grid, &VisionInput{observers,smoke,targets,contact,sides}) -> BTreeMap<u8, VisionResult>`

### `search`（通用骨架，非移植）
- `Scored<T>{score,item}`、`beam_select(candidates, width)`：按 (分数降序, 插入序号) 稳定排序；NaN 视为 -inf
- `influence_map(grid, &[(Hex, strength)]) -> BTreeMap<Hex,i32>`：多源每格 1 步衰减，取最大值，仅保留 >0

## 2. 验证

### A. 单元测试：`cargo test -p hexfield-ops` → **37 passed**
移植旧测试的具体期望（手工固定网格）：hex 标签往返、segs_intersect/segment_crosses 全用例、
楼房/岩石/烟雾缝隙 LOS、test_los_on_map 全部断言、森林移动成本、道路车辆半价、
楼房仅步兵、空中路径占用规避、海拔台阶限制、elevation_blocks_los、桥梁识别（20×10 合成图）、
视野发现距离（森林步耗/楼房阻挡，源自 visibility.rs 首个测试）、屋顶 +1 LOS（四种障碍 + 山脊）、
observer_distances 步耗/穿透、unit_sight 分档、vision dist 合并与接触发现、RNG 确定性/serde 兼容。

### B. 差分 oracle：`tests/oracle`（独立 crate，workspace 已 exclude）
path 依赖旧 content/rules（default-features=false，无 bevy）。
`cargo run --release` → **200 个随机世界全部通过**：
- 每格 move_cost / move_cost_half(±vehicle) / elevation_at；随机对 elevation_step_ok
- bridge_hexes 全等；los_line_cells 序列全等；elevation_blocks_los / forest_penalty
- blocker_set 集合全等；has_los_ex / has_los_with_blockers（每世界 60 随机对 + 随机烟雾）
- reachable_hexes / reachable_hexes_ex（每世界 12 查询：随机起点/预算 0..8/mover 含 None、
  地面 3 兵种 + 空中 3 兵种、双层随机占用、随机屋顶状态）
- plan_move 路径**逐格全等**（avoid_threats=false 与 true；true 时危险度图在 oracle 侧
  按旧 danger_at 公式用公开 Unit 方法复算后作为输入传入）
- 构造真实 GameState（new_seeded + 替换 map/units/smoke/revealed_by_contact）：
  - 单观察者 vision(team).dist ≡ 新 observer_distances（每单位）
  - unit_sight 分档全等（每单位）
  - 双方完整 vision(team)：terrain / enemy_units / dist 全等（含接触发现、屋顶/掩体隐蔽）
  - unit_elevation_at / shooting_cell_elevation / vision_cell_elevation 全等
  - direct_los_ok（30 随机单位对/世界）、los_ok_between（30 随机格对/世界）
- ChaCha12：6 种子 × 300 次混合抽样（gen_range i32/u32/usize、gen f64/f32/bool/u64、shuffle）
  逐位一致；serde 存档 旧→新、新→旧 反序列化后继续抽样一致

### C. 旧仓库保护
旧仓库为 git 工作树，`git status` 确认无任何源文件改动；
构建产物按 .cargo/config.toml 的既定共享 target-dir 写入（任务允许，未改配置）。

## 3. 语义决策
1. **稠密 Grid vs 稀疏集合**：旧 GameMap 用 BTreeSet/BTreeMap，新 Grid 用每格标志位 + i32 海拔。
   地图内语义逐位一致；地图外格视为空地形/海拔 0（旧实现允许集合含图外格，新模型不支持——
   正常游戏数据不会越界放置地形，oracle 亦只生成图内地形）。
2. **HashMap → BTreeMap**（observer_distances/dist/VisionResult）：仅改容器，算法与结果不变
   （旧代码中这些 HashMap 的迭代序不影响任何输出：聚合为 min-dist/max-vision 合并与集合并），
   换来 JSON 序列化确定性。plan_move/reachable 的 BTreeMap 与队列语义原样保留（影响平局裁决）。
3. **danger_at 外置**：旧 plan_move 的危险度依赖兵种火力规则（can_damage/eff_range），属游戏内容，
   改为调用方预计算的每格 `danger` 图输入；算法本体（沿路径累加、终点评分）逐字保留。
4. **Team → side: u8**：oracle 用 Player=0 / Ai=1 映射验证；库内无阵营概念。
5. **vision_of/eff_range 的昼夜折算外置**：Observer.sight 由调用方折算（库不含昼夜/兵种内容）。
6. **targets 合并责任在调用方**：旧 unit_at = 地面优先其次空中；批量视野输入要求宿主按此合并。
7. `take_building_region` 通用化为 `take_region`（类别 u8）；building_types/time_of_day 等纯内容未移植。
8. `is_blocked` 占用按任务要求改为通用 `&BTreeSet<Hex>`。
9. beam_select/influence_map 为新增通用骨架（无旧对应内核），不参与差分验证。

## 4. 剩余缺口 / TODO
- **图外地形**：若未来需要旧式"集合可含图外格"的行为，需给 Grid 加稀疏溢出层（当前无此需求）。
- **oracle 未覆盖**：`normalize_terrain_overlaps`/`take_region`（仅单元测试；旧函数涉及
  building_types 内容字段，通用版语义为纯标志位优先级）、`reachable_costs_ex` 的数值
  （集合已与旧 reachable_hexes_ex 全等，剩余半点为新增输出）、batch 包装层（单元测试覆盖，
  内核即已验证的单个函数）、search.rs（新增骨架）。
- **完整 GameState 战斗/回合流程**不在本库范围（规则将移植到 Luau）；oracle 已覆盖全部
  视野/LOS/移动内核的真实 GameState 对照，无需遗留 TODO。
- hexfield/render 与 host 后续已完成实现；本报告的算子结论不受影响。

## 5. 复现命令
```bash
cd /home/qiruigao/spearhead-regiments-engine
cargo test -p hexfield-ops          # 37 passed
cd tests/oracle
cargo run --release                 # ALL ORACLE CHECKS PASSED (200 random worlds)
```