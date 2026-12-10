//! # hexfield-render
//!
//! 游戏无关的 Bevy 0.16 六角世界呈现引擎：地形、建筑、模型、单位动画、
//! 轨道镜头、通用输入事件与无头截图。引擎只消费 [`view::WorldView`]
//! 协议，不认识任何具体游戏规则。
//!
//! ## 宿主接线（host wiring）
//!
//! 宿主二进制自己组装 Bevy App：
//!
//! 1. 资源：
//!    - [`ViewFrame`]（必须；宿主从 Luau 等脚本层更新 `view`）；
//!    - [`config::EngineConfig`]（可选，默认值即旧版画质）；
//!    - [`config::AssetRoot`]（可选；缺省按 `HEXFIELD_ASSETS`/cwd 解析）；
//!    - [`config::PointerState`] / [`config::ModalState`] / [`input::InputBlocked`]
//!      （UI 层置位以屏蔽地图输入）。
//! 2. 插件：[`app::EnginePlugin`]（= CameraPlugin + WorldPlugin + InputPlugin
//!    + 可选内置军事模型包 `MilitaryModelsPlugin`），以及宿主自己的
//!    `DefaultPlugins`/窗口设置（可直接用 [`app::window`]）。
//! 3. 状态：[`config::AppState`]（MainMenu/InGame）；进入 InGame 后
//!    WorldPlugin 按 `view.scene_revision` 重建场景、按视图差分同步单位。
//! 4. 事件：
//!    - 引擎 → 宿主：[`input::EngineInput`]（Hover/Click/Key/Wheel）与
//!      [`ui::UiAction`]（声明式 UI 按钮动作），宿主 drains 后转发给脚本层；
//!    - 宿主 → 引擎：[`camera::CameraFocus`] / [`camera::CameraShake`]。
//! 5. 模型扩展：关闭 default features 后 [`registry::ModelRegistry`] 为空，
//!    宿主用 `register(name, foot, builder)` 注册自己的模型包。
//! 6. 声明式 UI：[`ui::UiFrame`]`{tree, revision}` 下发 widget 树 JSON
//!    （[`ui::UiTree`] 协议），引擎按 id diff 实例化 Bevy UI；模板库
//!    [`ui::TemplateLibrary`] / 主题 [`ui::UiTheme`] 可被游戏覆盖扩展；
//!    [`ui::PointerOverUi`] 供输入门控。MainMenu/InGame 都可用。
//!
//! ## 无头截图
//!
//! [`headless::scene`] / [`headless::gallery`] + [`headless::run`]；
//! 示例：`cargo run -p hexfield-render --example gallery -- --out /tmp/g.png`。

pub mod app;
pub mod badges;
pub mod camera;
pub mod config;
pub mod device;
pub mod headless;
pub mod hexmap;
pub mod hvm;
pub mod input;
pub mod map_images;
pub mod markers;
pub mod material;
pub mod menu_scene;
pub mod mesh_kit;
pub mod perf;
pub mod presentation;
pub mod registry;
pub mod ui;
pub mod view;
pub mod world;

use bevy::prelude::*;
use view::WorldView;

/// 一帧完整世界视图（宿主更新；引擎系统只读）。
#[derive(Resource)]
pub struct ViewFrame {
    pub view: WorldView,
}

impl ViewFrame {
    pub fn new(view: WorldView) -> Self {
        Self { view }
    }
}

pub use app::EnginePlugin;
pub use config::{AppState, EngineConfig};
pub use input::EngineInput;
pub use ui::{UiAction, UiFrame, UiKitPlugin};
pub use view::{InteractionView, MapView, SideStyle, UnitView, WorldView as WorldViewProtocol};