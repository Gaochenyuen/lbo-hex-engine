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

/// 程序化天空材质：单三角形反向 Z 远平面穹顶，含大气散射、太阳/月亮、双层动态白云与夜间繁星。
/// 零 CPU 逐帧更新（动画直接由 GPU `globals.time` 驱动），被前景遮挡像素由 Early-Z 剔除。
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
}

impl SkyMaterial {
    /// 白天晴朗微云天空：晴空蔚蓝天顶、阳光柔和地平雾、暖金太阳与双层立体积云/卷云。
    pub fn day() -> Self {
        let sun = Vec3::new(0.42, 0.16, -0.893).normalize();
        Self {
            params: Vec4::new(0.0, 1.05, 0.0, 1.0),
            celestial_dir: Vec4::new(sun.x, sun.y, sun.z, 0.025),
            zenith_color: Vec4::new(0.016, 0.145, 0.600, 1.0),
            horizon_color: Vec4::new(0.420, 0.650, 0.880, 1.0),
            nadir_color: Vec4::new(0.065, 0.115, 0.175, 1.0),
        }
    }

    /// 黑夜月明疏云星空：深靛夜空、带月海纹理的明亮圆月与冷银月晕、闪烁繁星与月光透云。
    pub fn night() -> Self {
        let moon = Vec3::new(-0.38, 0.165, -0.910).normalize();
        Self {
            params: Vec4::new(1.0, 0.85, 1.0, 1.0),
            celestial_dir: Vec4::new(moon.x, moon.y, moon.z, 0.032),
            zenith_color: Vec4::new(0.0016, 0.0034, 0.0110, 1.0),
            horizon_color: Vec4::new(0.0110, 0.0240, 0.0580, 1.0),
            nadir_color: Vec4::new(0.0022, 0.0044, 0.0105, 1.0),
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

    fn specialize(
        _pipeline: &MaterialPipeline<Self>,
        descriptor: &mut RenderPipelineDescriptor,
        _layout: &MeshVertexBufferLayoutRef,
        _key: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        descriptor.primitive.cull_mode = None;
        if let Some(ds) = descriptor.depth_stencil.as_mut() {
            ds.depth_write_enabled = false;
            ds.depth_compare = CompareFunction::GreaterEqual;
        }
        Ok(())
    }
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

    let mut img = Image {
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
    let _ = &mut img;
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
