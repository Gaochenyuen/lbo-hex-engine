# LBO Hex Engine 架构

LBO = **L**uau + **B**evy + **O**perators。

`lbo-hex-engine` 是面向六角格、回合制、战争迷雾类策略游戏的通用运行时与
后端库。它不包含任何具体游戏规则、关卡、兵种或美术内容；这些全部由游戏内容
仓库提供。

## 1. 意图

目标不是给某一款游戏写一个专用引擎，而是提供一个稳定的“**内容驱动的策略游戏
运行时**”：

- 一套 Rust 后端库，可被多个游戏复用；
- 一个 `lbo` 可执行文件，可按不同内容仓库的 `game.json` 加载不同游戏；
- 游戏逻辑、规则、内容、UI 组合、AI 策略全部在 Luau；
- 美术、地图、单位数据全部在内容仓库的 assets 中；
- 玩家侧启动不依赖 Python、cargo 或脚本解释器；
- 需要新引擎能力时才重新编译，普通内容/模式/关卡不需要。

## 2. 仓库边界

```
┌──────────────── 游戏内容仓库（多个） ────────────────┐
│ game.json       清单：入口/资源/窗口/启动/模型包/ABI  │
│ game/**.luau    规则、内容、UI、AI                    │
│ assets/ maps/ units/  美术与内容数据                  │
│ starter         极小启动器（生成物，不提交）          │
└──────────────────────────┬───────────────────────────┘
                           │ --data <内容根>
┌──────────────────────────▼───────────────────────────┐
│ lbo-hex-engine（本仓库）                              │
│  lbo                                                  │
│   ├── Luau VM  ←→  hexfield-render（Bevy 3D + UI）    │
│   └── ops.*    ←→  hexfield-ops（几何/寻路/LOS/RNG）  │
└───────────────────────────────────────────────────────┘
```

- **版本控制边界**：本仓库不含具体游戏的 assets、Luau 脚本或关卡。
- **运行时边界**：`lbo` 通过显式 `--data` 或 `LBO_DATA_ROOT` 读取内容根，
  不根据自身位置自动猜测游戏。
- **玩家入口**：`lbo` 生成一个极小的 `starter`；starter 读取所在游戏目录的
  `game.json`，用生成时记录的 lbo 路径启动游戏。

## 3. 组件

| 组件 | crate/文件 | 职责 |
|---|---|---|
| 通用算子 | `hexfield/ops` | 六角几何、网格、批量寻路、LOS、视野、搜索、确定性 RNG |
| 渲染/UI 引擎 | `hexfield/render` | Bevy 六角世界、地形/模型/特效/兵牌、声明式 UI |
| 宿主 | `host` | Luau VM、`ops` 绑定、帧循环、窗口/无头模式、`lbo` CLI |
| 清单 | `host/src/game.rs` | `game.json`、host ABI、入口/assets/模型包路径 |
| 模型包 | `host/src/model_pack.rs` | 运行时 HVM 静态模型加载 |
| starter | `host/src/starter.rs` | 生成平台极小的启动器 |
| 构建 | `build.py` | OS/架构/显示会话/工具链感知的构建 |
| 算子差分 | `tests/oracle` | 与参考实现逐位对比（独立 crate） |

## 4. `game.json`

每个内容仓库在根目录提供 `game.json`。字段：

```json
{
  "format": "lbo-game",
  "version": 1,
  "host_abi": 1,
  "id": "my-game",
  "name": "My Game",
  "window_title": "My Game",
  "shortcut_name": "My Game",
  "entry": "game/main.luau",
  "assets": "assets",
  "window_width": 1600,
  "window_height": 900,
  "start": { "op": "menu", "seed": 42, "ai": "v1" },
  "models": { "kind": "none" },
  "screenshot": { "module": "shot_view", "op": "menu" }
}
```

- `entry`：相对内容根的 Luau 入口；模块根为入口文件所在目录。
- `assets`：相对内容根的资产目录，Bevy AssetServer 以此为基础路径。
- `start`：默认启动参数；命令行 `--start/--seed/--ai` 可覆盖。
- `models.kind`：`builtin`、`hvm`、`none`。
- `host_abi`：高于当前 `HOST_ABI` 时拒绝启动。
- `screenshot`：`lbo shot` 的默认模块/op/尺寸。

缺省 `game.json` 时兼容旧布局 `game/main.luau` + `assets/`，用于迁移。

## 5. Luau 宿主 ABI

游戏表（`main.luau` 的返回值）按需实现：

- `init(cfg)`：初始化游戏，返回可选 `{screen, view?, ui?}`；
- `on_input(events, dt)`：处理输入/UI action；
- `tick(dt)`：推进动画/计时/AI 播放；
- `get_view(cached_scene)`：返回 `WorldView`；
- `get_ui()`：返回 `UiTree`；
- `revision()` / `ui_revision()`：版本号，宿主据此按需拉取；
- `command(op, args)`：命令入口（无头测试/工具）；
- `snapshot()`：状态快照（可选）；
- `ui_validate()`：UI 反序列化自检（可选）。

宿主向脚本提供：

- `host.game` / `host.config`：当前 `game.json` 的完整配置；
- `host.host_abi`：宿主 ABI 版本；
- `host.data_root`：内容根；
- `host.read_file` / `write_file` / `list_dir` / `json_encode` / `json_decode`；
- `host.log`；
- `ops.*` 批量算子绑定。

`screen` 目前映射到引擎的 `MainMenu` / `InGame` 两个状态；需要第三个顶层状态
时应扩展引擎，而不是把状态逻辑塞进 Rust。

## 6. `WorldView` / `UiTree`

### WorldView

游戏脚本每帧按需输出：

- 地形：列/行、类型、高程、障碍、森林、建筑、水域、道路；
- 自定义地块：`map.terrain` 的「格 → 类型字符串」，外观由内容包的
  `assets/terrain.json` 定义（颜色、高度、树/岩石装饰）；规则语义由内容包把类型
  映射到内置基础类型后自行展开；
- 单位：模型键、阵营、坐标、朝向、血量、动画/姿态；
- 迷雾、高亮、路径、据点、特效事件、相机指令。

引擎只按字符串键和数值解释，不知道兵种与规则。新增普通自定义地块只需增加
`terrain.json` 条目与地图数据，不需要重新编译 `lbo`。

### UiTree

声明式 flexbox 树：

- `node` / `text` / `button` / `image` / `progress` / `scroll` / `minimap`
- 模板库、主题（`assets/style.json`）、字体；
- UI action `{id, kind, payload}` 回传给 Luau。

PNG 等图片通过 `kind = "image"` + `image = "相对 assets 的路径"` 在运行时加载，
不需要重新编译。

## 7. 模型包

模型注册表是字符串键 → 模型构建器/静态模板。

- `builtin`：编译期内置的通用模型包（可按构建特性关闭）；
- `hvm`：运行时静态 HVM 车体/炮塔网格包，由 `game.json` 的
  `models.dir` + `models.bindings` 指定；
- `none`：使用占位/自定义模型键。

新增 HVM 静态模型不需要重新编译；新增程序化 Rust 模型、步兵动画、运行时旋翼、
新模型格式或新徽章逻辑需要扩展引擎并重新构建 `lbo`。

## 8. 启动器与发行

- `lbo` 是完整运行时，必须显式拿到内容根（`--data` / `LBO_DATA_ROOT`）。
- 无参数运行 `lbo` 只生成 `starter`，不读取 `game.json`。
- starter 平台相关：
  - Linux：`starter`（原生 ELF）
  - Windows：`starter.exe`（GUI 子系统）
  - macOS：`starter.app`（原生 Mach-O 应用包）
- starter 是原生程序，不打开额外终端/控制台；它读取自身目录的 `game.json`，
  使用生成时 lbo 的绝对路径，并追加 `--data <自身目录>`。
- Linux/Windows 把 lbo 路径嵌在 starter 二进制内；macOS 写入
  `starter.app/Contents/Resources/lbo.path`。macOS 不改写 Mach-O，避免破坏
  ld64 写入的 ad-hoc 代码签名。
- 同一台机器可以只保留一份 lbo，把多个 starter 复制到多个游戏目录。
- lbo 移动位置后需要重新生成 starter。

## 9. 构建

`build.py` 识别：

- OS、CPU、Rust host triple；
- Linux 显示会话（Wayland/X11）；
- 本机 C 链接器、MSVC/GNU 工具链；
- 可选 `--target` 交叉编译。

Linux 默认同时编译 `wayland` 特性与 X11 后端，便于二进制跨桌面会话复制；
`--backend x11` 可裁掉 Wayland 支持。Windows/macOS 使用系统原生窗口后端。
`build.py` 是唯一推荐编译入口。

## 10. 确定性与测试

- RNG 由 `hexfield-ops` 提供（ChaCha12，种子化、跨平台一致）；
- 状态序列化键序固定；
- 算子差分测试在 `tests/oracle`；
- 渲染/UI 单元测试在 `hexfield/render`；
- 内容层的规则/UI/菜单/新手流程测试在各自内容仓库。

## 11. 边界

- 一个 lbo 服务多个游戏的前提是它们共享同一 host ABI 与 `WorldView`/`UiTree`
  协议。
- 新模式若只是在 Luau 中复用现有屏幕/控件/输入，不需要重新编译。
- 新顶层 AppState、新控件、新输入事件、新资源格式、新 Rust 模型能力，需要扩展
  引擎并重新构建 lbo。
- 目前 ABI 版本通过 `game.json` 的 `host_abi` 校验，但尚未在启动时逐项验证
  必需函数是否存在。
