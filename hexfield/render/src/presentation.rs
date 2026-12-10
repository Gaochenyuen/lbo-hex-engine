//! 原生呈现层之间交换的数据（相机标记、屏幕兵牌锚点）。
use crate::config::{EngineConfig, ModelDetail};
use bevy::prelude::*;

#[derive(Component)]
pub struct MainCamera;

/// 兵牌图标请求（stage2 badges 消费）。
#[derive(Component)]
pub struct BadgeRequest {
    pub model: String,
    pub side: u8,
    pub faction: u8,
    pub detail: ModelDetail,
}

/// 兵牌锚点：挂在单位实体上，投影到屏幕后交给 UI 层。
#[derive(Component)]
pub struct MarkerAnchor {
    pub side: u8,
    pub label: String,
    pub hp: i32,
    pub max_hp: i32,
    pub air: bool,
    pub foot: bool,
    pub visible: bool,
    pub height: f32,
}

/// 相机投影 + 动画之后的逻辑视口像素锚点坐标。
#[derive(serde::Serialize, serde::Deserialize)]
pub struct ScreenMarker {
    pub side: u8,
    pub label: String,
    pub screen: [f32; 2],
    pub hp: i32,
    pub max_hp: i32,
}

/// 外部渲染层（宿主 UI）回写的兵牌列表。
#[derive(Resource, Default)]
pub struct ExternalMarkers(pub Vec<ScreenMarker>);

impl MarkerAnchor {
    pub fn screen_marker(
        &self,
        position: Vec3,
        camera: &Camera,
        transform: &GlobalTransform,
        config: &EngineConfig,
    ) -> Option<ScreenMarker> {
        if !self.visible {
            return None;
        }
        let height = self.height * config.model_scale(self.air, self.foot);
        let lift = if self.air {
            (height + 1.0).max(4.2)
        } else {
            (height + 0.55).max(3.4)
        };
        let screen = camera
            .world_to_viewport(transform, position + Vec3::Y * lift)
            .ok()?;
        Some(ScreenMarker {
            side: self.side,
            label: self.label.clone(),
            screen: screen.to_array(),
            hp: self.hp,
            max_hp: self.max_hp,
        })
    }
}