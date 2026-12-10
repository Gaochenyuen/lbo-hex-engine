//! 性能采样（精简移植）：`span` 计时守卫 + `event_with` 结构化事件。
//!
//! 旧版完整的分模块耗时/渲染统计/实体计数日志（~1200 行）属于诊断 UI，
//! 这里保留同名 API 与 `PerfDebugPlugin` 注册点；`HEXFIELD_PERF_DEBUG=1`
//! 或 `EngineConfig.perf_debug` 时输出计时与事件，默认零开销。
//! TODO(stage2): 完整的 perf 仪表盘与 logs/ 落盘。

use bevy::prelude::*;
use std::time::Instant;

fn enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| {
        std::env::var("HEXFIELD_PERF_DEBUG").is_ok_and(|v| !v.is_empty() && v != "0")
    })
}

/// 计时守卫：drop 时输出耗时（仅调试开启时）。
pub struct PerfSpan {
    name: &'static str,
    start: Option<Instant>,
}

impl Drop for PerfSpan {
    fn drop(&mut self) {
        if let Some(start) = self.start {
            let ms = start.elapsed().as_secs_f64() * 1000.0;
            if ms > 0.5 {
                info!("[perf] {} {:.2} ms", self.name, ms);
            }
        }
    }
}

pub fn span(name: &'static str) -> PerfSpan {
    PerfSpan {
        name,
        start: enabled().then(Instant::now),
    }
}

/// 结构化性能/场景事件（仅调试开启时输出）。
pub fn event_with(name: &str, payload: impl FnOnce() -> serde_json::Value) {
    if enabled() {
        info!("[perf] {} {}", name, payload());
    }
}

/// 性能调试插件：每秒输出帧时间统计。
pub struct PerfDebugPlugin;

impl Plugin for PerfDebugPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, perf_tick);
    }
}

#[derive(Default)]
struct PerfWindow {
    frames: u32,
    elapsed: f32,
    worst: f32,
}

fn perf_tick(time: Res<Time>, mut window: Local<PerfWindow>) {
    let dt = time.delta_secs();
    window.frames += 1;
    window.elapsed += dt;
    window.worst = window.worst.max(dt);
    if window.elapsed >= 1.0 {
        info!(
            "[perf] {:.1} FPS（{} 帧，最长 {:.1} ms）",
            window.frames as f32 / window.elapsed,
            window.frames,
            window.worst * 1000.0
        );
        *window = PerfWindow::default();
    }
}