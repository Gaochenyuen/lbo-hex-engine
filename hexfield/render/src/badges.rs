//! 单位兵牌图标：CPU 光栅化剪影/徽章（128×80、透明背景、3× 超采样）。
//!
//! - **车辆**：把 3D 车体/炮塔几何投影成侧视剪影；
//! - **飞行器**：投影成俯视剪影（含按 45° 摆正的旋翼）；
//! - **步兵/武器徽章**：由模型包通过 [`BadgeIcons`] 注册绘制函数
//!   （内置军事包提供盾形徽章与武器侧视剪影）；
//! - 颜色只使用 side 调色板主色与白色。

use crate::config::ModelDetail;
use crate::presentation::BadgeRequest;
use crate::registry::{ModelCache, ModelRegistry, RotorAxis, UnitModel};
use crate::view::SideStyle;
use bevy::asset::RenderAssetUsages;
use bevy::prelude::*;
use bevy::render::mesh::{Indices, VertexAttributeValues};
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use std::collections::{HashMap, HashSet};

pub const W: usize = 128;
pub const H: usize = 80;
const SS: usize = 3;
const PAD: f32 = 7.0;

const BLUE: [f32; 4] = [90.0 / 255.0, 162.0 / 255.0, 220.0 / 255.0, 1.0];
const RED: [f32; 4] = [212.0 / 255.0, 103.0 / 255.0, 85.0 / 255.0, 1.0];
pub const WHITE: [f32; 4] = [242.0 / 255.0, 245.0 / 255.0, 239.0 / 255.0, 1.0];

/// 兵牌颜色（默认调色板与旧版一致：蓝方 #5aa2dc、红方 #d46755）。
pub fn side_color(sides: &[SideStyle], side: u8) -> Color {
    let [r, g, b] = side_rgb(sides, side);
    Color::srgb_u8(r, g, b)
}

fn side_rgb(sides: &[SideStyle], side: u8) -> [u8; 3] {
    sides
        .get(side as usize)
        .or_else(|| sides.first())
        .map(|s| s.color)
        .unwrap_or_else(|| SideStyle::default_palette()[side.min(1) as usize].color)
}

fn side_rgba(sides: &[SideStyle], side: u8) -> [f32; 4] {
    match side {
        0 => BLUE,
        1 => RED,
        _ => {
            let [r, g, b] = side_rgb(sides, side);
            [r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, 1.0]
        }
    }
}

/// 模型包注册的徽章绘制函数（步兵盾徽/武器剪影等）。
pub type BadgeDrawer = fn(&mut Canvas, [f32; 4]);

/// 徽章图标注册表：模型键 → 绘制函数；`top_view` 中的键用俯视剪影。
#[derive(Resource, Default)]
pub struct BadgeIcons {
    pub drawers: HashMap<String, BadgeDrawer>,
    pub top_view: HashSet<String>,
}

/// 兵牌图标缓存（键按是否使用 HVM 区分，High 与 Optimized 共享同一远景剪影结果）。
#[derive(Resource, Default)]
pub struct BadgeAssets {
    cache: HashMap<(String, u8, u8, bool), Handle<Image>>,
}

impl BadgeAssets {
    #[allow(clippy::too_many_arguments)]
    pub fn get(
        &mut self,
        name: &str,
        side: u8,
        faction: u8,
        detail: ModelDetail,
        sides: &[SideStyle],
        icons: &BadgeIcons,
        registry: &ModelRegistry,
        cache: &mut ModelCache,
        meshes: &mut Assets<Mesh>,
        images: &mut Assets<Image>,
    ) -> Handle<Image> {
        let uses_hvm = detail.uses_hvm() && !icons.drawers.contains_key(name);
        let key = (name.to_owned(), side, faction, uses_hvm);
        if let Some(h) = self.cache.get(&key) {
            return h.clone();
        }
        let color = side_rgba(sides, side);
        let image = if let Some(draw) = icons.drawers.get(name) {
            // 2D 徽章绘制器（步兵盾徽/武器剪影）不依赖 3D 网格，直接跳过昂贵的 3D 步兵班网格拼装。
            let mut canvas = Canvas::new();
            draw(&mut canvas, color);
            canvas_to_image(&canvas)
        } else {
            // 54×34 像素兵牌剪影始终使用远景 LOD 网格（约 1.5k~3k 面，替代 High 档 30 万+ 面），
            // 轮廓一致但 CPU 光栅化开销降低两个数量级。
            let badge_detail = if detail.uses_hvm() {
                ModelDetail::Optimized
            } else {
                ModelDetail::Low
            };
            let model = cache.get_lod(
                registry,
                name,
                side,
                2,
                true,
                faction,
                badge_detail,
                false,
                Default::default(),
                "",
                meshes,
            );
            build_badge_image(name, color, &model, meshes, icons)
        };
        let handle = images.add(image);
        self.cache.insert(key, handle.clone());
        handle
    }
}


#[derive(Clone, Copy)]
pub struct Pt(pub Vec2);

impl Pt {
    pub fn new(x: f32, y: f32) -> Self {
        Self(Vec2::new(x, y))
    }
}

pub struct Canvas {
    w: usize,
    h: usize,
    /// 直线 alpha RGBA，逻辑像素尺寸 × SS。
    px: Vec<[f32; 4]>,
}

impl Canvas {
    fn new() -> Self {
        Self {
            w: W * SS,
            h: H * SS,
            px: vec![[0.0, 0.0, 0.0, 0.0]; W * SS * H * SS],
        }
    }

    pub fn blend(&mut self, x: usize, y: usize, color: [f32; 4]) {
        if x >= self.w || y >= self.h {
            return;
        }
        let i = y * self.w + x;
        let dst = &mut self.px[i];
        let a = color[3];
        let out_a = a + dst[3] * (1.0 - a);
        if out_a <= 1e-5 {
            *dst = [0.0, 0.0, 0.0, 0.0];
            return;
        }
        for k in 0..3 {
            dst[k] = (color[k] * a + dst[k] * dst[3] * (1.0 - a)) / out_a;
        }
        dst[3] = out_a;
    }

    pub fn fill_rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: [f32; 4]) {
        let x0 = (x * SS as f32).floor().max(0.0) as usize;
        let y0 = (y * SS as f32).floor().max(0.0) as usize;
        let x1 = ((x + w) * SS as f32).ceil().min(self.w as f32) as usize;
        let y1 = ((y + h) * SS as f32).ceil().min(self.h as f32) as usize;
        for py in y0..y1 {
            for px in x0..x1 {
                self.blend(px, py, color);
            }
        }
    }

    pub fn fill_circle(&mut self, cx: f32, cy: f32, r: f32, color: [f32; 4]) {
        let x0 = ((cx - r) * SS as f32).floor().max(0.0) as usize;
        let y0 = ((cy - r) * SS as f32).floor().max(0.0) as usize;
        let x1 = ((cx + r) * SS as f32).ceil().min(self.w as f32) as usize;
        let y1 = ((cy + r) * SS as f32).ceil().min(self.h as f32) as usize;
        let rr = r * SS as f32;
        for py in y0..y1 {
            for px in x0..x1 {
                let dx = px as f32 + 0.5 - cx * SS as f32;
                let dy = py as f32 + 0.5 - cy * SS as f32;
                if dx * dx + dy * dy <= rr * rr {
                    self.blend(px, py, color);
                }
            }
        }
    }

    pub fn fill_ellipse_rot(
        &mut self,
        cx: f32,
        cy: f32,
        rx: f32,
        ry: f32,
        angle: f32,
        color: [f32; 4],
    ) {
        let r = rx.max(ry);
        let x0 = ((cx - r) * SS as f32).floor().max(0.0) as usize;
        let y0 = ((cy - r) * SS as f32).floor().max(0.0) as usize;
        let x1 = ((cx + r) * SS as f32).ceil().min(self.w as f32) as usize;
        let y1 = ((cy + r) * SS as f32).ceil().min(self.h as f32) as usize;
        let (s, c) = angle.sin_cos();
        for py in y0..y1 {
            for px in x0..x1 {
                let dx = px as f32 + 0.5 - cx * SS as f32;
                let dy = py as f32 + 0.5 - cy * SS as f32;
                let lx = dx * c + dy * s;
                let ly = -dx * s + dy * c;
                if (lx / (rx * SS as f32)).powi(2) + (ly / (ry * SS as f32)).powi(2) <= 1.0 {
                    self.blend(px, py, color);
                }
            }
        }
    }

    pub fn fill_poly(&mut self, pts: &[Pt], color: [f32; 4]) {
        if pts.len() < 3 {
            return;
        }
        let ys: Vec<f32> = pts.iter().map(|p| p.0.y).collect();
        let y_min = ys.iter().copied().fold(f32::INFINITY, f32::min);
        let y_max = ys.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        let y0 = (y_min * SS as f32).floor().max(0.0) as usize;
        let y1 = (y_max * SS as f32).ceil().min(self.h as f32) as usize;
        for py in y0..y1 {
            let scan = py as f32 + 0.5;
            let mut xs = Vec::new();
            for i in 0..pts.len() {
                let a = pts[i].0 * SS as f32;
                let b = pts[(i + 1) % pts.len()].0 * SS as f32;
                if (a.y <= scan && b.y > scan) || (b.y <= scan && a.y > scan) {
                    let t = (scan - a.y) / (b.y - a.y);
                    xs.push(a.x + t * (b.x - a.x));
                }
            }
            xs.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
            let mut i = 0;
            while i + 1 < xs.len() {
                let xa = xs[i].max(0.0) as usize;
                let xb = xs[i + 1].min(self.w as f32) as usize;
                for px in xa..xb {
                    self.blend(px, py, color);
                }
                i += 2;
            }
        }
    }

    pub fn fill_tri(&mut self, a: Vec2, b: Vec2, c: Vec2, color: [f32; 4]) {
        let a = a * SS as f32;
        let b = b * SS as f32;
        let c = c * SS as f32;
        let min_x = a.x.min(b.x).min(c.x).floor().max(0.0) as usize;
        let max_x = (a.x.max(b.x).max(c.x).ceil() as usize).min(self.w);
        let min_y = a.y.min(b.y).min(c.y).floor().max(0.0) as usize;
        let max_y = (a.y.max(b.y).max(c.y).ceil() as usize).min(self.h);
        let area = edge(a, b, c);
        if area.abs() < 1e-6 {
            return;
        }
        for py in min_y..max_y {
            for px in min_x..max_x {
                let p = Vec2::new(px as f32 + 0.5, py as f32 + 0.5);
                let w0 = edge(b, c, p) / area;
                let w1 = edge(c, a, p) / area;
                let w2 = edge(a, b, p) / area;
                if w0 >= -1e-4 && w1 >= -1e-4 && w2 >= -1e-4 {
                    self.blend(px, py, color);
                }
            }
        }
    }

    pub fn stroke(&mut self, pts: &[Pt], width: f32, color: [f32; 4]) {
        let r = width * 0.5;
        for pair in pts.windows(2) {
            let a = pair[0].0;
            let b = pair[1].0;
            let min_x = ((a.x.min(b.x) - r) * SS as f32).floor().max(0.0) as usize;
            let max_x = (((a.x.max(b.x) + r).ceil() as usize) * SS).min(self.w);
            let min_y = ((a.y.min(b.y) - r) * SS as f32).floor().max(0.0) as usize;
            let max_y = (((a.y.max(b.y) + r).ceil() as usize) * SS).min(self.h);
            let r2 = (r * SS as f32) * (r * SS as f32);
            let aa = a * SS as f32;
            let bb = b * SS as f32;
            for py in min_y..max_y {
                for px in min_x..max_x {
                    let p = Vec2::new(px as f32 + 0.5, py as f32 + 0.5);
                    let d = closest_on_segment(p, aa, bb);
                    if d.distance_squared(p) <= r2 {
                        self.blend(px, py, color);
                    }
                }
            }
        }
    }

    pub fn round_rect(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, color: [f32; 4]) {
        let r = r.min(w * 0.5).min(h * 0.5).max(0.0);
        self.fill_rect(x + r, y, w - r * 2.0, h, color);
        self.fill_rect(x, y + r, r, h - r * 2.0, color);
        self.fill_rect(x + w - r, y + r, r, h - r * 2.0, color);
        self.fill_circle(x + r, y + r, r, color);
        self.fill_circle(x + w - r, y + r, r, color);
        self.fill_circle(x + r, y + h - r, r, color);
        self.fill_circle(x + w - r, y + h - r, r, color);
    }

    /// 对已经画出的剪影做一次轻量膨胀，替代逐三角形描边。
    pub fn dilate(&mut self, color: [f32; 4], radius: i32) {
        let alpha: Vec<f32> = self.px.iter().map(|p| p[3]).collect();
        let rr = radius * radius;
        for y in 0..self.h {
            for x in 0..self.w {
                if alpha[y * self.w + x] <= 0.03 {
                    continue;
                }
                for dy in -radius..=radius {
                    for dx in -radius..=radius {
                        if dx * dx + dy * dy > rr {
                            continue;
                        }
                        let nx = x as i32 + dx;
                        let ny = y as i32 + dy;
                        if nx >= 0 && ny >= 0 && (nx as usize) < self.w && (ny as usize) < self.h {
                            self.blend(
                                nx as usize,
                                ny as usize,
                                [color[0], color[1], color[2], 0.92],
                            );
                        }
                    }
                }
            }
        }
    }

    pub fn downsample(&self) -> Vec<u8> {
        let mut out = vec![0u8; W * H * 4];
        for y in 0..H {
            for x in 0..W {
                let mut acc = [0.0f32; 4];
                for sy in 0..SS {
                    for sx in 0..SS {
                        let p = self.px[(y * SS + sy) * self.w + x * SS + sx];
                        let a = p[3];
                        acc[0] += p[0] * a;
                        acc[1] += p[1] * a;
                        acc[2] += p[2] * a;
                        acc[3] += a;
                    }
                }
                let n = (SS * SS) as f32;
                let a = acc[3] / n;
                let i = (y * W + x) * 4;
                if a > 1e-4 {
                    out[i] = ((acc[0] / acc[3]) * 255.0).clamp(0.0, 255.0) as u8;
                    out[i + 1] = ((acc[1] / acc[3]) * 255.0).clamp(0.0, 255.0) as u8;
                    out[i + 2] = ((acc[2] / acc[3]) * 255.0).clamp(0.0, 255.0) as u8;
                    out[i + 3] = (a * 255.0).clamp(0.0, 255.0) as u8;
                }
            }
        }
        out
    }
}

fn edge(a: Vec2, b: Vec2, c: Vec2) -> f32 {
    (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x)
}

fn closest_on_segment(p: Vec2, a: Vec2, b: Vec2) -> Vec2 {
    let ab = b - a;
    let denom = ab.length_squared();
    if denom <= 1e-8 {
        return a;
    }
    let t = ((p - a).dot(ab) / denom).clamp(0.0, 1.0);
    a + ab * t
}

pub fn quad(p0: Vec2, c: Vec2, p1: Vec2, n: usize) -> Vec<Pt> {
    let mut out = Vec::new();
    for i in 1..=n {
        let t = i as f32 / n as f32;
        let u = 1.0 - t;
        out.push(Pt(u * u * p0 + 2.0 * u * t * c + t * t * p1));
    }
    out
}

pub fn rot(p: Vec2, angle: f32) -> Vec2 {
    let (s, c) = angle.sin_cos();
    Vec2::new(p.x * c - p.y * s, p.x * s + p.y * c)
}
/* ------------------------------------------------------------------ */
/* 图标构建                                                            */
/* ------------------------------------------------------------------ */

fn canvas_to_image(canvas: &Canvas) -> Image {
    let data = canvas.downsample();
    Image::new(
        Extent3d {
            width: W as u32,
            height: H as u32,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::default(),
    )
}

fn build_badge_image(
    name: &str,
    color: [f32; 4],
    model: &UnitModel,
    meshes: &Assets<Mesh>,
    icons: &BadgeIcons,
) -> Image {
    let mut canvas = Canvas::new();
    if let Some(draw) = icons.drawers.get(name) {
        draw(&mut canvas, color);
    } else if icons.top_view.contains(name) {
        draw_model_silhouette(&mut canvas, model, meshes, true, color);
    } else {
        draw_model_silhouette(&mut canvas, model, meshes, false, color);
    }
    canvas_to_image(&canvas)
}

/* ------------------------------------------------------------------ */
/* 3D 模型 → 剪影                                                       */
/* ------------------------------------------------------------------ */

pub fn mesh_triangles(mesh: &Mesh, pivot: Vec3, view_top: bool, spin: f32, out: &mut Vec<[Vec2; 3]>) {
    let Some(VertexAttributeValues::Float32x3(pos)) = mesh.attribute(Mesh::ATTRIBUTE_POSITION)
    else {
        return;
    };
    let index_at = |indices: &Indices, i: usize| -> usize {
        match indices {
            Indices::U16(v) => v[i] as usize,
            Indices::U32(v) => v[i] as usize,
        }
    };
    let project = |i: usize| -> Vec2 {
        let mut x = pos[i][0];
        let mut z = pos[i][2];
        if spin != 0.0 {
            let c = spin.cos();
            let s = spin.sin();
            let nx = x * c - z * s;
            let nz = x * s + z * c;
            x = nx;
            z = nz;
        }
        x += pivot.x;
        let y = pos[i][1] + pivot.y;
        z += pivot.z;
        if view_top {
            Vec2::new(x, z)
        } else {
            Vec2::new(x, y)
        }
    };
    if let Some(indices) = mesh.indices() {
        let n = indices.len();
        for t in (0..n).step_by(3) {
            if t + 2 >= n {
                break;
            }
            out.push([
                project(index_at(indices, t)),
                project(index_at(indices, t + 1)),
                project(index_at(indices, t + 2)),
            ]);
        }
    } else {
        for i in (0..pos.len()).step_by(3) {
            if i + 2 >= pos.len() {
                break;
            }
            out.push([project(i), project(i + 1), project(i + 2)]);
        }
    }
}

pub fn draw_model_silhouette(
    canvas: &mut Canvas,
    model: &UnitModel,
    meshes: &Assets<Mesh>,
    view_top: bool,
    color: [f32; 4],
) {
    let mut tris = Vec::new();
    if let Some(body) = meshes.get(&model.body) {
        mesh_triangles(body, Vec3::ZERO, view_top, 0.0, &mut tris);
    }
    if let Some(turret) = &model.turret {
        if let Some(mesh) = meshes.get(turret) {
            mesh_triangles(mesh, model.turret_pivot, view_top, 0.0, &mut tris);
        }
    }
    if view_top {
        for rotor in &model.rotors {
            if let Some(mesh) = meshes.get(&rotor.blades) {
                mesh_triangles(
                    mesh,
                    rotor.offset,
                    true,
                    std::f32::consts::FRAC_PI_4,
                    &mut tris,
                );
            }
        }
    }
    if tris.is_empty() {
        canvas.round_rect(26.0, 24.0, 76.0, 32.0, 6.0, color);
        return;
    }
    let mut min = Vec2::splat(f32::INFINITY);
    let mut max = Vec2::splat(f32::NEG_INFINITY);
    for tri in &tris {
        for p in tri {
            min = min.min(*p);
            max = max.max(*p);
        }
    }
    let bw = (max.x - min.x).max(1e-6);
    let bh = (max.y - min.y).max(1e-6);
    let scale = ((W as f32 - PAD * 2.0) / bw).min((H as f32 - PAD * 2.0) / bh);
    let ox = (W as f32 - bw * scale) * 0.5 - min.x * scale;
    // 画布 Y 向下，模型 +Y / +Z 向上。
    let map = |p: Vec2| -> Vec2 {
        Vec2::new(
            p.x * scale + ox,
            H as f32 - (p.y * scale + (H as f32 - bh * scale) * 0.5 - min.y * scale),
        )
    };
    // 快速二值掩码光栅化：剪影是纯单色不透明填充，用无除法的边函数写入掩码并跳过已覆盖像素。
    let cw = canvas.w;
    let ch = canvas.h;
    let mut mask = vec![0u8; cw * ch];
    let ss = SS as f32;
    for tri in &tris {
        let a = map(tri[0]) * ss;
        let b = map(tri[1]) * ss;
        let c = map(tri[2]) * ss;
        let area = edge(a, b, c);
        if area.abs() < 1e-4 {
            continue;
        }
        let min_x = a.x.min(b.x).min(c.x).floor().max(0.0) as usize;
        let max_x = (a.x.max(b.x).max(c.x).ceil() as usize).min(cw);
        let min_y = a.y.min(b.y).min(c.y).floor().max(0.0) as usize;
        let max_y = (a.y.max(b.y).max(c.y).ceil() as usize).min(ch);
        let (a, b, c, area) = if area < 0.0 {
            (a, c, b, -area)
        } else {
            (a, b, c, area)
        };
        let tol = -1e-4 * area;
        for py in min_y..max_y {
            let fy = py as f32 + 0.5;
            let row = py * cw;
            for px in min_x..max_x {
                if mask[row + px] != 0 {
                    continue;
                }
                let p = Vec2::new(px as f32 + 0.5, fy);
                if edge(b, c, p) >= tol && edge(c, a, p) >= tol && edge(a, b, p) >= tol {
                    mask[row + px] = 1;
                }
            }
        }
    }
    // 1px 级别的快速膨胀（替代对 384×240 画布做百万次浮点 blend）。
    let solid = [color[0], color[1], color[2], 1.0];
    let fringe = [color[0], color[1], color[2], 0.92];
    for y in 0..ch {
        let row = y * cw;
        for x in 0..cw {
            if mask[row + x] == 1 {
                canvas.px[row + x] = solid;
                continue;
            }
            // 仅对未填充像素检查半径 2 邻域是否紧挨实心剪影。
            let y0 = y.saturating_sub(2);
            let y1 = (y + 2).min(ch - 1);
            let x0 = x.saturating_sub(2);
            let x1 = (x + 2).min(cw - 1);
            let mut near = false;
            'nbr: for ny in y0..=y1 {
                let dy = ny as i32 - y as i32;
                let dy2 = dy * dy;
                let nrow = ny * cw;
                for nx in x0..=x1 {
                    let dx = nx as i32 - x as i32;
                    if dx * dx + dy2 <= 4 && mask[nrow + nx] == 1 {
                        near = true;
                        break 'nbr;
                    }
                }
            }
            if near {
                canvas.px[row + x] = fringe;
            }
        }
    }
    // 直升机俯视兵牌：在模型剪影上再明确画出 45° 错开的桨叶，
    // 刃数按模型实际旋翼数量绘制，避免细长桨叶在 54×34 的兵牌里被淹没。
    if view_top {
        for rotor in &model.rotors {
            if rotor.axis != RotorAxis::Y {
                continue;
            }
            let center = map(Vec2::new(rotor.offset.x, rotor.offset.z));
            let radius = rotor.radius * scale;
            if radius < 2.0 {
                continue;
            }
            let blade_w = (radius * 0.13).max(1.6);
            for k in 0..rotor.blade_count.max(2) {
                let angle = std::f32::consts::FRAC_PI_4
                    + k as f32 * std::f32::consts::TAU / rotor.blade_count.max(2) as f32;
                let tip = center + Vec2::new(angle.cos(), angle.sin()) * radius;
                canvas.stroke(&[Pt(center), Pt(tip)], blade_w, color);
            }
            canvas.fill_circle(center.x, center.y, (radius * 0.16).max(1.2), color);
        }
    }
}
/// 处理兵牌图标请求（markers 挂上 BadgeRequest 后由本系统填充 ImageNode）。
pub fn fulfill_requests(
    mut commands: Commands,
    frame: Option<Res<crate::ViewFrame>>,
    mut badges: ResMut<BadgeAssets>,
    icons: Res<BadgeIcons>,
    registry: Res<ModelRegistry>,
    mut cache: ResMut<ModelCache>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut images: ResMut<Assets<Image>>,
    mut requests: Query<(Entity, &BadgeRequest, &mut ImageNode)>,
) {
    let sides: Vec<SideStyle> = frame
        .map(|f| f.view.sides.clone())
        .unwrap_or_else(SideStyle::default_palette);
    for (entity, req, mut node) in &mut requests {
        node.image = badges.get(
            &req.model,
            req.side,
            req.faction,
            req.detail,
            &sides,
            &icons,
            &registry,
            &mut cache,
            &mut meshes,
            &mut images,
        );
        commands.entity(entity).remove::<BadgeRequest>();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_registry() -> ModelRegistry {
        let mut r = ModelRegistry::default();
        r.register("Box", false, |_| {
            let mut mb = crate::mesh_kit::MeshBuilder::new();
            mb.box_(Vec3::new(0.0, 1.0, 0.0), Vec3::new(4.0, 2.0, 2.0), Color::WHITE);
            crate::registry::ModelDraft {
                muzzle: None,
                body: mb.build(),
                turret: None,
                turret_pivot: Vec3::ZERO,
                rotors: Vec::new(),
                height: 2.0,
                foot: false,
            }
        });
        r
    }

    #[test]
    fn badge_renders_visible_pixels_and_side_colors() {
        let registry = test_registry();
        let icons = BadgeIcons::default();
        let sides = SideStyle::default_palette();
        let mut meshes = Assets::<Mesh>::default();
        let mut images = Assets::<Image>::default();
        let mut models = ModelCache::default();
        let mut badges = BadgeAssets::default();
        let h = badges.get("Box", 0, 0, ModelDetail::Low, &sides, &icons, &registry, &mut models, &mut meshes, &mut images);
        let img = images.get(&h).expect("badge image");
        let data = img.data.as_ref().expect("badge data");
        assert_eq!(data.len(), W * H * 4);
        assert!(data.chunks_exact(4).any(|p| p[3] > 0), "兵牌没有可见像素");
        let red = badges.get("Box", 1, 1, ModelDetail::Low, &sides, &icons, &registry, &mut models, &mut meshes, &mut images);
        let data = images.get(&red).unwrap().data.as_ref().unwrap();
        let (r, g, b) = data.chunks_exact(4).filter(|p| p[3] > 200).fold((0u32, 0u32, 0u32), |acc, p| {
            (acc.0 + p[0] as u32, acc.1 + p[1] as u32, acc.2 + p[2] as u32)
        });
        assert!(r > g && r > b, "红方兵牌没有使用红色");
    }
}
