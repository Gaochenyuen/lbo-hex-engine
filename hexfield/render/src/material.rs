//! Repeating mipmapped textures, texture-array PBR extension, and indexed triangle batches for authored surfaces.
use bevy::asset::{weak_handle, RenderAssetUsages};
use bevy::image::{ImageAddressMode, ImageSampler, ImageSamplerDescriptor};
use bevy::pbr::{ExtendedMaterial, MaterialExtension, MaterialPipeline, MaterialPipelineKey};
use bevy::prelude::*;
use bevy::render::mesh::{Indices, MeshAabb, MeshVertexBufferLayoutRef, PrimitiveTopology};
use bevy::render::render_resource::{
    AsBindGroup, CompareFunction, Extent3d, RenderPipelineDescriptor, ShaderRef,
    SpecializedMeshPipelineError, TextureDescriptor, TextureDimension, TextureFormat,
    TextureUsages, TextureViewDescriptor, TextureViewDimension,
};
use std::path::PathBuf;

/// 内置建筑纹理数组片段着色器句柄（由 WorldPlugin 注册）。
pub const BUILDING_ARRAY_SHADER_HANDLE: Handle<Shader> =
    weak_handle!("7c4b3c2a-9e81-4d52-a103-6f8b2d4e1a90");

/// 内置程序化昼夜天空穹顶着色器句柄（由 WorldPlugin 注册）。
pub const SKY_SHADER_HANDLE: Handle<Shader> =
    weak_handle!("3f91a2c4-5b7e-4810-9c44-8d2e7a1b6f35");

/// 内置黑夜轻量月光着色器句柄（由 WorldPlugin 注册）。
pub const NIGHT_LIT_SHADER_HANDLE: Handle<Shader> =
    weak_handle!("9a2e4f18-6c3b-4d72-b851-3e7f1c9a2d40");

/// 轻量黑夜月光材质：用于无实时阴影的黑夜地表、水面与兵模，以约 1/6 的片元指令替代 Bevy 通用 PBR，
/// 大幅降低受限核显与限热笔记本在黑夜场景的 GPU 功耗与帧时间。
#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
#[bind_group_data(NightLitKey)]
pub struct NightLitMaterial {
    /// 线性空间基础色（与顶点色相乘）。
    #[uniform(0)]
    pub base_color: Vec4,
    /// `rgb` = 显示线性空间暗部保底自发光，`w` = 单位掠射轮廓光强度。
    #[uniform(1)]
    pub emissive_rim: Vec4,
    /// `x` = 高光强度，`y` = 高光指数，`z` = 金属度，`w` = 保留。
    #[uniform(2)]
    pub spec_params: Vec4,
    /// 是否开启背面剔除（优化档兵模/地表/水面为 true，原版双面兵模为 false）。
    pub cull_back: bool,
}

#[derive(Eq, PartialEq, Hash, Clone, Copy)]
pub struct NightLitKey {
    cull_back: bool,
}

impl From<&NightLitMaterial> for NightLitKey {
    fn from(m: &NightLitMaterial) -> Self {
        Self {
            cull_back: m.cull_back,
        }
    }
}

impl NightLitMaterial {
    #[inline]
    fn linear_rgb(c: Color) -> Vec4 {
        let l = c.to_linear();
        Vec4::new(l.red, l.green, l.blue, l.alpha)
    }

    /// 黑夜哑光地表（草地、坡面、道路、森林与岩石）。
    pub fn terrain() -> Self {
        Self {
            base_color: Self::linear_rgb(Color::srgb(0.74, 0.84, 1.0)),
            emissive_rim: Vec4::new(0.008, 0.013, 0.025, 0.0),
            spec_params: Vec4::new(0.03, 12.0, 0.0, 0.0),
            cull_back: true,
        }
    }

    /// 黑夜水面（低饱和钢蓝 + 月光反射高光）。
    pub fn water() -> Self {
        Self {
            base_color: Self::linear_rgb(Color::srgb(0.46, 0.56, 0.68)),
            emissive_rim: Vec4::new(0.003, 0.007, 0.013, 0.0),
            spec_params: Vec4::new(0.36, 44.0, 0.14, 0.0),
            cull_back: true,
        }
    }

    /// 黑夜单位（金属高光 + 掠射冷月轮廓光，确保暗地表上车体与步兵清晰易辨）。
    pub fn unit(cull_back: bool) -> Self {
        Self {
            base_color: Self::linear_rgb(Color::srgb(0.96, 1.0, 1.08)),
            emissive_rim: Vec4::new(0.022, 0.032, 0.050, 0.45),
            spec_params: Vec4::new(0.48, 24.0, 0.22, 0.0),
            cull_back,
        }
    }
}

impl Material for NightLitMaterial {
    fn fragment_shader() -> ShaderRef {
        NIGHT_LIT_SHADER_HANDLE.into()
    }

    fn specialize(
        _pipeline: &MaterialPipeline<Self>,
        descriptor: &mut RenderPipelineDescriptor,
        _layout: &MeshVertexBufferLayoutRef,
        key: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        descriptor.primitive.cull_mode = if key.bind_group_data.cull_back {
            Some(bevy::render::render_resource::Face::Back)
        } else {
            None
        };
        Ok(())
    }
}

/// 程序化天空材质：单三角形反向 Z 远平面穹顶，含大气散射、太阳/月亮、双层动态白云与夜间繁星。
///
/// 性能设计（面向受限核显与限热笔记本）：
/// 1. 启动时一次性烘焙 `256×256` 无缝平铺 4 通道噪声纹理（含完整 mipmap），片元中用 4 次硬件采样
///    替代 23 阶过程噪声，ALU 开销降低约 15~20×；
/// 2. 放入 `Transparent3d` 队列且实体置于极远距离、关闭颜色混合并设 `depth_compare = Equal`，
///    确保严格在全部不透明地表/建筑/兵模之后、半透明烟幕之前绘制，前景覆盖像素 100% 由 Early-Z 剔除；
/// 3. 动画直接由 GPU `globals.time` 驱动，零逐帧 CPU 更新。
#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
pub struct SkyMaterial {
    /// `(night, cloud_cover, star_strength, time_scale)`
    #[uniform(0)]
    pub params: Vec4,
    /// `xyz` = 太阳/月亮单位方向，`w` = 角半径（弧度）
    #[uniform(1)]
    pub celestial_dir: Vec4,
    /// 天顶线性颜色（rgb）
    #[uniform(2)]
    pub zenith_color: Vec4,
    /// 地平线线性颜色（rgb）
    #[uniform(3)]
    pub horizon_color: Vec4,
    /// 地平线以下衔接底色（rgb）
    #[uniform(4)]
    pub nadir_color: Vec4,
    /// 无缝平铺 4 通道云噪声纹理（R=积云 FBM、G=团簇包络、B/A=域扭曲 XY）。
    #[texture(5)]
    #[sampler(6)]
    pub noise_tex: Handle<Image>,
}

impl SkyMaterial {
    /// 白天晴朗微云天空：晴空蔚蓝天顶、阳光柔和地平雾、暖金太阳与双层立体积云/卷云。
    pub fn day(noise_tex: Handle<Image>) -> Self {
        let sun = Vec3::new(0.42, 0.16, -0.893).normalize();
        Self {
            params: Vec4::new(0.0, 1.05, 0.0, 1.0),
            celestial_dir: Vec4::new(sun.x, sun.y, sun.z, 0.025),
            zenith_color: Vec4::new(0.016, 0.145, 0.600, 1.0),
            horizon_color: Vec4::new(0.420, 0.650, 0.880, 1.0),
            nadir_color: Vec4::new(0.065, 0.115, 0.175, 1.0),
            noise_tex,
        }
    }

    /// 黑夜月明疏云星空：深靛夜空、带月海纹理的明亮圆月与冷银月晕、闪烁繁星与月光透云。
    pub fn night(noise_tex: Handle<Image>) -> Self {
        let moon = Vec3::new(-0.38, 0.165, -0.910).normalize();
        Self {
            params: Vec4::new(1.0, 0.85, 1.0, 1.0),
            celestial_dir: Vec4::new(moon.x, moon.y, moon.z, 0.032),
            zenith_color: Vec4::new(0.0016, 0.0034, 0.0110, 1.0),
            horizon_color: Vec4::new(0.0110, 0.0240, 0.0580, 1.0),
            nadir_color: Vec4::new(0.0022, 0.0044, 0.0105, 1.0),
            noise_tex,
        }
    }
}

impl Material for SkyMaterial {
    fn vertex_shader() -> ShaderRef {
        SKY_SHADER_HANDLE.into()
    }

    fn fragment_shader() -> ShaderRef {
        SKY_SHADER_HANDLE.into()
    }

    fn alpha_mode(&self) -> AlphaMode {
        // 放入 Transparent3d 阶段（在全部 Opaque3d 之后渲染），让 Early-Z 100% 剔除被地表/建筑/兵模遮挡的像素。
        AlphaMode::Blend
    }

    fn specialize(
        _pipeline: &MaterialPipeline<Self>,
        descriptor: &mut RenderPipelineDescriptor,
        _layout: &MeshVertexBufferLayoutRef,
        _key: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        descriptor.primitive.cull_mode = None;
        if let Some(ds) = descriptor.depth_stencil.as_mut() {
            ds.depth_write_enabled = false;
            ds.depth_compare = CompareFunction::Equal;
        }
        // 直接不透明覆写空背景像素，免去无意义的读取-混合带宽开销。
        if let Some(frag) = descriptor.fragment.as_mut() {
            for target in frag.targets.iter_mut().flatten() {
                target.blend = None;
            }
        }
        Ok(())
    }
}

/// 烘焙一张 `256×256` 无缝平铺 RGBA8 线性噪声纹理（带完整 mipmap），供 `sky.wgsl` 硬件采样。
pub fn sky_noise_texture() -> Image {
    const SIZE: usize = 256;
    #[inline]
    fn pcg(v: u32) -> u32 {
        let state = v.wrapping_mul(747_796_405).wrapping_add(2_891_336_453);
        let word = ((state >> ((state >> 28).wrapping_add(4))) ^ state).wrapping_mul(277_803_737);
        (word >> 22) ^ word
    }
    #[inline]
    fn hash_tile(ix: i32, iy: i32, period: i32, seed: u32) -> f32 {
        let wx = ix.rem_euclid(period) as u32;
        let wy = iy.rem_euclid(period) as u32;
        let h = pcg(wx ^ pcg(wy.wrapping_add(seed.wrapping_mul(0x9e37_79b9))));
        (h & 0x00ff_ffff) as f32 * (1.0 / 16_777_216.0)
    }
    #[inline]
    fn tile_noise(u: f32, v: f32, period: i32, seed: u32) -> f32 {
        let x = u * period as f32;
        let y = v * period as f32;
        let ix = x.floor() as i32;
        let iy = y.floor() as i32;
        let fx = x - ix as f32;
        let fy = y - iy as f32;
        let ux = fx * fx * fx * (fx * (fx * 6.0 - 15.0) + 10.0);
        let uy = fy * fy * fy * (fy * (fy * 6.0 - 15.0) + 10.0);
        let a = hash_tile(ix, iy, period, seed);
        let b = hash_tile(ix + 1, iy, period, seed);
        let c = hash_tile(ix, iy + 1, period, seed);
        let d = hash_tile(ix + 1, iy + 1, period, seed);
        let ab = a + (b - a) * ux;
        let cd = c + (d - c) * ux;
        ab + (cd - ab) * uy
    }
    fn tile_fbm(u: f32, v: f32, base_period: i32, octaves: u32, seed: u32) -> f32 {
        let mut sum = 0.0f32;
        let mut norm = 0.0f32;
        let mut amp = 0.5f32;
        let mut p = base_period;
        for o in 0..octaves {
            sum += amp * tile_noise(u, v, p, seed.wrapping_add(o * 17));
            norm += amp;
            amp *= 0.5;
            p *= 2;
        }
        (sum / norm).clamp(0.0, 1.0)
    }

    let mut base = vec![0u8; SIZE * SIZE * 4];
    for y in 0..SIZE {
        let v = (y as f32 + 0.5) / SIZE as f32;
        for x in 0..SIZE {
            let u = (x as f32 + 0.5) / SIZE as f32;
            let r = tile_fbm(u, v, 6, 5, 11);
            let g = tile_fbm(u, v, 3, 3, 29);
            let b = tile_fbm(u, v, 4, 3, 53);
            let a = tile_fbm(u, v, 4, 3, 97);
            let idx = (y * SIZE + x) * 4;
            base[idx] = (r * 255.0).round() as u8;
            base[idx + 1] = (g * 255.0).round() as u8;
            base[idx + 2] = (b * 255.0).round() as u8;
            base[idx + 3] = (a * 255.0).round() as u8;
        }
    }

    // 逐级 2×2 盒滤波生成完整 mipmap 链，地平线远景采样零闪烁、硬件三线性过滤。
    let mut data = Vec::with_capacity(SIZE * SIZE * 4 * 4 / 3 + 64);
    data.extend_from_slice(&base);
    let mut mip_count = 1u32;
    let mut cur = base;
    let mut dim = SIZE;
    while dim > 1 {
        let next_dim = dim / 2;
        let mut next = vec![0u8; next_dim * next_dim * 4];
        for ny in 0..next_dim {
            for nx in 0..next_dim {
                let mut acc = [0u32; 4];
                for dy in 0..2 {
                    for dx in 0..2 {
                        let si = ((ny * 2 + dy) * dim + (nx * 2 + dx)) * 4;
                        for c in 0..4 {
                            acc[c] += cur[si + c] as u32;
                        }
                    }
                }
                let di = (ny * next_dim + nx) * 4;
                for c in 0..4 {
                    next[di + c] = ((acc[c] + 2) / 4) as u8;
                }
            }
        }
        data.extend_from_slice(&next);
        cur = next;
        dim = next_dim;
        mip_count += 1;
    }

    let img = Image {
        data: Some(data),
        texture_descriptor: TextureDescriptor {
            label: Some("sky_cloud_noise"),
            size: Extent3d {
                width: SIZE as u32,
                height: SIZE as u32,
                depth_or_array_layers: 1,
            },
            mip_level_count: mip_count,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: TextureFormat::Rgba8Unorm,
            usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
            view_formats: &[],
        },
        sampler: ImageSampler::Descriptor(ImageSamplerDescriptor {
            address_mode_u: ImageAddressMode::Repeat,
            address_mode_v: ImageAddressMode::Repeat,
            ..ImageSamplerDescriptor::linear()
        }),
        texture_view_descriptor: None,
        asset_usage: RenderAssetUsages::default(),
    };
    img
}

/// 供 `SkyMaterial` 使用的 3 顶点全屏单三角形占位网格。
pub fn sky_dome_mesh() -> Mesh {
    let mut mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    );
    mesh.insert_attribute(
        Mesh::ATTRIBUTE_POSITION,
        vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
    );
    mesh.insert_indices(Indices::U32(vec![0, 1, 2]));
    mesh
}

/// 建筑 PBR 纹理数组扩展材质：把全部建筑类型 × 墙/顶变体合入单张 `Texture2dArray`，
/// 顶点通过 `UV_1.x` 指定纹理层号，使每个空间区块的建筑仅需 1 次绘制调用。
/// `night_params = (night_enabled, window_glow, moon_grade, 0.0)`；白天全零，完全沿用原渲染规则。
#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
pub struct BuildingArrayExt {
    #[texture(100, dimension = "2d_array")]
    #[sampler(101)]
    pub textures: Handle<Image>,
    #[uniform(102)]
    pub night_params: Vec4,
}

impl MaterialExtension for BuildingArrayExt {
    fn fragment_shader() -> ShaderRef {
        BUILDING_ARRAY_SHADER_HANDLE.into()
    }
}

pub type BuildingArrayMaterial = ExtendedMaterial<StandardMaterial, BuildingArrayExt>;

// 为远景生成逐级缩小的纹理，防止瓦片和窗框在缩放、平移时闪烁。
pub fn repeating_texture(path: &std::path::Path) -> Image {
    let mut level = image::open(path)
        .unwrap_or_else(|e| panic!("{}: {e}", path.display()))
        .into_rgba8();
    let mut image = Image::from_dynamic(level.clone().into(), true, RenderAssetUsages::default());
    let data = image.data.as_mut().expect("RGBA 像素");
    while level.width() > 1 || level.height() > 1 {
        level = image::imageops::thumbnail(
            &level,
            (level.width() / 2).max(1),
            (level.height() / 2).max(1),
        );
        data.extend_from_slice(level.as_raw());
        image.texture_descriptor.mip_level_count += 1;
    }
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::Repeat,
        address_mode_v: ImageAddressMode::Repeat,
        ..ImageSamplerDescriptor::linear()
    });
    image
}

/// 将多张建筑重复纹理统一重采样到相同 2 的幂尺寸（默认 512×256）并构建带完整 mipmap 的 `D2Array`。
///
/// Bevy/wgpu 的 `TextureDataOrder::LayerMajor` 要求按「逐层、层内逐 mip」顺序紧密存放字节。
pub fn repeating_texture_array(paths: &[PathBuf]) -> Image {
    const TARGET_W: u32 = 512;
    const TARGET_H: u32 = 256;
    let layers = paths.len().max(1) as u32;

    // 计算 mip 级数（从 512×256 一直缩到 1×1）。
    let mut mip_count = 1u32;
    let (mut mw, mut mh) = (TARGET_W, TARGET_H);
    while mw > 1 || mh > 1 {
        mw = (mw / 2).max(1);
        mh = (mh / 2).max(1);
        mip_count += 1;
    }

    // 预估算总字节数（每层约 1.34× base 大小）。
    let mut data = Vec::with_capacity((TARGET_W * TARGET_H * 4 * layers * 4) as usize / 3 + 4096);

    if paths.is_empty() {
        // 兜底单层灰白图（防止空 style.json 崩溃）。
        let mut w = TARGET_W;
        let mut h = TARGET_H;
        for _ in 0..mip_count {
            data.extend(std::iter::repeat_n(200u8, (w * h * 4) as usize));
            w = (w / 2).max(1);
            h = (h / 2).max(1);
        }
    } else {
        for path in paths {
            let src = image::open(path)
                .unwrap_or_else(|e| panic!("{}: {e}", path.display()))
                .into_rgba8();
            let mut level = if src.width() == TARGET_W && src.height() == TARGET_H {
                src
            } else {
                image::imageops::resize(
                    &src,
                    TARGET_W,
                    TARGET_H,
                    image::imageops::FilterType::Triangle,
                )
            };
            data.extend_from_slice(level.as_raw());
            while level.width() > 1 || level.height() > 1 {
                level = image::imageops::thumbnail(
                    &level,
                    (level.width() / 2).max(1),
                    (level.height() / 2).max(1),
                );
                data.extend_from_slice(level.as_raw());
            }
        }
    }

    let img = Image {
        data: Some(data),
        texture_descriptor: TextureDescriptor {
            label: Some("building_texture_array"),
            size: Extent3d {
                width: TARGET_W,
                height: TARGET_H,
                depth_or_array_layers: layers,
            },
            mip_level_count: mip_count,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: TextureFormat::Rgba8UnormSrgb,
            usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
            view_formats: &[],
        },
        sampler: ImageSampler::Descriptor(ImageSamplerDescriptor {
            address_mode_u: ImageAddressMode::Repeat,
            address_mode_v: ImageAddressMode::Repeat,
            ..ImageSamplerDescriptor::linear()
        }),
        texture_view_descriptor: Some(TextureViewDescriptor {
            dimension: Some(TextureViewDimension::D2Array),
            array_layer_count: Some(layers),
            ..default()
        }),
        asset_usage: RenderAssetUsages::RENDER_WORLD,
        ..default()
    };
    img
}

#[derive(Default)]
pub struct Surface {
    pub positions: Vec<Vec3>,
    pub normals: Vec<Vec3>,
    pub uvs: Vec<Vec2>,
}

impl Surface {
    pub fn triangle(&mut self, points: [Vec3; 3], uvs: [Vec2; 3]) {
        let normal = (points[1] - points[0])
            .cross(points[2] - points[0])
            .normalize_or_zero();
        self.positions.extend(points);
        self.normals.extend([normal; 3]);
        self.uvs.extend(uvs);
    }

    pub fn mesh(self) -> Mesh {
        let mesh = Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::default(),
        )
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, self.positions)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, self.normals)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, self.uvs);
        mesh
    }
}

/// 索引化多层建筑网格构造器（每个顶点附带 `UV_1 = [layer, 0.0]`），用于单次绘制整块建筑区。
#[derive(Default)]
pub struct LayeredSurface {
    positions: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    uvs: Vec<[f32; 2]>,
    layers: Vec<[f32; 2]>,
    indices: Vec<u32>,
}

impl LayeredSurface {
    pub fn is_empty(&self) -> bool {
        self.indices.is_empty()
    }

    /// 六边形屋顶：6 个共享角点 + 4 个三角形（比 18 顶点 6 三角形少 67% 顶点、33% 面数）。
    pub fn hex_roof(&mut self, corners: [Vec2; 6], y: f32, layer: u32) {
        let base = self.positions.len() as u32;
        let l = [layer as f32, 0.0];
        let n = [0.0, 1.0, 0.0];
        for p in corners {
            self.positions.push([p.x, y, p.y]);
            self.normals.push(n);
            self.uvs.push([p.x / 12.0, p.y / 6.0]);
            self.layers.push(l);
        }
        // 与旧 [center, b, a] (+Y 法线) 相同绕序
        self.indices.extend_from_slice(&[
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

    /// 建筑外墙四边形：4 个共享顶点 + 2 个三角形（比 6 顶点少 33% 顶点）。
    pub fn wall_quad(&mut self, pts: [Vec3; 4], uvs: [Vec2; 4], layer: u32) {
        // pts = [lo_a, hi_a, hi_b, lo_b]
        let normal = (pts[1] - pts[0])
            .cross(pts[2] - pts[0])
            .normalize_or_zero()
            .to_array();
        let base = self.positions.len() as u32;
        let l = [layer as f32, 0.0];
        for i in 0..4 {
            self.positions.push(pts[i].to_array());
            self.normals.push(normal);
            self.uvs.push(uvs[i].to_array());
            self.layers.push(l);
        }
        self.indices.extend_from_slice(&[
            base,
            base + 1,
            base + 2,
            base,
            base + 2,
            base + 3,
        ]);
    }

    pub fn build_render_only(self) -> Mesh {
        let mut mesh = Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::RENDER_WORLD,
        );
        mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, self.positions);
        mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, self.normals);
        mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, self.uvs);
        mesh.insert_attribute(Mesh::ATTRIBUTE_UV_1, self.layers);
        mesh.insert_indices(Indices::U32(self.indices));
        mesh.compute_aabb();
        mesh
    }
}
