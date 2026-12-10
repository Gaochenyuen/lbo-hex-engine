/// 关闭 Intel 核显在 Vulkan 下容易出错的 GPU 间接绘制/GPU 剔除路径。
///
/// Bevy 0.16 在 Intel 核显 + Vulkan 上存在间接绘制批处理错乱问题
/// （bevyengine/bevy#19000），单位增删/攻击特效触发的批处理重排会表现为
/// 随机模型消失、材质错乱或整帧闪黑。这里不请求 `MULTI_DRAW_INDIRECT`
/// 等特性，让 Bevy 从一开始就走 CPU 间接绘制路径。实体数量很少时开销可忽略。
/// `HEXFIELD_NO_INDIRECT=0` 可恢复默认 GPU 路径。
pub fn render_plugin() -> bevy::render::RenderPlugin {
    use bevy::render::settings::{RenderCreation, WgpuFeatures, WgpuSettings};
    if std::env::var("HEXFIELD_NO_INDIRECT").as_deref() == Ok("0") {
        return bevy::render::RenderPlugin::default();
    }
    bevy::render::RenderPlugin {
        render_creation: RenderCreation::Automatic(WgpuSettings {
            disabled_features: Some(
                WgpuFeatures::INDIRECT_FIRST_INSTANCE
                    | WgpuFeatures::MULTI_DRAW_INDIRECT
                    | WgpuFeatures::PUSH_CONSTANTS,
            ),
            ..Default::default()
        }),
        ..Default::default()
    }
}

/// 在 Linux 上提示电源模式。核显笔记本处于 balanced/low-power 时，平台会主动
/// 压低 CPU/GPU 频率；实测同一场景可从流畅掉到个位数帧率（且与场景复杂度无关）。
pub fn warn_if_power_limited() {
    let Ok(profile) = std::fs::read_to_string("/sys/firmware/acpi/platform_profile") else {
        return;
    };
    let profile = profile.trim();
    if profile == "balanced" || profile == "low-power" {
        eprintln!(
            "[bevy3d] 性能提示：当前系统电源模式为 `{profile}`。核显笔记本在此模式下\
             可能大幅限频，这是本机实测帧率跌到 5 FPS 的主要原因；可执行 \
             `powerprofilesctl set performance` 后重新启动游戏。\
             若已配置性能模式可忽略此提示。"
        );
    }
}
