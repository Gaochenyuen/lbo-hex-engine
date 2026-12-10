//! HUD 用缩略图 raster（小地图）。
//!
//! 旧版的场景预览图（build_preview）依赖关卡生成规则，已移除；
//! 小地图（[`build_minimap_image`]）逐值保留旧配色，并叠加：
//! - `fog.terrain` 迷雾压暗（与 3D `overlay_fog` 同色同比例）；
//! - 关键据点金色（旧 preview 配色）；
//! - 部署/招募阶段的可部署区（淡蓝色覆盖）；
//! - 已呼叫待抵达支援落点（旧 support_pending 橙色）。
//!
//! 声明式 UI 的 `minimap` widget（[`crate::ui::UiKind::Minimap`]）直接消费本函数。

use crate::view::WorldView;
use bevy::{
    asset::RenderAssetUsages,
    prelude::*,
    render::render_resource::{Extent3d, TextureDimension, TextureFormat},
};

/// 小地图尺寸常量。
pub const MINIMAP_W: u32 = 282;
pub const MINIMAP_H: u32 = 148;

/// 迷雾压暗色与比例：与 3D 世界 `overlay_fog`（srgba_u8(2,5,9) α0.62）一致。
const FOG_RGB: [f32; 3] = [2.0, 5.0, 9.0];
const FOG_BLEND: f32 = 0.62;

#[inline]
fn blend_fog_rgb(rgb: [u8; 3]) -> [u8; 3] {
    [
        (rgb[0] as f32 + (FOG_RGB[0] - rgb[0] as f32) * FOG_BLEND) as u8,
        (rgb[1] as f32 + (FOG_RGB[1] - rgb[1] as f32) * FOG_BLEND) as u8,
        (rgb[2] as f32 + (FOG_RGB[2] - rgb[2] as f32) * FOG_BLEND) as u8,
    ]
}

/// 小地图单位点颜色（sRGB 字节）。
fn minimap_dot_rgb(side: u8, view: &WorldView) -> [u8; 3] {
    match side {
        0 => [110, 206, 255],
        1 => [255, 112, 88],
        _ => view
            .sides
            .get(side as usize)
            .map(|s| s.color)
            .unwrap_or([200, 200, 200]),
    }
}

/// 构建按 `(row * cols + col)` 索引的扁平地形+据点 RGB 表，避免逐像素 BTreeSet 查询。
fn build_tile_rgb_table(view: &WorldView) -> Vec<[u8; 3]> {
    let map = &view.map;
    let cols = map.cols.max(0) as usize;
    let rows = map.rows.max(0) as usize;
    let mut table = vec![[66u8, 82, 50]; cols * rows]; // 平原底色
    let idx_of = |h: crate::view::Hex| -> Option<usize> {
        let (c, r) = crate::hexmap::offset_from_axial(h);
        if c < 0 || r < 0 || c >= map.cols || r >= map.rows {
            None
        } else {
            Some((r as usize) * cols + (c as usize))
        }
    };
    // 按优先级从低到高写入（water > obstacle > forest > building > road > plain）
    for &h in &map.roads {
        if let Some(i) = idx_of(h) {
            table[i] = [78, 78, 76];
        }
    }
    for &h in &map.buildings {
        if let Some(i) = idx_of(h) {
            table[i] = [132, 122, 100];
        }
    }
    for &h in &map.forests {
        if let Some(i) = idx_of(h) {
            table[i] = [46, 72, 42];
        }
    }
    for &h in &map.obstacles {
        if let Some(i) = idx_of(h) {
            table[i] = [92, 88, 82];
        }
    }
    for &h in &map.water {
        if let Some(i) = idx_of(h) {
            table[i] = [36, 68, 86];
        }
    }
    // 菜单预览的部署区（旧 build_preview：蓝/红出发区），关键据点金优先。
    for zone in &view.preview_zones {
        let rgb = if zone.side == 0 { [48, 104, 146] } else { [146, 64, 52] };
        for h in &zone.cells {
            if let Some(i) = idx_of(*h) {
                table[i] = rgb;
            }
        }
    }
    // 关键据点金色（旧 preview 配色），优先于地形。
    for kp in &view.keypoints {
        if let Some(i) = idx_of(kp.hex) {
            table[i] = [216, 178, 92];
        }
    }
    table
}

/// 跨帧复用的小地图光栅缓存：按 `scene_revision` 缓存像素→格子索引映射与底图 RGB。
#[derive(Default)]
pub struct MinimapCache {
    scene_revision: u64,
    cols: i32,
    rows: i32,
    min: Vec2,
    span: Vec2,
    /// 每个像素对应的格子扁平索引（-1 表示图外背景）。
    pixel_tile: Vec<i32>,
    /// 未压暗底图 RGBA（已预填图外背景与地形+据点色）。
    base_rgba: Vec<u8>,
    /// 全压暗底图 RGBA（避免逐像素重复浮点混合）。
    fogged_rgba: Vec<u8>,
}

impl MinimapCache {
    fn ensure_base(&mut self, view: &WorldView) {
        let map = &view.map;
        if self.scene_revision == view.scene_revision
            && self.cols == map.cols
            && self.rows == map.rows
            && !self.pixel_tile.is_empty()
        {
            return;
        }
        self.scene_revision = view.scene_revision;
        self.cols = map.cols;
        self.rows = map.rows;
        let (min, max) = crate::hexmap::map_bounds(map);
        self.min = min;
        self.span = (max - min).max(Vec2::splat(1.0));

        let w = MINIMAP_W;
        let h = MINIMAP_H;
        let count = (w * h) as usize;
        let tile_rgb = build_tile_rgb_table(view);
        self.pixel_tile.clear();
        self.pixel_tile.resize(count, -1);
        self.base_rgba.resize(count * 4, 255);
        self.fogged_rgba.resize(count * 4, 255);

        let inv_w = self.span.x / w as f32;
        let inv_h = self.span.y / h as f32;
        let cols_u = map.cols.max(0) as usize;
        for y in 0..h {
            let wz = min.y + (y as f32 + 0.5) * inv_h;
            let row_off = (y * w) as usize;
            for x in 0..w {
                let wx = min.x + (x as f32 + 0.5) * inv_w;
                let hx = crate::hexmap::world_to_axial(wx, wz);
                let (c, r) = crate::hexmap::offset_from_axial(hx);
                let p = row_off + x as usize;
                let idx4 = p * 4;
                if c < 0 || r < 0 || c >= map.cols || r >= map.rows {
                    self.pixel_tile[p] = -1;
                    self.base_rgba[idx4..idx4 + 4].copy_from_slice(&[8, 12, 16, 255]);
                    self.fogged_rgba[idx4..idx4 + 4].copy_from_slice(&[8, 12, 16, 255]);
                } else {
                    let ti = (r as usize) * cols_u + (c as usize);
                    self.pixel_tile[p] = ti as i32;
                    let rgb = tile_rgb[ti];
                    let fg = blend_fog_rgb(rgb);
                    self.base_rgba[idx4] = rgb[0];
                    self.base_rgba[idx4 + 1] = rgb[1];
                    self.base_rgba[idx4 + 2] = rgb[2];
                    self.base_rgba[idx4 + 3] = 255;
                    self.fogged_rgba[idx4] = fg[0];
                    self.fogged_rgba[idx4 + 1] = fg[1];
                    self.fogged_rgba[idx4 + 2] = fg[2];
                    self.fogged_rgba[idx4 + 3] = 255;
                }
            }
        }
    }

    /// 把当前视图的迷雾、支援落点、单位点光栅化到 `data`（282×148 RGBA）。
    pub fn render_into(&mut self, view: &WorldView, data: &mut Vec<u8>) {
        self.ensure_base(view);
        let w = MINIMAP_W;
        let h = MINIMAP_H;
        let count = (w * h) as usize;
        data.resize(count * 4, 255);

        if view.fog.reveal_all {
            data.copy_from_slice(&self.base_rgba);
        } else {
            let map = &view.map;
            let cols = map.cols.max(0) as usize;
            let rows = map.rows.max(0) as usize;
            let mut seen = vec![false; cols * rows];
            for &hx in &view.fog.terrain {
                let (c, r) = crate::hexmap::offset_from_axial(hx);
                if c >= 0 && r >= 0 && c < map.cols && r < map.rows {
                    seen[(r as usize) * cols + (c as usize)] = true;
                }
            }
            for p in 0..count {
                let ti = self.pixel_tile[p];
                let idx4 = p * 4;
                if ti >= 0 && seen[ti as usize] {
                    data[idx4..idx4 + 4].copy_from_slice(&self.base_rgba[idx4..idx4 + 4]);
                } else {
                    data[idx4..idx4 + 4].copy_from_slice(&self.fogged_rgba[idx4..idx4 + 4]);
                }
            }
        }
        draw_overlays(view, self.min, self.span, w, h, data);
    }
}

fn draw_overlays(view: &WorldView, min: Vec2, span: Vec2, w: u32, h: u32, data: &mut [u8]) {
    let mut put = |wx: f32, wz: f32, rgb: [u8; 3], size: i32| {
        let u = ((wx - min.x) / span.x).clamp(0.0, 1.0);
        let v = ((wz - min.y) / span.y).clamp(0.0, 1.0);
        let px = (u * w as f32) as i32;
        let py = (v * h as f32) as i32;
        for dy in -size..=size {
            let y = py + dy;
            if y < 0 || y >= h as i32 {
                continue;
            }
            for dx in -size..=size {
                let x = px + dx;
                if x < 0 || x >= w as i32 {
                    continue;
                }
                let idx = ((y as u32 * w + x as u32) * 4) as usize;
                data[idx] = rgb[0];
                data[idx + 1] = rgb[1];
                data[idx + 2] = rgb[2];
                data[idx + 3] = 255;
            }
        }
    };
    // 部署/招募阶段的可部署区：淡蓝色覆盖（与战役预览的蓝方出发区同色系）。
    for hx in &view.interaction.deploy_cells {
        let p = crate::hexmap::axial_to_world(*hx);
        put(p.x, p.y, [44, 108, 152], 4);
    }
    // 已呼叫、待抵达的战术支援：橙色落点（旧 support_pending 逐值）。
    for marker in &view.support_markers {
        if marker.side != view.interaction.viewer_side {
            continue;
        }
        for hx in &marker.area {
            let p = crate::hexmap::axial_to_world(*hx);
            put(p.x, p.y, [255, 150, 70], 1);
        }
        let p = crate::hexmap::axial_to_world(marker.hex);
        put(p.x, p.y, [255, 214, 150], 2);
    }
    let sel = view.interaction.selected.as_ref();
    for u in view.units.values().chain(view.air_units.values()) {
        if !u.visible {
            continue;
        }
        let world = crate::hexmap::axial_to_world(u.pos);
        let selected = sel
            .map(|s| s.side == u.side && s.label == u.label)
            .unwrap_or(false);
        let rgb = if selected { [255, 255, 255] } else { minimap_dot_rgb(u.side, view) };
        put(world.x, world.y, rgb, if selected { 4 } else { 2 });
    }
}

/// 282×148 小地图：地形配色 + 迷雾压暗 + 据点 + 支援落点 + 单位点 + 选中高亮。
pub fn build_minimap_image(view: &WorldView) -> Image {
    let map = &view.map;
    let (min, max) = crate::hexmap::map_bounds(map);
    let span = (max - min).max(Vec2::splat(1.0));
    let w = MINIMAP_W;
    let h = MINIMAP_H;
    let cols = map.cols.max(0) as usize;
    let rows = map.rows.max(0) as usize;

    let mut tile_rgb = build_tile_rgb_table(view);
    if !view.fog.reveal_all {
        let mut seen = vec![false; cols * rows];
        for &hx in &view.fog.terrain {
            let (c, r) = crate::hexmap::offset_from_axial(hx);
            if c >= 0 && r >= 0 && c < map.cols && r < map.rows {
                seen[(r as usize) * cols + (c as usize)] = true;
            }
        }
        for (i, rgb) in tile_rgb.iter_mut().enumerate() {
            if !seen[i] {
                *rgb = blend_fog_rgb(*rgb);
            }
        }
    }

    let mut data = vec![0u8; (w * h * 4) as usize];
    let inv_w = span.x / w as f32;
    let inv_h = span.y / h as f32;
    for y in 0..h {
        let wz = min.y + (y as f32 + 0.5) * inv_h;
        let row_off = (y * w) as usize;
        for x in 0..w {
            let wx = min.x + (x as f32 + 0.5) * inv_w;
            let hx = crate::hexmap::world_to_axial(wx, wz);
            let (c, r) = crate::hexmap::offset_from_axial(hx);
            let idx = (row_off + x as usize) * 4;
            if c < 0 || r < 0 || c >= map.cols || r >= map.rows {
                data[idx] = 8;
                data[idx + 1] = 12;
                data[idx + 2] = 16;
                data[idx + 3] = 255;
            } else {
                let rgb = tile_rgb[(r as usize) * cols + (c as usize)];
                data[idx] = rgb[0];
                data[idx + 1] = rgb[1];
                data[idx + 2] = rgb[2];
                data[idx + 3] = 255;
            }
        }
    }
    draw_overlays(view, min, span, w, h, &mut data);
    Image::new(
        Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::default(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view::{FogView, KeypointView, MapView, SelectedView, SupportMarkerView, UnitView};

    fn unit(pos: crate::view::Hex, side: u8, label: &str) -> UnitView {
        UnitView {
            model: "Tank".into(),
            variant: String::new(),
            side,
            faction: 0,
            pos,
            label: label.into(),
            hp: 2,
            max_hp: 2,
            actions_left: 2,
            foot: false,
            air: false,
            deployed: false,
            rooftop: false,
            suppressed: false,
            display_suppression: 0,
            missile_mode: false,
            aa_mode: false,
            visible: true,
            passengers: Vec::new(),
            height: 0.0,
            hover: 0.0,
            squad_weapon: String::new(),
        }
    }

    fn base_view() -> WorldView {
        WorldView {
            revision: 1,
            scene_revision: 1,
            map: MapView { cols: 12, rows: 8, ..default() },
            sides: crate::view::SideStyle::default_palette(),
            units: Default::default(),
            air_units: Default::default(),
            smoke: Default::default(),
            keypoints: Vec::new(),
            fog: FogView { reveal_all: true, ..default() },
            ghosts: Vec::new(),
            fog_fire_marks: Default::default(),
            interaction: Default::default(),
            support_markers: Vec::new(),
            effects: Vec::new(),
            test_mode: false,
            preview_zones: Vec::new(),
        }
    }

    fn pixel(img: &Image, x: u32, y: u32) -> [u8; 4] {
        let data = img.data.as_ref().expect("minimap has CPU data");
        let i = ((y * img.texture_descriptor.size.width + x) * 4) as usize;
        [data[i], data[i + 1], data[i + 2], data[i + 3]]
    }

    /// 世界坐标 → 小地图像素（与烘焙公式一致）。
    fn map_pixel(view: &WorldView, h: crate::view::Hex) -> (u32, u32) {
        let (min, max) = crate::hexmap::map_bounds(&view.map);
        let span = (max - min).max(Vec2::splat(1.0));
        let p = crate::hexmap::axial_to_world(h);
        let u = ((p.x - min.x) / span.x).clamp(0.0, 1.0);
        let v = ((p.y - min.y) / span.y).clamp(0.0, 1.0);
        ((u * 282.0) as u32, (v * 148.0) as u32)
    }

    #[test]
    fn terrain_colors_match_legacy() {
        let mut view = base_view();
        let h = crate::hexmap::offset_to_axial(5, 4);
        view.map.water.insert(h);
        let img = build_minimap_image(&view);
        let (x, y) = map_pixel(&view, h);
        assert_eq!(pixel(&img, x, y), [36, 68, 86, 255]);
    }

    #[test]
    fn fog_dims_unseen_terrain() {
        let mut view = base_view();
        let h = crate::hexmap::offset_to_axial(5, 4);
        view.fog.reveal_all = false;
        view.fog.terrain.clear();
        let img = build_minimap_image(&view);
        let (x, y) = map_pixel(&view, h);
        // 平原 (66,82,50) 向 (2,5,9) 混 0.62 → 约 (26,34,25)。
        let p = pixel(&img, x, y);
        assert!(p[0] < 40 && p[1] < 45 && p[2] < 35, "fogged pixel {p:?}");
        // 可见格保持原色。
        view.fog.terrain.insert(h);
        let img2 = build_minimap_image(&view);
        assert_eq!(pixel(&img2, x, y), [66, 82, 50, 255]);
    }

    #[test]
    fn keypoints_gold_and_units_dots() {
        let mut view = base_view();
        let kp = crate::hexmap::offset_to_axial(6, 4);
        view.keypoints.push(KeypointView {
            hex: kp,
            kind: "keypoint".into(),
            owner: Some(0),
            label: "KP".into(),
        });
        let uh = crate::hexmap::offset_to_axial(3, 3);
        view.units.insert(uh, unit(uh, 0, "A"));
        let img = build_minimap_image(&view);
        let (kx, ky) = map_pixel(&view, kp);
        assert_eq!(pixel(&img, kx, ky), [216, 178, 92, 255]);
        let (ux, uy) = map_pixel(&view, uh);
        assert_eq!(pixel(&img, ux, uy), [110, 206, 255, 255]);
    }

    #[test]
    fn selected_unit_white_and_support_marker() {
        let mut view = base_view();
        let uh = crate::hexmap::offset_to_axial(3, 3);
        view.units.insert(uh, unit(uh, 0, "A"));
        view.interaction.selected = Some(SelectedView {
            side: 0,
            label: "A".into(),
            air: false,
            pos: uh,
        });
        let sh = crate::hexmap::offset_to_axial(8, 5);
        view.support_markers.push(SupportMarkerView {
            kind: "artillery".into(),
            hex: sh,
            side: 0,
            area: vec![sh],
        });
        let img = build_minimap_image(&view);
        let (ux, uy) = map_pixel(&view, uh);
        let w = pixel(&img, ux, uy);
        assert!(w[0] >= 250 && w[1] >= 250 && w[2] >= 250, "selected white {w:?}");
        let (sx, sy) = map_pixel(&view, sh);
        assert_eq!(pixel(&img, sx, sy), [255, 214, 150, 255]);
    }
}