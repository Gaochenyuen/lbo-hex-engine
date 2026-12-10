//! 引擎配置：画质档位、资产根目录、离屏渲染目标与应用状态。
//!
//! 环境变量统一使用 `HEXFIELD_*` 前缀（旧版为 `SPEARHEAD_REGIMENTS_*`）：
//! - `HEXFIELD_ASSETS`：assets 目录覆盖；
//! - `HEXFIELD_MSAA=off|2|4|8`：MSAA 覆盖；
//! - `HEXFIELD_FAR_LOD=0`：关闭远景 LOD；
//! - `HEXFIELD_NO_INDIRECT=0`：恢复 GPU 间接绘制；
//! - `HEXFIELD_AUTO_QUALITY=0`：关闭核显自动轻量画质；
//! - `HEXFIELD_GEOMETRY_CACHE`：HVM 抽稀网格缓存目录。

use bevy::prelude::*;
use std::path::PathBuf;

/// MSAA 档位（设置面板可切换）。默认 4×，与旧版一致。
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default, serde::Serialize)]
pub enum MsaaLevel {
    Off,
    X2,
    #[default]
    X4,
}

impl MsaaLevel {
    pub fn label(self) -> &'static str {
        match self {
            MsaaLevel::Off => "关",
            MsaaLevel::X2 => "2×",
            MsaaLevel::X4 => "4×",
        }
    }

    pub fn toggled(self) -> Self {
        match self {
            MsaaLevel::X4 => MsaaLevel::X2,
            MsaaLevel::X2 => MsaaLevel::Off,
            MsaaLevel::Off => MsaaLevel::X4,
        }
    }
}

/// 兵模细节档位。
///
/// - `High`：原版 HVM 网格，保留全部三角形与双面材质（最高画质，默认）；
/// - `Optimized`：HVM 载入时抽稀 + 距离 LOD + 单位背面剔除（推荐核显）；
/// - `Low`：程序化低模（最低负载）。
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default, serde::Serialize)]
pub enum ModelDetail {
    #[default]
    High,
    Optimized,
    Low,
}

impl ModelDetail {
    pub fn label(self) -> &'static str {
        match self {
            ModelDetail::High => "高（原版网格）",
            ModelDetail::Optimized => "优化（抽稀 + LOD）",
            ModelDetail::Low => "低（程序化低模）",
        }
    }

    pub fn toggled(self) -> Self {
        match self {
            ModelDetail::High => ModelDetail::Optimized,
            ModelDetail::Optimized => ModelDetail::Low,
            ModelDetail::Low => ModelDetail::High,
        }
    }

    /// 是否使用预制高精网格（High / Optimized）。
    pub fn uses_hvm(self) -> bool {
        !matches!(self, ModelDetail::Low)
    }

    /// 是否启用抽稀、距离 LOD 与单位背面剔除。
    pub fn is_optimized(self) -> bool {
        matches!(self, ModelDetail::Optimized)
    }
}

/// 3D 主相机与 UI 相机必须使用相同的 MSAA 采样数（它们共享同一个渲染目标）。
/// 可用 `HEXFIELD_MSAA=off|2|4|8` 覆盖设置，便于 A/B 诊断。
pub fn msaa_setting(level: MsaaLevel) -> Msaa {
    match std::env::var("HEXFIELD_MSAA").as_deref() {
        Ok("off") | Ok("1") => Msaa::Off,
        Ok("2") => Msaa::Sample2,
        Ok("4") => Msaa::Sample4,
        Ok("8") => Msaa::Sample8,
        _ => match level {
            MsaaLevel::Off => Msaa::Off,
            MsaaLevel::X2 => Msaa::Sample2,
            MsaaLevel::X4 => Msaa::Sample4,
        },
    }
}

/// 是否启用单位的远景 LOD（`HEXFIELD_FAR_LOD=0` 可关闭，便于 A/B）。
pub fn far_lod_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| {
        std::env::var("HEXFIELD_FAR_LOD")
            .map(|v| v != "0")
            .unwrap_or(true)
    })
}

/// 定位 assets 目录。
///
/// 优先显式覆盖（宿主传入），其次 `HEXFIELD_ASSETS` 环境变量，
/// 再次当前目录/可执行文件祖先目录中的 `assets/`。
pub fn resolve_assets_dir(assets: &Option<PathBuf>) -> PathBuf {
    if let Some(p) = assets.clone() {
        return if p.is_absolute() {
            p
        } else {
            std::env::current_dir()
                .map(|d| d.join(p.clone()))
                .unwrap_or(p)
        };
    }
    if let Some(p) = std::env::var_os("HEXFIELD_ASSETS") {
        return PathBuf::from(p);
    }
    let cwd = std::env::current_dir().unwrap_or_default();
    if cwd.join("assets").is_dir() {
        return cwd.join("assets");
    }
    if let Ok(exe) = std::env::current_exe() {
        for dir in exe.ancestors().skip(1) {
            if dir.join("assets").is_dir() {
                return dir.join("assets");
            }
        }
    }
    cwd.join("assets")
}

/// 已解析的 assets 根目录（供启动时同步读取 / 生成模型）。
#[derive(Resource, Clone, Debug)]
pub struct AssetRoot(pub PathBuf);

/// 离屏渲染目标（无头截图模式使用；普通窗口模式为 None）。
#[derive(Resource, Default, Clone)]
pub struct RenderTargetImage(pub Option<Handle<Image>>);

/// 无头模式参数。
#[derive(Resource, Clone, Debug)]
pub struct HeadlessRender {
    pub width: u32,
    pub height: u32,
    pub frames: u32,
    pub output: PathBuf,
}

/// 引擎呈现配置（视觉/性能子集；游戏规则配置由宿主自行维护）。
#[derive(Resource, Clone, Debug, serde::Serialize)]
pub struct EngineConfig {
    pub fullscreen: bool,
    /// 是否显示性能信息。
    pub show_fps: bool,
    /// 阴影开关。
    pub shadows: bool,
    /// 镜头移动速度倍率。
    pub camera_speed: f32,
    /// 是否用 WASD 平移镜头（默认开；宿主可关闭以把字母键留给游戏快捷键，
    /// 方向键始终可用）。
    pub camera_wasd: bool,
    /// 空中支援演出整体播放速度倍率（stage2 使用）。
    pub support_speed: f32,
    /// 支援战机相对于各机型原有显示尺寸的线性倍率（stage2 使用）。
    pub support_aircraft_scale: f32,
    /// 战场标牌（单位编号/血条）显示。
    pub unit_markers: bool,
    /// 战场兵牌显示大小（相对比例）。
    pub marker_scale: f32,
    /// 步兵兵模相对缩放。
    pub infantry_scale: f32,
    /// 地面装备兵模相对缩放。
    pub ground_scale: f32,
    /// 飞行器兵模相对缩放。
    pub air_scale: f32,
    /// 兵模细节档位。
    pub model_detail: ModelDetail,
    /// MSAA 抗锯齿档位（3D 与 UI 相机必须一致）。
    pub msaa: MsaaLevel,
    /// 性能调试日志。
    pub perf_debug: bool,
    /// 帧率上限；0 表示不限制。核显自动使用 60。
    pub fps_cap: u32,
    pub width: u32,
    pub height: u32,
}

impl Default for EngineConfig {
    fn default() -> Self {
        Self {
            fullscreen: false,
            show_fps: true,
            shadows: false,
            camera_speed: 1.0,
            camera_wasd: true,
            support_speed: 2.0 / 3.0,
            support_aircraft_scale: 0.5,
            unit_markers: true,
            marker_scale: 1.0,
            infantry_scale: 1.0,
            ground_scale: 1.0,
            air_scale: 1.0,
            model_detail: ModelDetail::High,
            msaa: MsaaLevel::X4,
            perf_debug: false,
            fps_cap: 0,
            width: 1600,
            height: 900,
        }
    }
}

impl EngineConfig {
    /// 当前单位类别对应的兵模缩放。
    pub fn model_scale(&self, air: bool, foot: bool) -> f32 {
        if air {
            self.air_scale
        } else if foot {
            self.infantry_scale
        } else {
            self.ground_scale
        }
    }
}

/// 应用界面状态（宿主可替换为自己的 States；引擎系统按此门控）。
#[derive(States, Default, Clone, Copy, Eq, PartialEq, Hash, Debug, serde::Serialize)]
pub enum AppState {
    #[default]
    MainMenu,
    InGame,
}

/// 指针是否落在 UI 上（由宿主/UI 层更新；战场点击/镜头拖拽据此屏蔽）。
#[derive(Resource, Default)]
pub struct PointerState {
    pub over_ui: bool,
}

/// 是否有模态遮罩（帮助/设置/暂停等），用于屏蔽战场点击。
#[derive(Resource, Default, serde::Serialize)]
pub struct ModalState {
    pub pause: bool,
    pub help: bool,
    pub settings: bool,
    pub game_over: bool,
    pub custom_maps: bool,
    pub loading: bool,
}

impl ModalState {
    pub fn any(&self) -> bool {
        self.pause
            || self.help
            || self.settings
            || self.game_over
            || self.custom_maps
            || self.loading
    }
}

/// 主菜单错误提示（开局失败等；stage2 UI 使用）。
#[derive(Resource, Default)]
pub struct MenuError(pub Option<String>);