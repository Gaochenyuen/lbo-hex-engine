# hexfield / LBO — Rust 后端

《Spearhead Regiments》LBO 重构版的 Rust 后端项目，包含：

| 部分 | crate | 职责 |
|---|---|---|
| 通用算子库 | `hexfield/ops` | 六角几何、批量寻路、LOS、视野、搜索、确定性 RNG；无游戏内容 |
| 通用渲染引擎 | `hexfield/render` | Bevy 0.16 六角世界、模型/地形/特效/兵牌、声明式 UI；只消费 `WorldView`/`UiTree` |
| 游戏宿主 | `host` | 嵌入 Luau VM，桥接引擎与算子，产出 `lbo` 可执行文件 |
| 差分 oracle | `tests/oracle` | 算子内核与旧参考实现逐位对拍（独立 crate，workspace 已 exclude） |

**本仓库不含美术/地图/单位/Luau 内容。** 游戏内容与启动脚本在独立的
`spearhead-regiments` 内容仓库中；`lbo` 运行时通过 `--game` / `--assets` /
`--data` 或 `LBO_DATA_ROOT` 指向内容仓库。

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

编译产物本身是通用宿主，需要内容仓库提供 `game/`、`assets/`、`maps/`、`units/`：

```bash
# 在内容仓库中（推荐，run.py 会自动找到本仓库 target/<profile>/lbo）
python3 run.py

# 或直接指定二进制
python3 run.py --lbo ../spearhead-regiments-engine/target/release/lbo

# 直接运行二进制（必须显式给内容路径）
./target/release/lbo run \
  --game ../spearhead-regiments/game \
  --data ../spearhead-regiments \
  --assets ../spearhead-regiments/assets
```

内容仓库的 `run.py` 只负责启动，不编译；构建永远发生在本仓库的 `build.py`。
`--lbo` / `LBO_BIN` / `LBO_ENGINE_ROOT` 的优先级和行为见内容仓库 README。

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
test.py              测试入口（自动指向内容仓库 assets）
Cargo.toml           workspace
hexfield/ops/        通用算子库
hexfield/render/     通用 Bevy 渲染引擎
host/                Luau 宿主与 lbo 二进制
tests/oracle/        算子差分 crate
target/              cargo 产物（git 忽略）
```

## 相关仓库

- `spearhead-regiments`：美术资产、地图、单位数据、Luau 规则/UI/AI、`run.py`、
  `desktop.py`、差分测试。
- `spearhead-regiments-codex`：旧版参考实现，只读 oracle。

## License

见 [LICENSE](LICENSE)。
