# LBO Hex Engine

LBO = **L**uau + **B**evy + **O**perators。

一个面向六角格、回合制、战争迷雾策略游戏的内容驱动引擎：Rust 提供算子、3D
渲染、声明式 UI 和 Luau 宿主；具体游戏规则、内容、界面和 AI 全部由内容仓库的
Luau 与 assets 提供。

同一个 `lbo` 可执行文件可以按不同 `game.json` 服务多个游戏，不需要为每个游戏
重新编译 Rust。仓库本身不包含任何具体游戏的关卡、兵种或美术。

## 包含什么

| 部分 | 位置 | 说明 |
|---|---|---|
| 通用算子库 | `hexfield/ops` | 六角几何、批量寻路、LOS、视野、搜索、确定性 RNG |
| 渲染/UI 引擎 | `hexfield/render` | Bevy 3D 六角世界、模型、特效、兵牌、声明式 UI |
| 宿主 | `host` | Luau VM、`ops` 绑定、窗口/无头模式、`lbo` CLI |
| 构建 | `build.py` | 系统/会话/工具链感知的构建 |
| 测试 | `test.py` | 自动定位内容仓库 assets 的测试入口 |

## 环境要求

- Python 3.9+（仅构建/测试脚本使用，不是游戏运行依赖）
- Rust 工具链（rustup）
- C 链接器
  - Linux：`cc`/`gcc`/`clang`，运行需要 Vulkan/OpenGL 驱动
  - Windows：MSVC + Visual Studio Build Tools，或 GNU 工具链
  - macOS：Xcode Command Line Tools

## 构建

```bash
python3 build.py                 # release，产物 target/release/lbo
python3 build.py --debug         # debug
python3 build.py --out ~/bin/lbo # 复制到指定路径
python3 build.py --json          # 机器可读结果
python3 build.py --dry-run       # 只打印构建命令
```

`build.py` 会识别 OS、架构、Linux Wayland/X11 会话和本机工具链。Linux 上：

- X11 会话构建 X11 后端；
- Wayland 会话额外启用 `wayland` 特性，并保留 X11 回退；
- 没有显示环境时默认构建 X11 后端。

Windows/macOS 使用系统原生窗口后端。日常构建请用 `build.py`，不要依赖直接
`cargo build` 的平台特性差异。

## 开发一个游戏

一个最小内容仓库：

```text
my-game/
  game.json
  game/
    main.luau
  assets/
    style.json
```

### `game.json`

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
  "models": { "kind": "none" }
}
```

常用字段：

| 字段 | 作用 |
|---|---|
| `entry` | Luau 入口，模块根为它所在目录 |
| `assets` | 资产目录 |
| `window_title` / `shortcut_name` | 窗口与快捷方式名称 |
| `start` | 默认启动参数，可被命令行覆盖 |
| `models.kind` | `none` / `builtin` / `hvm` |
| `host_abi` | 宿主 ABI 版本 |
| `screenshot` | `lbo shot` 的默认模块/op/尺寸 |

完整字段见 [ARCHITECTURE.md](ARCHITECTURE.md)。

### Luau 入口

`game/main.luau` 返回一个游戏表。按需实现：

```lua
local game = {}

function game.init(cfg)
    return { screen = "menu" }
end

function game.on_input(events, dt)
    -- 处理点击/按键/UI action
end

function game.tick(dt)
    -- 推进动画、计时器、AI 播放
end

function game.get_view(cached_scene)
    return {
        revision = revision,
        scene_revision = scene_revision,
        map = { cols = 0, rows = 0 },
        sides = {},
        units = {},
    }
end

function game.get_ui()
    return { root = { id = "root", kind = "node", children = {} } }
end

function game.revision() return revision end
function game.ui_revision() return ui_revision end
function game.command(op, args) return {} end
function game.snapshot() return {} end

return game
```

脚本可读取：

```lua
host.game.id
host.game.name
host.game.start
host.host_abi
host.data_root
host.read_file / host.write_file / host.list_dir
host.json_encode / host.json_decode
ops.*
```

`WorldView`、`UiTree`、输入事件和 UI action 的协议见
[ARCHITECTURE.md](ARCHITECTURE.md) 与 `hexfield/render` 源码。

### 运行

开发时直接用 lbo，显式指定内容根：

```bash
./target/release/lbo run --data /path/to/my-game
./target/release/lbo headless --data /path/to/my-game
./target/release/lbo --data /path/to/my-game --start new_game --seed 7
```

`lbo` **不会自动查找**游戏目录。

### 生成 starter

面向玩家/发行时，用极小的 starter 代替把 lbo 放进游戏目录：

```bash
./target/release/lbo starter --out /path/to/my-game
cd /path/to/my-game
./starter
```

starter 文件名：

- Linux：`starter`
- Windows：`starter.exe`（GUI 子系统，无控制台）
- macOS：`starter.app`（原生应用包）

starter 会读取所在目录的 `game.json`，使用生成时记录的 lbo 绝对路径启动
游戏，并把自身的参数透传给 lbo。Linux/Windows 把路径写在二进制内；macOS
写入 `starter.app/Contents/Resources/lbo.path`，不修改 Mach-O，因此不会破坏
可执行文件已有的代码签名。starter 是原生程序，不会打开额外终端/控制台。

lbo 移动位置后，需要重新生成 starter。

### 图片/关卡插画

UI 树支持 PNG 图片：

```lua
{
    kind = "image",
    image = "themes/level-01.png",
    style = {
        position_type = "absolute",
        left = 0,
        top = 0,
        width = "100%",
        height = "100%",
    },
}
```

把文件放到 `assets/themes/level-01.png` 即可，路径相对 `game.json` 的 `assets`
目录。新增 PNG 不需要重新编译 lbo。

当前图片按 `style.width/height` 拉伸；需要等比裁切/留白时，需要扩展渲染引擎。

### 模型包

`models.kind`：

- `none`：使用占位模型或自定义模型键；
- `builtin`：使用编译进 lbo 的通用内置模型包；
- `hvm`：运行时加载内容仓库的 HVM 静态网格。

HVM 示例：

```json
{
  "models": {
    "kind": "hvm",
    "dir": "assets/models",
    "bindings": {
      "Tank": { "0": "tank.hvm" },
      "Truck": { "1": "truck.hvm" }
    }
  }
}
```

HVM 目前支持静态车体/炮塔；程序化模型、步兵动画、旋翼、新格式需要扩展引擎并
重新构建 lbo。

## 发行

推荐布局：

```text
my-game/
  starter             # 极小，可复制到其他游戏目录
  game.json
  game/
  assets/
```

同一台机器可以只保留一份 lbo，把多个 starter 复制到多个游戏目录。目标机需要
与 lbo 同 OS/架构的二进制和可用的图形驱动，不需要 Python/Rust。

## 测试

```bash
python3 test.py                  # 自动定位内容仓库 assets，跑算子 + 渲染测试
python3 test.py -p hexfield-ops  # 只跑算子
python3 test.py -p hexfield-render --lib
```

渲染测试需要内容仓库的 assets；`test.py` 会自动查找并列的内容仓库并设置
`HEXFIELD_ASSETS`。也可用 `--content DIR` 或 `LBO_CONTENT_ROOT` 指定。

算子差分：

```bash
cd tests/oracle
cargo run --release
```

## 目录

```text
build.py             系统/会话感知构建器
test.py              测试入口
Cargo.toml           workspace
hexfield/ops/        通用算子库
hexfield/render/     通用 Bevy 渲染/UI 引擎
host/                Luau 宿主、lbo CLI、starter 生成
tests/oracle/        算子差分 crate
target/              cargo 产物（git 忽略）
```

## 边界

- 同一个 lbo 服务多个游戏的前提是遵守相同的 host ABI 与 `WorldView`/`UiTree`
  协议。
- 新游戏模式如果只是 Luau 状态机、复用已有屏幕/控件/输入，不需要重新编译。
- 新顶层 AppState、新控件、新输入、新资源格式、新 Rust 模型能力，需要扩展引擎
  并重新构建 lbo。
