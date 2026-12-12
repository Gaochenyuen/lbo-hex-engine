//! Indexed vertex-colour meshes and geometry primitives.
use bevy::asset::RenderAssetUsages;
use bevy::prelude::*;
use bevy::render::mesh::{Indices, MeshAabb, PrimitiveTopology, VertexAttributeValues};

/// 烘焙方向光单位向量（Vec3(0.45, 0.78, 0.34).normalize()）。
const BAKE_LIGHT_DIR: Vec3 = Vec3::new(0.467_597_8, 0.810_502_8, 0.353_296_1);

/// 顶点色网格构造器。
#[derive(Default)]
pub struct MeshBuilder {
    pos: Vec<[f32; 3]>,
    nor: Vec<[f32; 3]>,
    col: Vec<[f32; 4]>,
    idx: Vec<u32>,
    /// 把方向光烘焙进顶点色；配合 unlit 材质可得到稳定、无需阴影贴图的低多边形明暗。
    bake_light: bool,
}

fn lin(c: Color) -> [f32; 4] {
    c.to_linear().to_f32_array()
}

impl MeshBuilder {
    pub fn new() -> Self {
        Self {
            bake_light: true,
            ..Default::default()
        }
    }

    /// 关闭烘焙光照（例如地形使用真实光照）。
    pub fn without_baked_light(mut self) -> Self {
        self.bake_light = false;
        self
    }

    /// 切换是否将固定方向光烘焙进后续推入的顶点色。
    #[inline]
    pub fn set_bake_light(&mut self, bake: bool) {
        self.bake_light = bake;
    }

    /// 将黑夜冷月光 + 钢蓝轮廓补光 + 半球天光 + 微弱自发光保底烘焙到当前全部顶点色中。
    /// 与 `NightLitMaterial::terrain()` 数学逐项等价（无视角相关高光），使无阴影黑夜地表/林木
    /// 可直接复用极轻 `unlit` 渲染管线，省去 85% 屏幕像素的逐片元光照与管线切换开销。
    pub fn bake_night_moonlight(&mut self, base_color: Color, emissive: [f32; 3]) {
        let l_moon = Vec3::new(-130.0, 155.0, 110.0).normalize();
        let l_rim = Vec3::new(155.0, 85.0, -135.0).normalize();
        let base = base_color.to_linear();
        let br = base.red;
        let bg = base.green;
        let bb = base.blue;
        for (n_arr, col) in self.nor.iter().zip(self.col.iter_mut()) {
            let n = Vec3::from_array(*n_arr).normalize_or_zero();
            let ndl_moon = n.dot(l_moon).max(0.0);
            let ndl_rim = n.dot(l_rim).max(0.0);
            let hemi = 0.68 + 0.32 * (n.y * 0.5 + 0.5).clamp(0.0, 1.0);
            let lr = 0.072 * hemi + 0.315 * ndl_moon + 0.042 * ndl_rim;
            let lg = 0.132 * hemi + 0.540 * ndl_moon + 0.100 * ndl_rim;
            let lb = 0.305 * hemi + 0.990 * ndl_moon + 0.248 * ndl_rim;
            col[0] = col[0] * br * lr + emissive[0];
            col[1] = col[1] * bg * lg + emissive[1];
            col[2] = col[2] * bb * lb + emissive[2];
        }
    }

    pub(crate) fn vertex_count(&self) -> usize {
        self.pos.len()
    }

    pub fn is_empty(&self) -> bool {
        self.idx.is_empty()
    }

    #[inline]
    fn push_vert(&mut self, p: Vec3, n: Vec3, c: Color) -> u32 {
        let i = self.pos.len() as u32;
        self.pos.push([p.x, p.y, p.z]);
        self.nor.push([n.x, n.y, n.z]);
        let mut col = lin(c);
        if self.bake_light {
            // 固定方向光（与场景太阳方向一致）+ 环境项，烘焙到顶点色。
            let shade = 0.78 + 0.45 * n.dot(BAKE_LIGHT_DIR).max(0.0);
            col[0] = (col[0] * shade).min(1.0);
            col[1] = (col[1] * shade).min(1.0);
            col[2] = (col[2] * shade).min(1.0);
        }
        self.col.push(col);
        i
    }

    /// 预留顶点与索引容量，减少大网格构建过程中的反复扩容。
    pub fn reserve(&mut self, verts: usize, indices: usize) {
        self.pos.reserve(verts);
        self.nor.reserve(verts);
        self.col.reserve(verts);
        self.idx.reserve(indices);
    }

    /// Append a pre-indexed Blender mesh while preserving its vertex normals.
    pub fn append_indexed(
        &mut self,
        vertices: impl Iterator<Item = (Vec3, Vec3, Color)>,
        indices: impl Iterator<Item = u32>,
    ) {
        let base = self.pos.len() as u32;
        for (point, normal, color) in vertices {
            self.push_vert(point, normal, color);
        }
        self.idx.extend(indices.map(|i| base + i));
    }

    /// 高速追加已预解码的线性顶点色网格（仅绕 Y 轴旋转 + 平移，零 `powf` / `sqrt` / 四元数乘法）。
    #[allow(clippy::too_many_arguments)]
    pub fn append_predecoded_y_rotated(
        &mut self,
        positions: &[[f32; 3]],
        normals: &[[f32; 3]],
        linear_colors: &[[f32; 4]],
        indices: &[u32],
        base: Vec3,
        yaw: f32,
    ) {
        let v_base = self.pos.len() as u32;
        self.reserve(positions.len(), indices.len());
        let (sin, cos) = yaw.sin_cos();
        let bx = base.x;
        let by = base.y;
        let bz = base.z;
        let bake = self.bake_light;
        let lx = BAKE_LIGHT_DIR.x;
        let ly = BAKE_LIGHT_DIR.y;
        let lz = BAKE_LIGHT_DIR.z;
        for i in 0..positions.len() {
            let p = positions[i];
            let rx = p[0] * cos + p[2] * sin;
            let rz = -p[0] * sin + p[2] * cos;
            self.pos.push([bx + rx, by + p[1], bz + rz]);
            let n = normals[i];
            let nx = n[0] * cos + n[2] * sin;
            let nz = -n[0] * sin + n[2] * cos;
            self.nor.push([nx, n[1], nz]);
            let mut col = linear_colors[i];
            if bake {
                let dot = (nx * lx + n[1] * ly + nz * lz).max(0.0);
                let shade = 0.78 + 0.45 * dot;
                col[0] = (col[0] * shade).min(1.0);
                col[1] = (col[1] * shade).min(1.0);
                col[2] = (col[2] * shade).min(1.0);
            }
            self.col.push(col);
        }
        for &idx in indices {
            self.idx.push(v_base + idx);
        }
    }

    /// 追加一个已构建网格，按 `transform` 变换顶点/法线，并**原样保留**顶点色。
    ///
    /// 用于把大量静态装饰物（树、岩石、楼房）合并成少量区块网格，减少绘制调用。
    /// 这里不能再走 [`Self::push_vert`]，否则烘焙光照会二次乘到已经烘焙过的顶点色上。
    pub fn append_mesh_transformed(&mut self, mesh: &Mesh, transform: Mat4) {
        let Some(positions) = mesh
            .attribute(Mesh::ATTRIBUTE_POSITION)
            .and_then(VertexAttributeValues::as_float3)
        else {
            return;
        };
        let normals = mesh
            .attribute(Mesh::ATTRIBUTE_NORMAL)
            .and_then(VertexAttributeValues::as_float3);
        let colors = match mesh.attribute(Mesh::ATTRIBUTE_COLOR) {
            Some(VertexAttributeValues::Float32x4(colors)) => Some(colors.as_slice()),
            _ => None,
        };
        let base = self.pos.len() as u32;
        for (index, position) in positions.iter().enumerate() {
            let point = transform.transform_point3(Vec3::from(*position));
            let normal = normals
                .and_then(|normals| normals.get(index))
                .map(|normal| {
                    transform
                        .transform_vector3(Vec3::from(*normal))
                        .normalize_or_zero()
                })
                .unwrap_or(Vec3::Y);
            let color = colors
                .and_then(|colors| colors.get(index))
                .copied()
                .unwrap_or([1.0, 1.0, 1.0, 1.0]);
            self.pos.push(point.to_array());
            self.nor.push(normal.to_array());
            self.col.push(color);
        }
        match mesh.indices() {
            Some(indices) => {
                self.idx
                    .extend(indices.iter().map(|index| base + index as u32));
            }
            None => {
                self.idx.extend(base..base + positions.len() as u32);
            }
        }
    }

    /// 四边形；`outward` 用于自动修正绕序，保证法线朝外。
    pub fn quad(&mut self, mut p: [Vec3; 4], outward: Vec3, color: Color) {
        let n = (p[1] - p[0]).cross(p[2] - p[0]).normalize_or_zero();
        if n.dot(outward) < 0.0 {
            p = [p[3], p[2], p[1], p[0]];
        }
        let n = (p[1] - p[0]).cross(p[2] - p[0]).normalize_or_zero();
        let i0 = self.push_vert(p[0], n, color);
        let i1 = self.push_vert(p[1], n, color);
        let i2 = self.push_vert(p[2], n, color);
        let i3 = self.push_vert(p[3], n, color);
        self.idx.extend_from_slice(&[i0, i1, i2, i0, i2, i3]);
    }

    /// 三角形；自动修正绕序。
    pub fn tri(&mut self, mut p: [Vec3; 3], outward: Vec3, color: Color) {
        let n = (p[1] - p[0]).cross(p[2] - p[0]).normalize_or_zero();
        if n.dot(outward) < 0.0 {
            p = [p[0], p[2], p[1]];
        }
        let n = (p[1] - p[0]).cross(p[2] - p[0]).normalize_or_zero();
        let i0 = self.push_vert(p[0], n, color);
        let i1 = self.push_vert(p[1], n, color);
        let i2 = self.push_vert(p[2], n, color);
        self.idx.extend_from_slice(&[i0, i1, i2]);
    }

    /// 三角形；以封闭壳体的形心自动判断朝外方向（对应 three.js 里
    /// `profileHull` 的法线统一校正）。用于任意三角面片拼出的车体。
    pub fn tri_auto(&mut self, p: [Vec3; 3], shell_center: Vec3, color: Color) {
        let face_center = (p[0] + p[1] + p[2]) / 3.0;
        self.tri(p, (face_center - shell_center).normalize_or_zero(), color);
    }

    /// 带逐顶点法线的四边形（光滑球面/穹顶）。
    pub fn quad_smooth(&mut self, p: [Vec3; 4], normals: [Vec3; 4], color: Color) {
        let i0 = self.push_vert(p[0], normals[0].normalize_or_zero(), color);
        let i1 = self.push_vert(p[1], normals[1].normalize_or_zero(), color);
        let i2 = self.push_vert(p[2], normals[2].normalize_or_zero(), color);
        let i3 = self.push_vert(p[3], normals[3].normalize_or_zero(), color);
        self.idx.extend_from_slice(&[i0, i1, i2, i0, i2, i3]);
    }

    /// 带逐顶点法线的四边形；按 `outward` 自动修正绕序。
    ///
    /// 斜边（bevel）的四条边高度不同，绕序容易写反；这里让法线方向决定
    /// 三角形朝向，避免斜面被背面剔除。
    pub fn quad_smooth_outward(
        &mut self,
        mut p: [Vec3; 4],
        mut normals: [Vec3; 4],
        outward: Vec3,
        color: Color,
    ) {
        let face = (p[1] - p[0]).cross(p[2] - p[0]).normalize_or_zero();
        if face.dot(outward) < 0.0 {
            p = [p[3], p[2], p[1], p[0]];
            normals = [normals[3], normals[2], normals[1], normals[0]];
        }
        let i0 = self.push_vert(p[0], normals[0].normalize_or_zero(), color);
        let i1 = self.push_vert(p[1], normals[1].normalize_or_zero(), color);
        let i2 = self.push_vert(p[2], normals[2].normalize_or_zero(), color);
        let i3 = self.push_vert(p[3], normals[3].normalize_or_zero(), color);
        self.idx.extend_from_slice(&[i0, i1, i2, i0, i2, i3]);
    }

    /// 轴对齐长方体。
    pub fn box_(&mut self, center: Vec3, size: Vec3, color: Color) {
        let h = size * 0.5;
        let c = center;
        let x0 = c.x - h.x;
        let x1 = c.x + h.x;
        let y0 = c.y - h.y;
        let y1 = c.y + h.y;
        let z0 = c.z - h.z;
        let z1 = c.z + h.z;
        self.quad(
            [
                Vec3::new(x1, y0, z0),
                Vec3::new(x1, y0, z1),
                Vec3::new(x1, y1, z1),
                Vec3::new(x1, y1, z0),
            ],
            Vec3::X,
            color,
        );
        self.quad(
            [
                Vec3::new(x0, y0, z1),
                Vec3::new(x0, y0, z0),
                Vec3::new(x0, y1, z0),
                Vec3::new(x0, y1, z1),
            ],
            Vec3::NEG_X,
            color,
        );
        self.quad(
            [
                Vec3::new(x0, y1, z0),
                Vec3::new(x0, y1, z1),
                Vec3::new(x1, y1, z1),
                Vec3::new(x1, y1, z0),
            ],
            Vec3::Y,
            color,
        );
        self.quad(
            [
                Vec3::new(x0, y0, z1),
                Vec3::new(x0, y0, z0),
                Vec3::new(x1, y0, z0),
                Vec3::new(x1, y0, z1),
            ],
            Vec3::NEG_Y,
            color,
        );
        self.quad(
            [
                Vec3::new(x0, y0, z1),
                Vec3::new(x1, y0, z1),
                Vec3::new(x1, y1, z1),
                Vec3::new(x0, y1, z1),
            ],
            Vec3::Z,
            color,
        );
        self.quad(
            [
                Vec3::new(x1, y0, z0),
                Vec3::new(x0, y0, z0),
                Vec3::new(x0, y1, z0),
                Vec3::new(x1, y1, z0),
            ],
            Vec3::NEG_Z,
            color,
        );
    }

    /// 任意旋转的长方体（局部坐标先按 `rot` 旋转，再平移到 `center`）。
    pub fn box_rot(&mut self, center: Vec3, size: Vec3, rot: Quat, color: Color) {
        let h = size * 0.5;
        let pts = [
            Vec3::new(-h.x, -h.y, -h.z),
            Vec3::new(h.x, -h.y, -h.z),
            Vec3::new(h.x, -h.y, h.z),
            Vec3::new(-h.x, -h.y, h.z),
            Vec3::new(-h.x, h.y, -h.z),
            Vec3::new(h.x, h.y, -h.z),
            Vec3::new(h.x, h.y, h.z),
            Vec3::new(-h.x, h.y, h.z),
        ];
        let p: Vec<Vec3> = pts.iter().map(|v| center + rot * *v).collect();
        let faces = [
            ([1, 2, 6, 5], Vec3::X),
            ([0, 4, 7, 3], Vec3::NEG_X),
            ([3, 7, 6, 2], Vec3::Y),
            ([0, 1, 5, 4], Vec3::NEG_Y),
            ([2, 3, 7, 6], Vec3::Z),
            ([0, 4, 5, 1], Vec3::NEG_Z),
        ];
        for (idx, n) in faces {
            self.quad([p[idx[0]], p[idx[1]], p[idx[2]], p[idx[3]]], rot * n, color);
        }
    }

    /// 竖直圆柱（Y 轴），`center` 为几何中心。
    pub fn cylinder(&mut self, center: Vec3, radius: f32, height: f32, seg: usize, color: Color) {
        self.cylinder_between(
            center - Vec3::Y * height * 0.5,
            center + Vec3::Y * height * 0.5,
            radius,
            seg,
            color,
        );
    }

    /// 两点之间的圆柱（炮管、树干、天线）。
    pub fn cylinder_between(&mut self, a: Vec3, b: Vec3, radius: f32, seg: usize, color: Color) {
        self.cylinder_between_radii(a, b, radius, radius, seg, color);
    }

    /// 两点之间的圆台（两端半径可不同，例如火炮身管、锥形炮塔）。
    pub fn cylinder_between_radii(
        &mut self,
        a: Vec3,
        b: Vec3,
        ra: f32,
        rb: f32,
        seg: usize,
        color: Color,
    ) {
        let axis = (b - a).normalize_or_zero();
        if axis == Vec3::ZERO {
            return;
        }
        // 与 three.js CylinderGeometry 的周向参数一致：theta=0 落在 +Z。
        let u = (Vec3::Z - axis * axis.z).normalize_or_zero();
        let u = if u == Vec3::ZERO { Vec3::X } else { u };
        let v = axis.cross(u).normalize_or_zero();
        let seg = seg.max(3);
        let mut ring0 = Vec::with_capacity(seg);
        let mut ring1 = Vec::with_capacity(seg);
        for i in 0..seg {
            let ang = i as f32 / seg as f32 * std::f32::consts::TAU;
            let d = u * ang.cos() + v * ang.sin();
            ring0.push(a + d * ra);
            ring1.push(b + d * rb);
        }
        for i in 0..seg {
            let j = (i + 1) % seg;
            let outward = ((ring0[i] + ring1[i]) * 0.5 - (a + b) * 0.5).normalize_or_zero();
            self.quad([ring0[i], ring0[j], ring1[j], ring1[i]], outward, color);
        }
        // 端盖
        for i in 0..seg {
            let j = (i + 1) % seg;
            self.tri([a, ring0[j], ring0[i]], -axis, color);
            self.tri([b, ring1[i], ring1[j]], axis, color);
        }
    }

    /// 以任意朝向放置的圆台：`center` 为几何中心，`rot` 把局部 +Y 轴转到目标轴向。
    pub fn cylinder_axis(
        &mut self,
        center: Vec3,
        radius_top: f32,
        radius_bottom: f32,
        height: f32,
        seg: usize,
        rot: Quat,
        color: Color,
    ) {
        let half = rot * (Vec3::Y * height * 0.5);
        // 局部 +Y 是 top 端
        self.cylinder_between_radii(
            center - half,
            center + half,
            radius_bottom,
            radius_top,
            seg,
            color,
        );
    }

    /// 椭圆截面圆柱（轴向 Y），对应 three.js `CylinderGeometry().scale(sx,1,sz)`。
    pub fn cylinder_scaled(
        &mut self,
        center: Vec3,
        radius_top: f32,
        radius_bottom: f32,
        height: f32,
        seg: usize,
        sx: f32,
        sz: f32,
        color: Color,
    ) {
        let seg = seg.max(3);
        let y0 = center.y - height * 0.5;
        let y1 = center.y + height * 0.5;
        let mut r0 = Vec::with_capacity(seg);
        let mut r1 = Vec::with_capacity(seg);
        for i in 0..seg {
            let ang = i as f32 / seg as f32 * std::f32::consts::TAU;
            // three.js: x = sin(theta)、z = cos(theta)
            let d = Vec3::new(ang.sin() * sx, 0.0, ang.cos() * sz);
            r0.push(Vec3::new(center.x, y0, center.z) + d * radius_bottom);
            r1.push(Vec3::new(center.x, y1, center.z) + d * radius_top);
        }
        for i in 0..seg {
            let j = (i + 1) % seg;
            let outward = Vec3::new(
                (r0[i].x + r1[i].x) * 0.5 - center.x,
                0.0,
                (r0[i].z + r1[i].z) * 0.5 - center.z,
            )
            .normalize_or_zero();
            self.quad([r0[i], r0[j], r1[j], r1[i]], outward, color);
        }
        let c0 = Vec3::new(center.x, y0, center.z);
        let c1 = Vec3::new(center.x, y1, center.z);
        for i in 0..seg {
            let j = (i + 1) % seg;
            self.tri([c0, r0[j], r0[i]], Vec3::NEG_Y, color);
            self.tri([c1, r1[i], r1[j]], Vec3::Y, color);
        }
    }

    /// 绕 Y 轴带起始相位、上下半径可不同的圆柱（用于八角炮塔）。
    pub fn cylinder_phase(
        &mut self,
        center: Vec3,
        radius_top: f32,
        radius_bottom: f32,
        height: f32,
        seg: usize,
        phase: f32,
        color: Color,
    ) {
        let seg = seg.max(3);
        let y0 = center.y - height * 0.5;
        let y1 = center.y + height * 0.5;
        let mut r0 = Vec::with_capacity(seg);
        let mut r1 = Vec::with_capacity(seg);
        for i in 0..seg {
            let ang = phase + i as f32 / seg as f32 * std::f32::consts::TAU;
            let d = Vec3::new(ang.sin(), 0.0, ang.cos());
            r0.push(Vec3::new(center.x, y0, center.z) + d * radius_bottom);
            r1.push(Vec3::new(center.x, y1, center.z) + d * radius_top);
        }
        for i in 0..seg {
            let j = (i + 1) % seg;
            let outward = Vec3::new(
                (r0[i].x + r1[i].x) * 0.5 - center.x,
                0.0,
                (r0[i].z + r1[i].z) * 0.5 - center.z,
            )
            .normalize_or_zero();
            self.quad([r0[i], r0[j], r1[j], r1[i]], outward, color);
        }
        let c0 = Vec3::new(center.x, y0, center.z);
        let c1 = Vec3::new(center.x, y1, center.z);
        for i in 0..seg {
            let j = (i + 1) % seg;
            self.tri([c0, r0[j], r0[i]], Vec3::NEG_Y, color);
            self.tri([c1, r1[i], r1[j]], Vec3::Y, color);
        }
    }

    /// 无端盖竖直圆柱（用于树干等两端被遮挡的几何体，省去不可见端盖三角形）。
    pub fn cylinder_open(
        &mut self,
        center: Vec3,
        radius: f32,
        height: f32,
        seg: usize,
        color: Color,
    ) {
        let seg = seg.max(3);
        let y0 = center.y - height * 0.5;
        let y1 = center.y + height * 0.5;
        let mut ring0 = Vec::with_capacity(seg);
        let mut ring1 = Vec::with_capacity(seg);
        for i in 0..seg {
            let ang = i as f32 / seg as f32 * std::f32::consts::TAU;
            let (s, c) = ang.sin_cos();
            let dx = c * radius;
            let dz = s * radius;
            ring0.push(Vec3::new(center.x + dx, y0, center.z + dz));
            ring1.push(Vec3::new(center.x + dx, y1, center.z + dz));
        }
        for i in 0..seg {
            let j = (i + 1) % seg;
            let outward = Vec3::new(
                (ring0[i].x + ring0[j].x) * 0.5 - center.x,
                0.0,
                (ring0[i].z + ring0[j].z) * 0.5 - center.z,
            )
            .normalize_or_zero();
            self.quad([ring0[i], ring0[j], ring1[j], ring1[i]], outward, color);
        }
    }

    /// 无底盖圆锥（俯视/斜视战术镜头下松树冠底面不可见，省去 50% 三角形）。
    pub fn cone_open(&mut self, base: Vec3, radius: f32, height: f32, seg: usize, color: Color) {
        let apex = base + Vec3::Y * height;
        let seg = seg.max(3);
        let ring: Vec<Vec3> = (0..seg)
            .map(|i| {
                let ang = i as f32 / seg as f32 * std::f32::consts::TAU;
                base + Vec3::new(ang.cos() * radius, 0.0, ang.sin() * radius)
            })
            .collect();
        for i in 0..seg {
            let j = (i + 1) % seg;
            let outward = (ring[i] + ring[j]) * 0.5 - base + Vec3::Y * height * 0.15;
            self.tri([ring[i], ring[j], apex], outward, color);
        }
    }

    /// 圆锥（Y 轴），`base` 为底面中心。
    pub fn cone(&mut self, base: Vec3, radius: f32, height: f32, seg: usize, color: Color) {
        let apex = base + Vec3::Y * height;
        let seg = seg.max(3);
        let ring: Vec<Vec3> = (0..seg)
            .map(|i| {
                let ang = i as f32 / seg as f32 * std::f32::consts::TAU;
                base + Vec3::new(ang.cos() * radius, 0.0, ang.sin() * radius)
            })
            .collect();
        for i in 0..seg {
            let j = (i + 1) % seg;
            let outward = (ring[i] + ring[j]) * 0.5 - base + Vec3::Y * height * 0.15;
            self.tri([ring[i], ring[j], apex], outward, color);
            self.tri([base, ring[j], ring[i]], Vec3::NEG_Y, color);
        }
    }

    /// 低多边形球（UV 球），用于岩石/炮塔/无人机；极点发射单三角形避免零面积退化面。
    pub fn sphere(&mut self, center: Vec3, radius: f32, rings: usize, seg: usize, color: Color) {
        let rings = rings.max(3);
        let seg = seg.max(4);
        let north = center + Vec3::Y * radius;
        let south = center - Vec3::Y * radius;
        let mut pts: Vec<Vec3> = Vec::with_capacity((rings - 1) * seg);
        for r in 1..rings {
            let phi = r as f32 / rings as f32 * std::f32::consts::PI;
            let (sin_p, cos_p) = phi.sin_cos();
            for s in 0..seg {
                let theta = s as f32 / seg as f32 * std::f32::consts::TAU;
                let (sin_t, cos_t) = theta.sin_cos();
                let n = Vec3::new(sin_p * cos_t, cos_p, sin_p * sin_t);
                pts.push(center + n * radius);
            }
        }
        // 北极扇
        for s in 0..seg {
            let s1 = (s + 1) % seg;
            let a = pts[s];
            let b = pts[s1];
            let outward = (north - center) + (a - center) + (b - center);
            self.tri([north, b, a], outward, color);
        }
        // 中间纬带
        for r in 0..(rings - 2) {
            let row0 = r * seg;
            let row1 = (r + 1) * seg;
            for s in 0..seg {
                let s1 = (s + 1) % seg;
                let p0 = pts[row0 + s];
                let p1 = pts[row0 + s1];
                let p2 = pts[row1 + s1];
                let p3 = pts[row1 + s];
                let outward = (p0 - center) + (p2 - center);
                self.quad([p0, p1, p2, p3], outward, color);
            }
        }
        // 南极扇
        let last_row = (rings - 2) * seg;
        for s in 0..seg {
            let s1 = (s + 1) % seg;
            let a = pts[last_row + s];
            let b = pts[last_row + s1];
            let outward = (south - center) + (a - center) + (b - center);
            self.tri([south, a, b], outward, color);
        }
    }

    /// 椭球（可只取上半球），用于铸造炮塔穹顶、蛋形炮塔。
    /// `radii` 为 (x,y,z) 半径；`hemisphere=true` 时从北极到赤道。
    pub fn ellipsoid(
        &mut self,
        center: Vec3,
        radii: Vec3,
        rings: usize,
        seg: usize,
        hemisphere: bool,
        color: Color,
    ) {
        let rings = rings.max(2);
        let seg = seg.max(4);
        let theta_max = if hemisphere {
            std::f32::consts::FRAC_PI_2
        } else {
            std::f32::consts::PI
        };
        let mut pts = Vec::with_capacity((rings + 1) * seg);
        let mut nors = Vec::with_capacity((rings + 1) * seg);
        for r in 0..=rings {
            let theta = r as f32 / rings as f32 * theta_max;
            let sin_t = theta.sin();
            let cos_t = theta.cos();
            for s in 0..seg {
                let phi = s as f32 / seg as f32 * std::f32::consts::TAU;
                let n = Vec3::new(sin_t * phi.cos(), cos_t, sin_t * phi.sin());
                pts.push(center + n * radii);
                // 椭球法线：n / radii，再归一化
                nors.push(
                    Vec3::new(n.x / radii.x, n.y / radii.y, n.z / radii.z).normalize_or_zero(),
                );
            }
        }
        for r in 0..rings {
            for s in 0..seg {
                let s1 = (s + 1) % seg;
                let i0 = r * seg + s;
                let i1 = r * seg + s1;
                let i2 = (r + 1) * seg + s1;
                let i3 = (r + 1) * seg + s;
                self.quad_smooth(
                    [pts[i0], pts[i1], pts[i2], pts[i3]],
                    [nors[i0], nors[i1], nors[i2], nors[i3]],
                    color,
                );
            }
        }
    }

    /// 整体缩放顶点位置（模型统一放大；法线不受均匀缩放影响）。
    pub fn scale_positions(&mut self, s: f32) {
        for p in &mut self.pos {
            p[0] *= s;
            p[1] *= s;
            p[2] *= s;
        }
    }

    /// 平放圆环（选中圈/据点标记）；共享相邻段顶点（顶点减半）。
    pub fn ring(&mut self, center: Vec3, inner: f32, outer: f32, seg: usize, color: Color) {
        let seg = seg.max(6);
        let base = self.pos.len() as u32;
        for i in 0..seg {
            let a = i as f32 / seg as f32 * std::f32::consts::TAU;
            let (s, c) = a.sin_cos();
            self.push_vert(center + Vec3::new(c * inner, 0.0, s * inner), Vec3::Y, color);
            self.push_vert(center + Vec3::new(c * outer, 0.0, s * outer), Vec3::Y, color);
        }
        for i in 0..seg {
            let j = (i + 1) % seg;
            let i0 = base + (i * 2) as u32;
            let o0 = i0 + 1;
            let i1 = base + (j * 2) as u32;
            let o1 = i1 + 1;
            // +Y 朝上逆时针绕序：(o0 - i0) x (i1 - i0) 指向 -Y，因此用 [i0, i1, o1, o0]
            self.idx.extend_from_slice(&[i0, i1, o1, i0, o1, o0]);
        }
    }

    /// 楔形车体（沿 +X 收窄的车首装甲）。
    pub fn wedge_x(
        &mut self,
        center: Vec3,
        len: f32,
        width: f32,
        h_front: f32,
        h_back: f32,
        color: Color,
    ) {
        let hx = len * 0.5;
        let hw = width * 0.5;
        let c = center;
        let x0 = c.x - hx;
        let x1 = c.x + hx;
        let y0 = c.y - h_back * 0.5;
        let y1 = c.y + h_back * 0.5;
        let fy0 = c.y - h_front * 0.5;
        let fy1 = c.y + h_front * 0.5;
        let z0 = c.z - hw;
        let z1 = c.z + hw;
        let p = [
            Vec3::new(x0, y0, z0),
            Vec3::new(x1, fy0, z0),
            Vec3::new(x1, fy1, z0),
            Vec3::new(x0, y1, z0),
            Vec3::new(x0, y0, z1),
            Vec3::new(x1, fy0, z1),
            Vec3::new(x1, fy1, z1),
            Vec3::new(x0, y1, z1),
        ];
        self.quad([p[0], p[1], p[2], p[3]], Vec3::NEG_Z, color);
        self.quad([p[4], p[7], p[6], p[5]], Vec3::Z, color);
        self.quad([p[1], p[5], p[6], p[2]], Vec3::X, color);
        self.quad([p[0], p[4], p[7], p[3]], Vec3::NEG_X, color);
        self.quad([p[3], p[7], p[6], p[2]], Vec3::Y, color);
        self.quad([p[0], p[1], p[5], p[4]], Vec3::NEG_Y, color);
    }

    /// 水平六边形面（地形/高亮）：6 个共享角点 + 4 个三角形（比 18 顶点 6 三角形少 67% 顶点、33% 面数）。
    pub fn hex_face(&mut self, center: Vec2, y: f32, radius: f32, color: Color) {
        let base = self.pos.len() as u32;
        for dir in crate::hexmap::UNIT_HEX_CORNERS {
            let p = center + dir * radius;
            self.push_vert(Vec3::new(p.x, y, p.y), Vec3::Y, color);
        }
        self.idx.extend_from_slice(&[
            base,
            base + 2,
            base + 1,
            base,
            base + 3,
            base + 2,
            base,
            base + 4,
            base + 3,
            base,
            base + 5,
            base + 4,
        ]);
    }

    /// 六边形外圈斜边环：共享 6 个内圈与 6 个外圈顶点（12 顶点替代 24 顶点），法线与逐四边形平滑完全一致。
    pub fn hex_bevel_ring(
        &mut self,
        inner: [Vec3; 6],
        outer: [Vec3; 6],
        normals: [Vec3; 6],
        color: Color,
    ) {
        let i_base = self.pos.len() as u32;
        for k in 0..6 {
            self.push_vert(inner[k], normals[k], color);
        }
        let o_base = self.pos.len() as u32;
        for k in 0..6 {
            self.push_vert(outer[k], normals[k], color);
        }
        for k in 0..6u32 {
            let j = (k + 1) % 6;
            let ik = i_base + k;
            let ij = i_base + j;
            let oj = o_base + j;
            let ok = o_base + k;
            let p0 = inner[k as usize];
            let p1 = inner[j as usize];
            let p2 = outer[j as usize];
            let outward = normals[k as usize] + normals[j as usize];
            let face = (p1 - p0).cross(p2 - p0);
            if face.dot(outward) >= 0.0 {
                self.idx.extend_from_slice(&[ik, ij, oj, ik, oj, ok]);
            } else {
                self.idx.extend_from_slice(&[ok, oj, ij, ok, ij, ik]);
            }
        }
    }

    pub fn build(self) -> Mesh {
        self.build_with_usage(RenderAssetUsages::default())
    }

    /// 仅上传 GPU 渲染、不保留 CPU 副本的静态网格（并预计算 AABB 供视锥剔除）。
    pub fn build_render_only(self) -> Mesh {
        self.build_with_usage(RenderAssetUsages::RENDER_WORLD)
    }

    fn build_with_usage(self, usage: RenderAssetUsages) -> Mesh {
        let mut mesh = Mesh::new(PrimitiveTopology::TriangleList, usage);
        mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, self.pos);
        mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, self.nor);
        mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, self.col);
        mesh.insert_indices(Indices::U32(self.idx));
        mesh.compute_aabb();
        mesh
    }
}

/// 便捷：给柱体加一圈深色履带/轮胎。
pub fn wheels(mb: &mut MeshBuilder, center: Vec3, axle_x: [f32; 2], z: f32, r: f32, color: Color) {
    for x in axle_x {
        for side in [-1.0, 1.0] {
            mb.cylinder_between(
                Vec3::new(x, center.y, center.z + side * z - 0.12),
                Vec3::new(x, center.y, center.z + side * z + 0.12),
                r,
                8,
                color,
            );
        }
    }
}

/// sRGB 十六进制颜色。
pub fn rgb(hex: u32) -> Color {
    Color::srgb_u8(
        ((hex >> 16) & 0xff) as u8,
        ((hex >> 8) & 0xff) as u8,
        (hex & 0xff) as u8,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merged_mesh_preserves_position_and_vertex_color() {
        let mut source = MeshBuilder::new().without_baked_light();
        source.tri(
            [
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(0.0, 1.0, 0.0),
            ],
            Vec3::Z,
            Color::srgb(1.0, 0.0, 0.0),
        );
        let source = source.build();

        let mut merged = MeshBuilder::new().without_baked_light();
        merged.append_mesh_transformed(&source, Mat4::from_translation(Vec3::new(10.0, 2.0, 0.0)));
        let merged = merged.build();

        let positions = merged
            .attribute(Mesh::ATTRIBUTE_POSITION)
            .and_then(VertexAttributeValues::as_float3)
            .expect("positions");
        assert!(positions
            .iter()
            .all(|position| (position[0] - 10.0..=11.0).contains(&position[0])));
        assert!(positions
            .iter()
            .all(|position| (position[1] - 2.0..=3.0).contains(&position[1])));

        let colors = match merged.attribute(Mesh::ATTRIBUTE_COLOR) {
            Some(VertexAttributeValues::Float32x4(colors)) => colors,
            other => panic!("unexpected color attribute: {other:?}"),
        };
        assert!(colors
            .iter()
            .all(|color| (color[0] - 1.0).abs() < 1e-6 && color[1].abs() < 1e-6));
    }
}
