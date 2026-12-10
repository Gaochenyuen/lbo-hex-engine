# hexfield / LBO — Rust 后端

LBO（Luau + Bevy + Operators）通用运行时与 Rust 后端。同一个 `lbo` 二进制可按
各内容仓库的 `game.json` 服务多个不同游戏；《Spearhead Regiments》是第一个内容包。

| 部分 | crate | 职责 |
|---|---|---|
| 通用算子库 | `hexfield/ops` | 六角几何、批量寻路、LOS、视野、搜索、确定性 RNG；无游戏内容 |
| 通用渲染引擎 | `hexfield/render` | Bevy 0.16 六角世界、模型/地形/特效/兵牌、声明式 UI；只消费 `WorldView`/`UiTree` |
| 游戏宿主 | `host` | 嵌入 Luau VM、读取 `game.json`、桥接引擎与算子，产出 `lbo` |
| 差分 oracle | `tests/oracle` | 算子内核与旧参考实现逐位对拍（独立 crate，workspace 已 exclude） |

**本仓库不含美术/地图/单位/Luau 内容。** 每个游戏内容仓库有自己的
`game.json`（入口、assets、窗口/快捷方式名、启动默认值、模型包、host ABI）。
`lbo` 通过 `--data` / `LBO_DATA_ROOT` 显式指定内容根，**不再自动查找 game.json**；
玩家侧用生成的极小 `starter` 读取游戏目录清单并启动同一份 lbo。

### 多游戏清单

```json
{
  "format": "lbo-game",
  "host_abi": 1,
  "id": "my-game",
  "name": "My Game",
  "entry": "scripts/main.luau",
  "assets": "assets",
  "start": { "op": "menu", "seed": 1, "ai": "v1" },
  "models": {
    "kind": "hvm",
    "dir": "assets/models",
    "bindings": { "Tank": { "0": "tank.hvm" } }
  }
}
```

Luau 侧通过 `host.game` 读取清单，通过 `host.host_abi` 检查 ABI；宿主负责
`init/on_input/tick/get_view/get_ui/revision/ui_revision` 这些通用入口。
`models.kind` 支持 `builtin`（内置军事模型包）、`hvm`（运行时 HVM 静态网格包）
和 `none`。新增完全不同形态的 Rust 能力时，仍需要扩展 engine 并重新构建 `lbo`。

## 构建

需要 Python 3.9+、Rust 工具链（rustup）和本机 C 链接器：

- **Linux**：`cc`/`gcc`/`clang`；运行需要 Vulkan/OpenGL 驱动。Wayland
  使用 winit 的 `wayland-dlopen`，构建期不需要 `libwayland-dev`。
- **Windows**：Rust MSVC 工具链 + Visual Studio Build Tools（或 GNU 工具链 + gcc）。
- **macOS**：Xcode Command Line Tools（`xcode-select --install`）。

```bash
python3 build.py                 # release，产物 target/release/lbo
python3 build.py --debug         # dev，产物 target/debug/lbo
python3 build.py --out ~/bin/lbo # 构建后复制到指定文件或目录
python3 build.py --json          # 适合脚本读取的构建结果
python3 build.py --dry-run       # 只探测并打印 cargo 命令
```

`build.py` 会辨认：

1. 当前操作系统、CPU 架构和 Rust host triple；
2. Linux 的显示会话类型（`XDG_SESSION_TYPE` / `WAYLAND_DISPLAY` / `DISPLAY`）；
3. 本机 cargo/rustc/链接器与 MSVC/GNU 工具链情况；
4. 目标平台（`--target` 交叉编译时按三元组而不是当前会话选择特性）。

Linux 上：

- **X11 会话**：构建 X11 后端（Bevy 的 x11 特性）。
- **Wayland 会话**：额外启用 `wayland` 特性（`--features wayland`），
  同时保留 X11 作为回退。
- `--backend x11` 强制不编译 Wayland；`--backend both` / `wayland`
  显式编译 Wayland；`--backend native` 在 Linux 等同 X11。
- 没有显示会话（SSH/tty）时默认构建 X11 后端，仍可在有显示的机器上运行。

Windows/macOS 使用系统原生窗口后端，不涉及 X11/Wayland 特性。

### 为什么 Wayland 不放在默认特性里

`wayland` 特性依赖 Linux 专用的可选 `winit` 依赖。把它放进默认特性会让
Windows/macOS 的默认 `cargo build` 失败；因此它由 `build.py` 按会话显式开启。
直接运行 `cargo build --release` 得到的是 X11-only 版本，仍可通过 Xwayland 运行。
日常构建请用 `python3 build.py`。

## 运行

`lbo` 是完整运行时，但**不再自动查找 game.json**。默认行为是生成极小的
`starter`，由 starter 读取游戏目录的 `game.json` 并启动硬编码路径的 lbo。

```bash
# 构建
python3 build.py                 # target/release/lbo

# 生成 starter（当前目录）
./target/release/lbo

# 或指定输出目录
./target/release/lbo starter --out /path/to/game

# 把 starter 复制到游戏目录后运行
cd /path/to/game
./starter
```

starter 文件名按平台：

- Linux：`starter`
- macOS：`starter.command`
- Windows：`starter.cmd`

starter 内部硬编码**生成时 lbo 的绝对路径**，并把自身收到的参数透传给 lbo：

```text
<lbo 绝对路径> <参数...> --data <starter 所在目录>
```

因此同一台机器上，可以只保留一份 lbo，把多个游戏目录各放一个 starter。

开发时直接运行 lbo 需要显式 `--data`：

```bash
./target/release/lbo run --data ../spearhead-regiments
./target/release/lbo --data ../spearhead-regiments --start new_deploy --seed 7
./target/release/lbo headless --data ../spearhead-regiments
./target/release/lbo shortcut --data ../spearhead-regiments --out ~/Desktop
```

`--data` / `LBO_DATA_ROOT` / 显式 `--game`、`--assets` 是唯一的内容根来源；
不会根据可执行文件位置或当前目录自动推断。

`lbo shortcut` 按系统生成 `.desktop` / `.lnk` / `.app`，内部保存 `lbo` 的绝对
路径和内容根工作目录；快捷方式可以移动到任意目录，不依赖 Python。

## 测试

```bash
python3 test.py                  # 自动定位内容仓库 assets，跑算子 + 渲染测试
python3 test.py -p hexfield-ops  # 只跑算子测试
python3 test.py -p hexfield-render --lib -- --nocapture
```

渲染器的模型/地形/UI 测试要读内容仓库的美术资产，`test.py` 会自动设置
`HEXFIELD_ASSETS`；内容仓库不在默认并列位置时用 `--content` 或
`LBO_CONTENT_ROOT` 指定。直接 `cargo test` 时需要自行设置
`HEXFIELD_ASSETS=/path/to/content/assets`，否则视觉测试会因为缺少资产而失败。

```bash
cargo build --release -p lbo-host

# 算子差分（需要旧的只读 oracle 仓库）
cd tests/oracle
cargo run --release
```

内容层的 Luau 自检、主菜单/教程无头流程、与旧版规则对拍都在内容仓库的
`tests/` 中执行；它们通过 `LBO_BIN` 指向本仓库构建出的 `lbo`。

## 目录

```
build.py             系统/会话感知构建器（唯一编译入口）
host/                Luau 宿主 + 原生启动器（lbo）
test.py              测试入口（自动指向内容仓库 assets）
Cargo.toml           workspace
hexfield/ops/        通用算子库
hexfield/render/     通用 Bevy 渲染引擎
tests/oracle/        算子差分 crate
target/              cargo 产物（git 忽略）
```

## 相关仓库

- `spearhead-regiments`：美术资产、地图、单位数据、Luau 规则/UI/AI、差分测试，
  发行时放入 `lbo`。
- `spearhead-regiments-codex`：旧版参考实现，只读 oracle。

## License

见 [LICENSE](LICENSE)。
