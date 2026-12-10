# hexfield-render 移植报告（阶段 1）

来源：`/home/qiruigao/spearhead-regiments-codex/studio-render/src`（只读参考）。
验证：`cargo check -p hexfield-render`（default 与 `--no-default-features`）均通过；
`cargo test -p hexfield-render --lib` 27 项全过；无头 gallery 实际渲染成功
（本机 NVIDIA RTX 3090 / Vulkan；软件环境可试 `WGPU_BACKEND=gl` + lavapipe）。

## 已移植文件（hexfield/render/src/）

| 新文件 | 旧来源 | 说明 |
| --- | --- | --- |
| view.rs | （既有契约，本人扩展） | WorldView 协议 |
| hexmap.rs | hexmap.rs + rules/session/hexmap.rs | 几何/拾取数学逐值保留 |
| mesh_kit.rs / material.rs | 同名 | 逐字移植 |
| hvm.rs + hvm/cooked.rs | 同名 | HVM1 解码/抽稀/blake3 缓存；env 改 `HEXFIELD_GEOMETRY_CACHE` |
| config.rs | config.rs + rules/session/config.rs | 仅视觉/性能子集 → `EngineConfig` |
| device.rs | device.rs | Intel 核显间接绘制规避；`HEXFIELD_NO_INDIRECT` |
| perf.rs | perf.rs（精简） | span/event_with/PerfDebugPlugin 注册点保留；完整仪表盘 TODO(stage2) |
| registry.rs | world/models/mod.rs 的缓存部分 | 字符串 ModelRegistry + ModelCache + 通用 InfantryState |
| camera.rs | renderer/camera.rs | 轨道镜头行为逐值保留 |
| input.rs | renderer/input.rs | 游戏命令 → 通用 EngineInput 事件 |
| presentation.rs | renderer/presentation.rs | MarkerAnchor/ScreenMarker/MainCamera/ExternalMarkers |
| map_images.rs | map_images.rs | 小地图（精确旧配色）；场景预览依赖关卡规则，移除 |
| app.rs | app.rs | EnginePlugin + window() + 核显自动画质/帧率上限 |
| headless.rs | headless.rs | scene/gallery 截图机制；对局演示驱动移除 |
| badges.rs / menu_scene.rs | renderer 同名（桩） | TODO(stage2) |
| world/mod.rs | renderer/world/mod.rs | WorldPlugin/ensure_world 读 ViewFrame |
| world/assets.rs | 同名 | side 索引材质数组 + sync_side_palette |
| world/terrain.rs | 同名 | MapView 版；bridge_hexes 纯几何移入 |
| world/buildings.rs + building_style.rs | 同名 + content/building_style.rs | 字符串建筑类型 |
| world/model_kit.rs | 同名 | Team→u8（涂装本就双方同色） |
| world/units.rs | 同名 | UnitView 差分同步 + 位置差分补间 |
| world/models/** | 同名（全部） | 内置军事模型包，feature `military-models` |
| world/{fx,highlights,support}.rs | 同名（桩） | TODO(stage2)，组件/资源/系统注册点保留 |
| examples/gallery.rs | 新写 | 演示 WorldView + 陈列馆 → PNG |

## view.rs 协议扩展

- `ELEV_MIN/ELEV_MAX`（-2..=5）协议常量。
- `SideStyle::default_palette()`：精确旧色（主色 90,162,220 / 212,103,85；
  旗帜深色 58,132,206 / 206,78,62）。
- `UnitView` 新增：`hover`（空中悬浮高度；旧 AttackHeli 7.7 / TransportHeli 8.4 /
  HeavyTransportHeli 9.2 / Drone 9.8 由游戏下发，0=引擎默认 7.0）、
  `squad_weapon`（"gpmg"/"under"/空，替代规则层 squad_loadout）。
- `InteractionView` 全量重写：hover、selected(SelectedView{side,label,air,pos})、
  mode(字符串键)、reachable、attackable、blocked、artillery_targets、load_targets、
  unload_targets、supply_targets、support_aim、support_targets、support_blast、
  support_aa、unit_sight(BTreeMap<Hex,u8> 视野 band)、path_preview、smoke_pending、
  simul_mode、supply_mode、ranger_mode、ranger_first/last、deploy_cells、camera_focus。
- `EffectEvent::Strike.kind` 序列化重命名为 `strike_kind`（避免与 serde tag "kind" 冲突）。

## 宿主接线 API

- 资源：`ViewFrame{view: WorldView}`（必须，宿主更新）；`EngineConfig`、`AssetRoot`、
  `PointerState`、`ModalState`、`InputBlocked`（可选，EnginePlugin 自动 init）。
- 插件：`EnginePlugin` = CameraPlugin + WorldPlugin + InputPlugin
  +（feature 开启时）`MilitaryModelsPlugin`。快速起窗口：`app::window(cfg, assets, overrides)`。
- 状态：`AppState::{MainMenu, InGame}`；InGame 下按 `scene_revision` 重建世界。
- 事件：引擎→宿主 `EngineInput::{Hover,Click,Key,Wheel}`（宿主 drains 转发 Luau）；
  宿主→引擎 `CameraFocus{target,zoom}` / `CameraShake{strength}`。
  `ViewFrame.interaction.camera_focus` 变化也会自动产生 CameraFocus。
- 模型扩展：`ModelRegistry::register(name, foot, builder)`；
  `ModelCache::insert_templates(name, faction, TemplateSet{full,near,far})`。
- 兵牌：`MarkerAnchor`（PostUpdate 自动挂到单位实体）→ `screen_marker()` 投影；
  `ExternalMarkers` 供外部 UI 回写。

## 保留的视觉参数（逐值）

- HEX_RADIUS=6、SQRT3、尖顶奇数列偏移、世界→轴向立方体取整拾取 + 一次高度校正 + 屋顶拾取。
- 地形：H_PLAIN/FOREST/BUILDING/ROCK/SLOPE_CAP/WATER/WATER_BED/ROAD、ELEV_STEP=2.6、
  TOP_FLAT_RATIO=0.72、TOP_EDGE_SCALE=1.003、裙边 -2.2、共享棱高平均、DECOR_CHUNK=8、
  树/石确定性散布（hash2/jitter 原式）、style.json 地形调色板。
- 建筑：各类高度 4.6/4.0/3.2/4.4/3.8/2.8、屋顶 UV /12×6、墙面 UV、连片区域锚点模板。
- 灯光/相机：昼夜 ClearColor/AmbientLight/DirectionalLight 全部原值；
  Exposure ev100=10.7、AcesFitted、DistanceFog 300..780；
  镜头 pitch 1.12 开局、home=(span*0.82).clamp(170,340)、部署区聚焦 105、
  缩放 clamp(55,360)、拖动阈值 6px、旋转 0.0055/0.0045、pitch clamp(0.28,1.38)。
- 模型：UNIT_SCALE=1.3、全部顶点数学/尺寸/颜色、炮塔枢轴、旋翼参数、
  步兵人数公式与姿态、HVM 三级 LOD 抽稀预算（12k/4k、3k/1.2k）。
- 单位动画：出生缩放 0.28s、朝向平滑 9.0、炮塔 6.0、悬浮 bob、
  移动补间 dur=(0.12*段数+0.16).clamp(0.2,1.6)、残骸下沉 0.18/s。
- 材质：WorldAssets 全部 overlay/ring/rotor_disc/烟/曳光/爆炸颜色原值；
  据点/旗帜双阵营精确色，额外 side 按调色板推导。
- 小地图：282×148、地形/单位点精确旧色（110,206,255 / 255,112,88）。

## 剥离的逻辑（报告要求注明）

- `session.ai_display_hp / ai_display_deployed / ai_is_pending_spawn /
  is_ai_pending_death / ai_is_pending_removal / ai_pending_move_start /
  ai_move_finished / ai_unit_visibility`：全部移除。单位可见性直接用
  `UnitView.visible`；移动补间改为视图位置差分自动触发；
  “击毁后留到弹着点再消失”的播放延迟改由游戏侧连续视图表达。
- `finish_ai_playback`（AI 播放结束判定/回合交还）：移除；宿主可用
  `InputBlocked` + `ModalState` 自行门控输入。
- `GameCommand` 热键语义（EndTurn/Deploy/ToggleSmoke…）：移除；
  引擎只发原始 `EngineInput::Key`，语义由宿主脚本解释。
  镜头快捷键（WASD/QE/F/Home/拖动/滚轮）仍由 CameraPlugin 内部消费。
- headless 的 demo_driver / support_demo / 菜单脚本驱动：移除。
- `hvm_abi.rs`（C ABI 动态几何库互操作）：未移植；直接用 `hvm::load_template`
  （`STUDIO_GEOMETRY_LIBRARY` 外部解码器路径不再支持）。
- map_images 的场景预览（依赖关卡生成）：移除。
- perf 完整诊断仪表盘：精简为计时/事件输出，TODO(stage2)。

## Stage 2 桩（TODO(stage2)，注册点已保留）

badges.rs（BadgeAssets/fulfill_requests/side_color）、menu_scene.rs、
world/fx.rs（VisualQueue 已收集 ViewFrame.effects；Tracer/Projectile/Explosion/
SmokePuff/CellSmoke/LightFade/MuzzleFlash 组件）、world/highlights.rs
（SelectionRing/HoverRing/HoverHexOutline/SelectionHexOutline 已在 ensure_world
生成；HighlightState/PathVisual；highlight_surface_y 已实现）、
world/support.rs（StrikeShell/Jet/Bomb/AaMissile/SupportMarker 组件）。
WorldPlugin 系统链中各桩系统的位置与旧版一致，stage2 直接填肉即可。

## 运行无头 gallery

```bash
cd /home/qiruigao/spearhead-regiments
cargo run -p hexfield-render --example gallery -- --out-dir /tmp/hexfield
# 输出 gallery.png（3200×1800 全模型键陈列）+ scene.png（1600×900 演示战场）
# 可选：--width/--height/--scene-only
# 软件渲染：WGPU_BACKEND=gl（lavapipe 已安装：/usr/share/vulkan/icd.d/lvp_icd.json）
```

产物截图：`hexfield/render/shots/{gallery,scene}.png`。
---

# 阶段 2a 移植报告（呈现效果层）

验证：`cargo check -p hexfield-render`（default 与 --no-default-features）✅；
`cargo test -p hexfield-render --lib` **35/35 通过**；无头实机渲染验证
（shots/scene_stage2a.png：兵牌/血条/可达/路径/选中环/支援落点标记全部正确）。

## 已移植（替换阶段1桩）

| 文件 | 旧来源 | 说明 |
| --- | --- | --- |
| badges.rs | renderer/badges.rs | Canvas 光栅化/剪影投影/缓存留引擎核心；BadgeIcons 注册表 |
| world/models/badge_icons.rs | badges.rs 图标部分 | 军事盾徽/武器剪影（feature 门控），坐标逐值保留 |
| markers.rs | renderer/markers.rs | 兵牌/血条/压制点/屏幕投影；HudRoot+UI 相机自举 |
| world/fx.rs | renderer/world/fx.rs | EffectEvent 驱动：曳光/抛物弹/爆炸/烟幕场/残骸/点光 |
| world/highlights.rs | renderer/world/highlights.rs | InteractionView 全量高亮 + sight 分档色 + 环/路径/幽灵/测距 |
| world/support.rs + support/flight.rs | renderer/world/support.rs(+flight) | 齐射/空袭/防空拦截/坠机/待抵达标记；弹道数学逐字保留 |
| menu_scene.rs | renderer/menu_scene.rs | 自包含展示台场景（注册表有模型时展示 4 个单位） |

## 协议扩展（view.rs，第二波）

- `KilledView{hex,model,side,faction,air,foot,label}`：残骸生成参数。
- `AaShotView{shooter,hit,damaged}`：防空拦截射击结果。
- `EffectEvent::Fire` 扩展：side/label/area/smoke_shell/missile/aa/killed/
  blast/killed_units/delay（保留 from/to/miss 兼容）。
- `EffectEvent::Move` 扩展：air/delay。
- `EffectEvent::Strike` 扩展：style（"barrage"/"smoke"/"strafe"/"bomb" 演出样式）、
  side/blast/targets/killed_units/aa_shots/aircraft_lost/delay；kind 保留为不透明游戏键。
- `SupportMarkerView{kind,hex,side,area}` + `WorldView.support_markers`：
  待抵达落点标记（覆盖区由游戏计算下发；引擎只显示 viewer_side 自己的）。

## 宿主接线变化

- 新事件：`EngineInput::MarkerClick{side,label}`（点击兵牌）。
- 新资源（EnginePlugin/WorldPlugin 自动 init）：`BadgeIcons`、`StrikeAircraft`、
  `HighlightState`/`PathVisual`/`SupportMarkerState`（原有）。
- HUD：宿主可自带 `markers::HudRoot`（UI 根）与 Camera2d；都没有时引擎自举
  （`ensure_root`/`ensure_ui_camera`，UI 相机与 3D 共享渲染目标/MSAA、不清屏、
  带 IsDefaultUiCamera）。注意：同一 HudRoot 只应有一个 MarkersRoot。
- 兵牌图标扩展：`BadgeIcons.drawers.insert(name, fn(&mut Canvas,[f32;4]))`、
  `top_view.insert(name)`；军事包在 setup_pack 自动注册。
- 支援演出：游戏发 `EffectEvent::Strike{style,...}`；来袭方向自动取己方 HQ
  （keypoints kind=="hq"）或部署区中心；攻击机机型 faction=side（默认 BlueUs 方案）。
- 高亮缓存键改用 `view.revision`/`scene_revision`（宿主每次交互变化须 bump revision）。
- 悬停环优先用引擎本地拾取 `input::HoverHex`，回退 interaction.hover。

## 剥离的逻辑（阶段2a）

- `session.resolve_fire_impact / resolve_strike_impact / resolve_unit_state /
  ai_move_started/finished / reveal_next_ai_log`：全部移除；伤害/击毁/状态
  由游戏在弹着后的下一帧视图表达。引擎只在弹着时生成残骸/爆炸/镜头震动。
- `UiFireEvent.damaged_units / target_hp_before / dmg`：不下沉（掉血由视图表达）。
- `DeployUi` → `interaction.deploy_cells`；`BattleInteraction.revision/path_revision`
  → `view.revision`；`interaction.ghosts/visible_enemies` → `view.ghosts/fog.enemy_units`。
- `cfg.model_scheme.faction_for(team)`（支援机型/残骸）→ side 直接作为 faction 索引。
- 兵牌 ButtonBase 悬停增亮（旧 UI 框架）：未移植（底色/边框/阴影逐值保留）。
- 旧 support 的 session 依赖测试改写为纯协议测试；flight.rs 三个弹道测试逐字保留。

## 保留的视觉参数（阶段2a，逐值）

- 兵牌：128×80/3× 超采样/PAD 7；MARK_W 54/PLATE_H 34/HP_LINE_H 5/PIP_ROW_H 8/
  PIP_DOT 5/MAX_PIPS 10；压制点色 (228,62,52)；牌底 srgba(0.04,0.055,0.05,0.88)、
  边框主色 0.72α、圆角 5×scale、阴影 (0,0,2s,6s)；投影裁剪 ±80/±40；
  stag=(label%4)×9×model_scale；血条宽度按 hp/max。
- 徽章：BLUE/RED/WHITE 精确值；全部盾徽/武器/迫击炮/MQ-9 绘制坐标逐值。
- 高亮：sight 分档 (46,211,192)/(250,212,79)/(255,131,66)；各覆盖层 y 偏移
  0.10/0.13/0.10/0.12/0.14/0.14/0.15；支援 0.09/0.14/0.18；环脉冲 2.4sin×0.05、
  悬停环 4.4、描边 y+0.2/+0.32；路径宽 0.18/圆点 0.55/y+1.2；幽灵圈 0.55R α0.35；
  测距柱 14m/连线 10.5m，色 (70,150,255)/(255,72,66)/(255,214,64)。
- 特效：曳光 ttl 0.10、枪口闪 0.09、爆炸 dur 0.55/缩放曲线、点光 900k/0.35s/34m、
  烟团 1.6+(i%5)×0.25、烟幕场 6 团/格/漂移 0.55/呼吸 1.4、残骸 ttl 22s；
  炮弹 peak=dist×0.22(max6)/dur 0.55（area）或 0.20/0.12（直射）。
- 支援：STRIKE_LEAD_IN 0.7、齐射 ≤26 发/间隔 0.05/dur 0.42+j×0.10、每 3 发一点光；
  flight.rs 全部常量（ENTRY 1.8/ORBIT 32/3.8/BOMB_SPEED 24/DROP_RANGE 5.5√3R/
  BURST 0.105/AA_FLIGHT 0.42/BOMB_FLIGHT 0.95）与姿态数学逐字；
  拦截爆点 3.5/2.2/5.5/9.0、坠机 0.82s/滚转 -1.05/俯仰 4.1；
  空袭播放倍率 support_speed 默认 2/3；落点环 5.2+0.5sin(4.6t+phase)。
- 菜单：展示台 7 格/色 0x4c6038/0x3f5330/0x566b3c、底座 R14、雾 55..160、
  镜头 r42/0.055rad/s、模型缩放 1.15。

## 运行验证

```bash
cargo run -p hexfield-render --example gallery -- --out-dir /tmp/hexfield
# scene.png 现在包含兵牌/血条/高亮/路径/支援标记（见 shots/scene_stage2a.png）
```

---

# 阶段 2b 移植报告（声明式 UI 套件）

验证：`cargo check -p hexfield-render`（default 与 --no-default-features）✅ 0 warning；
`cargo test -p hexfield-render --lib` **59/59 通过**（阶段1+2a 35 项 + 新增 24 项）；
无头实机渲染验证（RTX 3090 / Vulkan）：`shots/ui_gallery.png`（模板全家福 +
中文文本 + 绝对定位角标 + 第 40 帧 revision 2 按 id diff 更新进度条/标签）；
阶段 2a 场景截图回归无变化。

## 新增文件

| 文件 | 旧来源 | 说明 |
| --- | --- | --- |
| ui.rs | 新写（契约） | UiTree 协议 + UiKitPlugin + 实例化/diff/按钮交互/指针门控/滚轮滚动 |
| ui/templates.rs | ui/src/widgets/{mod,layout}.rs + ui/layouts/{menu,battle}.json + interface/primitives.rs + interface/ui/mod.rs(button_interaction/update_pointer/scroll_panels) | UiTheme 主题常量 + 命名模板库（纯函数展开，可单测） |
| examples/ui_gallery.rs | 新写 | 示例树离屏渲染 PNG + revision diff 演示 |
| headless.rs `ui()` | 新写 | 无头 UI 截图（自带清屏 UI 相机；世界系统空转） |

## UiTree 协议（ui.rs，serde）

- `UiTree { root: UiNode }`；`UiFrame { tree: Option<UiTree>, revision: u64 }`（资源）。
- `UiNode { id: Option<String>, kind, style, text, image, progress, action, template, children }`。
  - `kind`: `"node"|"text"|"button"|"image"|"progress"|"scroll"`（缺省 node）。
  - `text: TextSpec { content, font_size(缺省14), color, bold?, align(left|center|right), line_height?(px) }`。
    **任何 kind 带 text 都会渲染文字**（Button 同实体文字，Bevy 允许）；
    bold 需要 assets/fonts/NotoSansSC-Bold.otf，缺失回退 Regular。
  - `image`: asset 相对路径（AssetServer.load）；`progress`: 0..=1。
  - `action: UiActionSpec { id, kind, payload: serde_json::Value }` → Pressed 时
    原样发 `UiAction { id, kind, payload }` 事件（宿主 drain 转发 Luau）。
    带 action 的任意节点都可点击（不限 button）。
  - `template`: 引用命名模板（见下）。
- `UiStyle`（全可选，缺省=Bevy Node 默认）：width/height/min/max（`UiVal`）、
  flex_direction、justify_content、align_items/align_self、flex_grow/shrink/basis、
  gap/row_gap/column_gap、padding/margin（`UiEdges` 四边）、background、
  border `{width, color}`、radius、position_type(relative|absolute)、left/right/top/bottom、
  z_index/global_z_index、opacity(0..1，乘入背景/边框/文字/图片 alpha)、
  overflow(visible|clip|scroll|hidden，可 {x,y})、display(flex|none)、
  **block**（扩展字段：FocusPolicy::Block + Interaction，模态面板拦截指针）。
- 颜色统一 `UiColor = [f32; 4]` sRGBA **0..=255**（与旧 u8 主题常量逐值对应）。
- `UiVal` JSON：数字=px、`"50%"`、`"12px"`、`"auto"`、`{"px":N}`/`{"percent":N}`。
- `UiEdges` JSON：单数字=四边同值，或 `{left,right,top,bottom}`（支持 all/horizontal/vertical
  简写，优先级 all→horizontal/vertical→单边）。
- progress：轨道=主题 panel_light、填充=style.background（缺省 accent）、
  高度缺省 8px、overflow clip；填充子节点引擎管理（UiProgressFill），不参与用户 children diff。
- scroll：缺省 overflow x=clip/y=scroll；滚轮按 UiStack 几何命中找最近可滚动祖先
  （旧 scroll_panels 逐值移植：Line×72 / Pixel×2.5）。

## 实例化与 diff

- `UiKitPlugin`（已加入 EnginePlugin）：Startup 加载字体；Update 链
  ensure_ui_kit_root → sync_ui_tree → button_interaction → update_pointer_over_ui → scroll_panels。
  **MainMenu/InGame 都运行**（树内容由游戏决定）。
- UI 根 `UiKitRoot` 挂在阶段 2a 的 `markers::HudRoot` 下（GlobalZIndex 0，兵牌根 -1 在其下）；
  UI 相机复用 `markers::ensure_ui_camera` 自举（宿主/示例自带 Camera2d 时跳过）。
- revision 变化时：模板展开（纯函数）→ 按 id diff：
  **双方都有 id 且相同、kind 相同 → 复用实体**（规格全等则整棵子树跳过组件写入）；
  无 id / id 变化 / kind 变化 → 该子树 despawn 重建；索引配对，尾部增删 Drop/Add；
  `replace_children` 保持顺序。独占系统直接 World 递归增删改。
- 按钮交互逐值移植旧 button_interaction：Hovered ×1.18、Pressed ×1.35（clamp 1）、
  None 恢复 ButtonBase；Pressed 发 UiAction。
- `PointerOverUi(bool)` 资源每帧更新（旧 update_pointer 逐值：Interaction 非 None，
  或几何命中 overflow.y==Scroll / FocusPolicy::Block 的可见面板），
  **同步写入 PointerState.over_ui** → input.rs（已加 PointerOverUi 显式判断）与
  camera.rs 据此门控；与 InputBlocked/ModalState 配合。

## 命名模板库（ui/templates.rs）

`TemplateLibrary` 资源：`register(name, fn(&UiNode,&UiTheme)->UiNode)` 覆盖/扩展；
`expand()` 递归展开（组合模板可再引用模板，深度限 32，未知模板报错）。
参数约定：text=第一文本槽；首个 text 子节点=第二文本槽（其余 children 追加为内容）；
text.color=accent（chip/tag/label/para）；battle_button accent 优先 style.border.color；
style.width=menu_button 宽（缺省 420）；style.max_width=para 最大宽（缺省 420）；
action/id 绑定到模板根；内部节点派生 `{id}/title` 等子 id 保证 diff 稳定。
label/para 透传引用节点 style（可绝对定位）。

| 模板（别名） | 视觉参数（逐值保留） |
| --- | --- |
| full_screen_panel (panel) | 绝对定位 100%×100%、列向、padding 22、gap 10、bg #030507e6、block |
| para (paragraph) | 宽 100%、max_width 420、字号 12、色 accent（可覆盖） |
| stat_row (stat) | 宽 100% space_between、align flex_start、gap 10；键 11.5 muted；值 11.5 text、max_width 66% |
| tag_chip (tag) | padding 7/2、边框 1 accent α0.38、bg accent α0.12、圆角 3、文字 10.5 accent |
| menu_button (button) + _primary/_danger/_ghost | 宽 420、下边距 7、padding 16/10、边框 1 button_border、圆角 4、文字 15 |
| toolbar_button + _primary/_danger/_ghost | padding 8/4、边框 1 button_border、圆角 3、文字 12、居中、宽自适应 |
| battle_button | 186×64、列向居中、gap 3、边框 1 accent α0.72、bg #101b24f5、圆角 6；标题 20 text、提示 10.5 accent |
| chip | padding 8/3、边框 1 accent α0.35、bg accent α0.12、圆角 3、文字 12 accent |
| label | 字号 12、色 accent（可覆盖） |
| divider | 宽 100%、高 1、上下边距 5、border α0.45 |

ButtonKind 配色（旧 layout.rs Paint 逐值）：Normal bg (24,38,48,245) / Primary
(28,104,140,250) / Danger (128,46,40,245) / Ghost 透明；fg Primary|Danger 白、
Ghost muted、Normal text；边框 theme.border α0.7（Ghost α0）。

UiTheme 常量（旧 Theme::new 逐值）：bg (7,10,14)、panel (12,18,24,235)、
panel_light (24,34,44,240)、border (70,92,108,160)、accent (86,184,232)、
red (226,96,79)、gold (216,178,92)、green (104,196,128)、text (217,226,234)、
muted (139,152,165)、warn (240,168,72)；hp_color ≥0.66 绿 / ≥0.34 金 / 其余红。
中文字体 assets/fonts/NotoSansSC-Regular.otf（UiFont 资源，Startup 加载）。

## 宿主接线（阶段 2b）

- 资源：`UiFrame { tree, revision }`（宿主从 Luau 解析 JSON 写入并 bump revision；
  tree=None 清空）；`UiTheme`/`TemplateLibrary`（可覆盖扩展）；`PointerOverUi`（只读门控）。
- 事件：`UiAction { id, kind, payload }`（引擎→宿主，drain 转发脚本层）。
- 模板注册：`TemplateLibrary::register("my_widget", |node, theme| ...)`。
- 旧 UiAction 枚举（Start/Save/ToggleHelp…）全部不下沉——引擎只回传不透明
  {id,kind,payload}，语义由宿主脚本解释。

## 剥离的逻辑（阶段 2b）

- 旧 ui crate 的全部具体界面（hud/menu/modals/deploy_panel/btg_panel/support_panel）：
  不移植——由游戏脚本用本协议组合。
- `UiAction` 游戏语义枚举、`GameCommand` 热键、`UiState`/`MenuUi`/`HudSync` 等
  界面状态：移除（宿主自管）。
- 旧 `ExternalUi`/`native_screen` 门控：移除（套件常开，树内容即状态）。
- `bindings.rs` 的 ui.json 动作绑定与动态库 layout 覆盖（STUDIO_UI_LIBRARY）：
  移除；模板覆盖改用 TemplateLibrary::register。
- 兵牌 ButtonBase 悬停增亮（阶段 2a 注明未移植）：本阶段按钮通用增亮已移植，
  兵牌仍走 MarkerClick（不加增亮，保持阶段 2a 行为）。

## 运行无头 UI gallery

```bash
cargo run -p hexfield-render --example ui_gallery -- --out /tmp/hexfield/ui_gallery.png
# 可选 --width/--height；第 40 帧自动 bump revision 演示按 id diff。
# 产物：hexfield/render/shots/ui_gallery.png
```
