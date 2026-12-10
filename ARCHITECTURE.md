# LBO Rust 后端架构

LBO = **L**uau-**B**evy-**O**perators。本仓库只包含 Rust 侧的基础设施与宿主；
游戏规则、内容、UI 组合和 AI 策略在 `spearhead-regiments` 内容仓库的 Luau 脚本中。

## 1. 仓库边界

```
┌──────────────── spearhead-regiments（内容仓库） ────────────────┐
│ game.json      入口/资源/窗口/启动/模型包/ABI                   │
│ game/**.luau   规则/内容/UI/AI                                  │
│ assets/ maps/ units/  美术与内容数据                            │
│ starter        极小启动器（读 game.json，硬编码 lbo 路径）     │
└──────────────────────────────┬──────────────────────────────────┘
                               │ --game/--data/--assets
┌──────────────────────────────▼──────────────────────────────────┐
│ spearhead-regiments-engine（本仓库）                            │
│  lbo (host)                                                     │
│   ├── Luau VM  ←→  hexfield-render (Bevy 3D + 声明式 UI)        │
│   └── ops.*    ←→  hexfield-ops  (几何/寻路/LOS/视野/搜索/RNG)   │
└─────────────────────────────────────────────────────────────────┘
```

- **内容仓库**是可替换的数据与脚本层；`lbo` 不把 Luau/美术嵌入二进制。
- **本仓库**是通用后端：`hexfield-ops`/`hexfield-render` 不依赖任何具体游戏规则，
  宿主 `lbo-host` 负责把两者接到 Luau。
- 两边通过 `--game`、`--assets`、`--data` 或 `LBO_DATA_ROOT` 关联，没有隐式相对路径；
  `lbo` 自身负责内容定位与内容根绝对路径。

## 2. 协作协议

### 2.1 状态归属

- 游戏状态的唯一权威在 Luau（普通 table），字段结构与旧版 `GameSnapshot` JSON 一致，
  便于存档/回放兼容与逐字段差分。
- 引擎与算子无状态；引擎只保存呈现缓存（实体、动画插值、模型缓存）。
- 宿主仅在脚本 `revision` 变化时拉取新的 `WorldView`/`UiTree`；空闲帧不进入脚本。

### 2.2 `WorldView` / `UiTree`

- `WorldView`：地形网格（类型/高程/障碍）、物件（模型键+变换+队色+徽章）、
  迷雾掩码、高亮、特效事件、相机指令。语义与旧版渲染器读取的视觉字段一一对应。
- `UiTree`：flexbox 容器/文本/按钮/图片/进度条的声明式树；主题来自内容仓库
  `assets/style.json` 与字体。
- 输入：引擎把鼠标/键盘/滚轮/屏幕→六角格拾取打包为事件；UI 动作以
  `{id, kind, payload}` 回传，动作词汇由游戏脚本定义。

### 2.3 算子边界

- 算子输入输出是紧凑数值数组（q/r、代价、高程、障碍标志），不是全量状态 JSON。
- 几何/寻路/LOS/视野/搜索/RNG 循环在 Rust；Luau 只做策略组合与规则判定。
- AI 每回合一次：Luau 生成候选 → 批量算子计算可达/威胁/LOS → Luau 筛选/beam
  组合 → 输出行动序列。

### 2.4 确定性

- RNG 由 `hexfield-ops` 提供（ChaCha12，种子化、跨平台一致）；Luau 不使用
  `math.random`。
- 状态序列化键序固定；遍历使用数组或显式排序键。
- 回放 = 初始场景 + 输入事件序列；与旧版语义一致。

## 3. 模块

### `hexfield/ops`

- `hex`：轴向坐标、距离、邻接、偏移/轴向转换、标签。
- `grid`：行优先稠密网格、地形标志、成本、桥梁、区域选取。
- `path`：通行判定、可达域、Dijkstra/A*、`plan_move`。
- `los`/`vision`：整数几何视线、遮挡、观察者距离、视野合并。
- `batch`：宿主每回合批量调用（可达、路径、LOS、视野）。
- `rng`：ChaCha12 确定性随机数。
- `search`：beam 选择、影响图等通用骨架。

### `hexfield/render`

- `view`/`app`/`world`：Bevy 0.16 场景、地形/建筑/HVM 模型、迷雾、标记、特效、
  支援演出、小地图。
- `ui`/`ui/templates`：声明式 UI 实例化、主题、按钮/文本居中、输入与光标。
- `headless`/`examples`：无窗口离屏渲染与截图（测试/画廊）。
- feature `military-models`：内置程序化军事模型包；其他游戏可关闭并注册自己的模型。
- feature `wayland`：Linux 原生 Wayland（`wayland-dlopen`），由 `build.py` 按需开启。

### `host`

- `main.rs`：`starter` / `run` / `headless` / `shot` / `shortcut` 模式；默认生成
  starter，不自动查找 game.json；Linux 后端选择与 Wayland→X11 回退。
- `starter.rs`：生成平台极小启动器（Linux `sh` / macOS `.command` / Windows `.cmd`），
  硬编码生成时 lbo 的绝对路径。
- `game.rs`：`game.json` 清单、host ABI、内容根/入口/模型包路径。
- `model_pack.rs`：运行时 HVM 模型包加载（`models.kind=hvm`）。
- `lua.rs`：Luau VM、模块加载、宿主 API（日志、数据文件、JSON）。
- `bind.rs`：`ops.*` 批量算子绑定。
- `window.rs`：Bevy ↔ Luau 帧循环、输入/UI 动作、视图/UI revision 缓存。

### `tests/oracle`

独立 crate（workspace 已 exclude），path 依赖旧参考仓库的 content/rules，
对 `hexfield-ops` 做逐位差分。运行：

```bash
cd tests/oracle && cargo run --release
```

## 4. 构建与平台

`build.py` 是唯一编译入口：

- 探测 OS/架构/session/toolchain；
- Linux Wayland 会话启用 `wayland` 特性，X11 会话构建 X11 后端；
- Windows/macOS 使用原生后端；
- 输出 `target/<profile>/lbo`，可 `--out` 复制到任意路径；
- 一个 `lbo` 通过不同内容根的 `game.json` 服务多个游戏；
- 不启动游戏、不读写存档。starter 负责读取游戏目录清单，lbo 按显式 `--data`
  运行；不再自动查找内容根。

直接 `cargo build` 仍可用于开发，但不会自动加入 Wayland 支持；跨平台交付请用
`python3 build.py`。

## 5. 一致性验证

1. **规则差分**：内容仓库 `tests/` 用同一场景/输入序列驱动旧版 rules cdylib
   与新 Luau 规则，逐回合比较规范化 `GameSnapshot`。
2. **算子差分**：`tests/oracle` 对寻路/LOS/视野/RNG 逐例对拍。
3. **视觉差分**：同一 `WorldView` 的新旧渲染器离屏截图对比。
