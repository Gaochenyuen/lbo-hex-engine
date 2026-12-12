//! 共享材质与程序化道具网格（树、岩石、楼房、旗帜、选中环）。
//!
//! 材质只创建一次，所有实体复用；新增装饰物时在这里加一个网格字段即可。

use super::mesh_kit::{rgb, MeshBuilder};
use bevy::prelude::*;
use bevy::render::render_resource::Face;

#[derive(Resource)]
pub struct WorldAssets {
    pub(super) terrain_palette: super::buildings::art::TerrainPalette,
    /// 内容包自定义地块定义（`assets/terrain.json`，可缺省）。
    pub terrain_defs: std::collections::BTreeMap<String, super::terrain_style::TerrainDef>,
    /// 顶点色 unlit 材质（白天单位、树石建筑；明暗已烘焙进顶点色）。
    pub vertex_material: Handle<StandardMaterial>,
    /// 单位专用顶点色材质（白天）：载具/旋翼都是封闭网格，开启背面剔除可省掉
    /// 约一半的光栅化/片元工作；树、旗帜等薄片仍用双面材质。
    pub unit_material: Handle<StandardMaterial>,
    /// 黑夜专属双面单位 PBR 材质（高模/低模档）：响应冷月光与背光轮廓光，金属高光清晰。
    pub vertex_material_night: Handle<StandardMaterial>,
    /// 黑夜专属背面剔除单位 PBR 材质（优化档）：响应冷月光与背光轮廓光。
    pub unit_material_night: Handle<StandardMaterial>,
    /// 地形材质（白天，烘焙光照 unlit）。
    pub terrain_material: Handle<StandardMaterial>,
    /// 黑夜专属地形 PBR 材质：响应月光方向与天光环境光，压暗底色同时保留地貌色相与起伏层次。
    pub terrain_material_night: Handle<StandardMaterial>,
    pub water_material: Handle<StandardMaterial>,
    /// 黑夜专属水体 PBR 材质：深蓝夜色 + 较低粗糙度，月光下呈现微弱水面反光。
    pub water_material_night: Handle<StandardMaterial>,
    pub bridge_material: Handle<StandardMaterial>,
    pub grid_material: Handle<StandardMaterial>,
    /// 黑夜专属六角网格材质：淡冷蓝半透明，在暗地表上清晰且不刺眼。
    pub grid_material_night: Handle<StandardMaterial>,
    pub base_material: Handle<StandardMaterial>,
    pub metal_material: Handle<StandardMaterial>,

    pub overlay_green: Handle<StandardMaterial>,
    pub overlay_red: Handle<StandardMaterial>,
    pub overlay_gray: Handle<StandardMaterial>,
    pub overlay_gold: Handle<StandardMaterial>,
    pub overlay_cyan: Handle<StandardMaterial>,
    pub overlay_deploy: Handle<StandardMaterial>,
    pub overlay_fog: Handle<StandardMaterial>,
    pub overlay_sight: Handle<StandardMaterial>,
    /// 战术支援目标选择：整张地图的淡色底。
    pub overlay_support: Handle<StandardMaterial>,
    /// 战术支援：悬停格的火力覆盖预览与已呼叫、待抵达的落点。
    pub overlay_support_blast: Handle<StandardMaterial>,
    /// 待抵达支援落点中心的脉冲环。
    pub ring_support: Handle<StandardMaterial>,
    /// 战术支援目标选择：够得着悬停落点的敌方防空武器所在的格（红色警示）。
    pub overlay_support_aa: Handle<StandardMaterial>,

    pub ring_white: Handle<StandardMaterial>,
    pub ring_gold: Handle<StandardMaterial>,
    pub selection_ring: Handle<StandardMaterial>,
    /// 直升机旋翼盘（半透明）。
    pub rotor_disc: Handle<StandardMaterial>,

    /// 按 side 索引的旗帜材质（深色 + 少量自发光）。
    pub flags: Vec<Handle<StandardMaterial>>,
    /// 关键据点/大本营地面标记的阵营色（与兵牌阵营色一致）。
    pub objectives: Vec<Handle<StandardMaterial>>,

    pub tracer: Handle<StandardMaterial>,
    pub shell: Handle<StandardMaterial>,
    pub explosion: Handle<StandardMaterial>,
    pub flash: Handle<StandardMaterial>,
    pub smoke: Handle<StandardMaterial>,
    /// 战场烟幕格的持续性烟团：比爆烟更灰、更通透。
    pub smoke_field: Handle<StandardMaterial>,
    pub wreck: Handle<StandardMaterial>,
    pub marker: Handle<StandardMaterial>,

    pub tree_pine: Handle<Mesh>,
    pub tree_broad: Handle<Mesh>,
    pub rock: Handle<Mesh>,
    /// 所有建筑共用一张纹理数组扩展材质（白天，每个空间区块仅需 1 次绘制调用）。
    pub building_array_material: Handle<crate::material::BuildingArrayMaterial>,
    /// 白天无阴影快速解析光照建筑材质（跳过通用 PBR，大幅降低城市场景 GPU 开销）。
    pub building_array_material_fast: Handle<crate::material::BuildingArrayMaterial>,
    /// 黑夜专属建筑纹理数组 PBR 材质（冷月光色调 + 外墙稀疏暖色窗灯自发光）。
    pub building_array_material_night: Handle<crate::material::BuildingArrayMaterial>,
    /// 黑夜无阴影快速解析光照建筑材质（冷月光 + 暖色窗灯，跳过通用 PBR）。
    pub building_array_material_night_fast: Handle<crate::material::BuildingArrayMaterial>,
    /// 建筑类型键 → 4 个变体（wall_a, wall_b, roof_a, roof_b）在纹理数组中的层索引。
    pub building_layers: std::collections::BTreeMap<String, [u32; 4]>,
    pub flag_pole: Handle<Mesh>,
    pub flag_cloth: Handle<Mesh>,
    /// 大本营：三个同心圆环（0.9 / 1.1 / 1.3 倍六边形边长）。
    pub hq_rings: Handle<Mesh>,
    /// 关键据点：加粗的六边形轮廓。
    pub keypoint_outline: Handle<Mesh>,
    pub marker_ring: Handle<Mesh>,
    pub selection_ring_mesh: Handle<Mesh>,
    pub tracer_mesh: Handle<Mesh>,
    pub shell_mesh: Handle<Mesh>,
    pub bomb_mesh: Handle<Mesh>,
    pub explosion_mesh: Handle<Mesh>,
    pub smoke_mesh: Handle<Mesh>,
    pub ring_mesh: Handle<Mesh>,
    pub hover_hex_mesh: Handle<Mesh>,
    pub rotor_mesh: Handle<Mesh>,
    /// 无限远程序化天空穹顶单三角形占位网格与昼/夜材质。
    pub sky_mesh: Handle<Mesh>,
    pub sky_material_day: Handle<crate::material::SkyMaterial>,
    pub sky_material_night: Handle<crate::material::SkyMaterial>,
    /// 轻量黑夜月光材质（无实时阴影时用于水面与单位，替代高开销通用 PBR）。
    pub water_night_fast: Handle<crate::material::NightLitMaterial>,
    pub unit_night_fast: Handle<crate::material::NightLitMaterial>,
    pub vertex_night_fast: Handle<crate::material::NightLitMaterial>,
}

/// 带浅色弹身与十字尾翼的投弹模型，长轴沿局部 +X。
fn build_guided_bomb() -> Mesh {
    use super::mesh_kit::{rgb, MeshBuilder};
    let mut mesh = MeshBuilder::new();
    mesh.ellipsoid(
        Vec3::ZERO,
        Vec3::new(2.8, 0.66, 0.66),
        8,
        12,
        false,
        rgb(0xc7b899),
    );
    for i in 0..4 {
        let radial = Quat::from_rotation_x(i as f32 * std::f32::consts::FRAC_PI_2) * Vec3::Y;
        let fin = [
            Vec3::NEG_X * 0.8 + radial * 0.3,
            Vec3::NEG_X * 2.7 + radial * 1.25,
            Vec3::NEG_X * 2.5 + radial * 0.1,
        ];
        let normal = Vec3::X.cross(radial);
        mesh.tri(fin, normal, rgb(0x655e50));
        mesh.tri(fin, -normal, rgb(0x655e50));
    }
    mesh.build()
}

fn mat(color: Color, roughness: f32, metallic: f32) -> StandardMaterial {
    StandardMaterial {
        base_color: color,
        perceptual_roughness: roughness,
        metallic,
        ..default()
    }
}

fn overlay(color: Color, alpha: f32) -> StandardMaterial {
    StandardMaterial {
        base_color: color.with_alpha(alpha),
        unlit: true,
        alpha_mode: AlphaMode::Blend,
        double_sided: false,
        cull_mode: Some(Face::Back),
        ..default()
    }
}

impl FromWorld for WorldAssets {
    fn from_world(world: &mut World) -> Self {
        // ---- 网格 ----
        let (
            tree_pine,
            tree_broad,
            rock,
            flag_pole,
            flag_cloth,
            hq_rings,
            keypoint_outline,
            marker_ring,
            selection_ring_mesh,
        ) = {
            let mut meshes = world.resource_mut::<Assets<Mesh>>();
            let tree_pine = meshes.add(build_pine());
            let tree_broad = meshes.add(build_broadleaf());
            let rock = meshes.add(build_rock());
            let pole = meshes.add(build_flag_pole());
            let cloth = meshes.add(build_flag_cloth());
            let hq_rings = meshes.add(build_hq_rings());
            let keypoint_outline = meshes.add(build_keypoint_outline());
            let marker = meshes.add(build_marker_ring(3.35, 3.9, Color::WHITE));
            let select = meshes.add(build_marker_ring(3.55, 4.05, Color::WHITE));
            (
                tree_pine,
                tree_broad,
                rock,
                pole,
                cloth,
                hq_rings,
                keypoint_outline,
                marker,
                select,
            )
        };
        let (
            tracer_mesh,
            shell_mesh,
            bomb_mesh,
            explosion_mesh,
            smoke_mesh,
            ring_mesh,
            hover_hex_mesh,
            rotor_mesh,
            sky_mesh,
        ) = {
            let mut meshes = world.resource_mut::<Assets<Mesh>>();
            let tracer = meshes.add(Cuboid::new(1.0, 0.08, 0.08));
            let shell = meshes.add(Sphere::new(0.16).mesh().ico(1).unwrap());
            let explosion = meshes.add(Sphere::new(1.0).mesh().ico(2).unwrap());
            let smoke = meshes.add(Sphere::new(1.0).mesh().ico(2).unwrap());
            let ring = meshes.add(build_marker_ring(0.85, 1.0, Color::WHITE));
            let hover_hex = meshes.add(build_hover_hex_outline());
            let rotor = meshes.add(crate::registry::build_rotor_mesh(4.8));
            let sky = meshes.add(crate::material::sky_dome_mesh());
            (
                tracer,
                shell,
                meshes.add(build_guided_bomb()),
                explosion,
                smoke,
                ring,
                hover_hex,
                rotor,
                sky,
            )
        };

        let root = world.get_resource::<crate::config::AssetRoot>()
            .map(|r| r.0.clone()).unwrap_or_else(|| crate::config::resolve_assets_dir(&None));
        let style = super::buildings::art::Style::load(&root).unwrap_or_else(|e| panic!("{e}"));
        let terrain_defs = super::terrain_style::TerrainCatalog::load(&root)
            .unwrap_or_else(|e| panic!("{e}"))
            .types;
        let (
            building_array_material,
            building_array_material_fast,
            building_array_material_night,
            building_array_material_night_fast,
            building_layers,
        ) = super::buildings::array_materials(world, &root, &style);
        let sky_noise = world
            .resource_mut::<Assets<Image>>()
            .add(crate::material::sky_noise_texture());
        let (sky_material_day, sky_material_night) = {
            let mut sky_materials = world.resource_mut::<Assets<crate::material::SkyMaterial>>();
            (
                sky_materials.add(crate::material::SkyMaterial::day(sky_noise.clone())),
                sky_materials.add(crate::material::SkyMaterial::night(sky_noise)),
            )
        };
        let (water_night_fast, unit_night_fast, vertex_night_fast) = {
            let mut night_mats = world.resource_mut::<Assets<crate::material::NightLitMaterial>>();
            (
                night_mats.add(crate::material::NightLitMaterial::water()),
                night_mats.add(crate::material::NightLitMaterial::unit(true)),
                night_mats.add(crate::material::NightLitMaterial::unit(false)),
            )
        };
        // ---- 材质 ----
        let mut materials = world.resource_mut::<Assets<StandardMaterial>>();
        let vertex_material = materials.add(StandardMaterial {
            base_color: Color::WHITE,
            unlit: true,
            double_sided: true,
            cull_mode: None,
            ..default()
        });
        let unit_material = materials.add(StandardMaterial {
            base_color: Color::WHITE,
            unlit: true,
            double_sided: false,
            cull_mode: Some(Face::Back),
            ..default()
        });
        // 黑夜单位 PBR 材质：响应月光主光与冷色轮廓补光，较低粗糙度与轻微金属质感在暗地表上形成清晰剪影与高光；
        // StandardMaterial.emissive 默认处于显示线性空间（0..1），给极微弱冷月色保底确保背光面车体/步兵清晰易辨。
        let vertex_material_night = materials.add(StandardMaterial {
            base_color: Color::srgb(0.96, 1.0, 1.08),
            emissive: LinearRgba::rgb(0.022, 0.032, 0.050),
            perceptual_roughness: 0.42,
            metallic: 0.22,
            reflectance: 0.68,
            unlit: false,
            double_sided: true,
            cull_mode: None,
            ..default()
        });
        let unit_material_night = materials.add(StandardMaterial {
            base_color: Color::srgb(0.96, 1.0, 1.08),
            emissive: LinearRgba::rgb(0.022, 0.032, 0.050),
            perceptual_roughness: 0.42,
            metallic: 0.22,
            reflectance: 0.68,
            unlit: false,
            double_sided: false,
            cull_mode: Some(Face::Back),
            ..default()
        });
        // 地形/水面/网格/道路均朝上（MeshBuilder 保证 +Y 逆时针绕序），开启背面剔除减半光栅化开销。
        let terrain_material = materials.add(StandardMaterial {
            base_color: Color::WHITE,
            unlit: true,
            double_sided: false,
            cull_mode: Some(Face::Back),
            ..default()
        });
        // 黑夜地形 PBR 材质：显著压暗并偏冷月蓝，哑光漫反射让斜射月光勾勒出坡面/丘陵/林冠起伏，同时与高反光单位拉开层次。
        let terrain_material_night = materials.add(StandardMaterial {
            base_color: Color::srgb(0.74, 0.84, 1.0),
            emissive: LinearRgba::rgb(0.008, 0.013, 0.025),
            perceptual_roughness: 0.88,
            metallic: 0.0,
            reflectance: 0.28,
            unlit: false,
            double_sided: false,
            cull_mode: Some(Face::Back),
            ..default()
        });
        // 水面保持不透明：否则与部署/可达高亮同属透明队列，
        // 大网格的排序会随视角变化，导致水面上的高亮闪烁。
        let water_material = materials.add(StandardMaterial {
            base_color: Color::srgb(0.26, 0.55, 0.72),
            unlit: true,
            alpha_mode: AlphaMode::Opaque,
            double_sided: false,
            cull_mode: Some(Face::Back),
            ..default()
        });
        let water_material_night = materials.add(StandardMaterial {
            base_color: Color::srgb(0.46, 0.56, 0.68),
            emissive: LinearRgba::rgb(0.003, 0.007, 0.013),
            perceptual_roughness: 0.26,
            metallic: 0.14,
            reflectance: 0.72,
            unlit: false,
            alpha_mode: AlphaMode::Opaque,
            double_sided: false,
            cull_mode: Some(Face::Back),
            ..default()
        });
        let bridge_material = materials.add(mat(Color::srgb_u8(120, 104, 82), 0.95, 0.0));
        let base_material = materials.add(mat(Color::srgb_u8(30, 28, 24), 1.0, 0.0));
        // 网格边去重后只绘制一次，略提 alpha 与原先双层叠加的视觉浓度一致。
        let grid_material = materials.add(StandardMaterial {
            base_color: Color::srgba(0.72, 0.78, 0.58, 0.42),
            unlit: true,
            alpha_mode: AlphaMode::Blend,
            double_sided: false,
            cull_mode: Some(Face::Back),
            ..default()
        });
        let grid_material_night = materials.add(StandardMaterial {
            base_color: Color::srgba(0.46, 0.68, 0.92, 0.28),
            unlit: true,
            alpha_mode: AlphaMode::Blend,
            double_sided: false,
            cull_mode: Some(Face::Back),
            ..default()
        });
        let metal_material = materials.add(mat(Color::srgb_u8(88, 94, 98), 0.55, 0.6));
        let overlay_green = materials.add(overlay(Color::srgb_u8(96, 232, 138), 0.32));
        let overlay_red = materials.add(overlay(Color::srgb_u8(255, 88, 72), 0.34));
        let overlay_gray = materials.add(overlay(Color::srgb_u8(160, 170, 180), 0.18));
        let overlay_gold = materials.add(overlay(Color::srgb_u8(255, 208, 96), 0.30));
        let overlay_cyan = materials.add(overlay(Color::srgb_u8(96, 228, 232), 0.32));
        let overlay_deploy = materials.add(overlay(Color::srgb_u8(96, 220, 232), 0.35));
        let overlay_fog = materials.add(overlay(Color::srgba_u8(2, 5, 9, 255), 0.62));
        let overlay_sight = materials.add(overlay(Color::WHITE, 0.64));
        let overlay_support = materials.add(overlay(Color::srgb_u8(236, 150, 72), 0.09));
        // 火力覆盖区要压在绿色地形上仍然一眼可辨：偏红的橙 + 较高不透明度。
        let overlay_support_blast = materials.add(overlay(Color::srgb_u8(255, 84, 32), 0.62));
        // 防空威胁要盖过橙色的火力覆盖预览：正红、几乎不透明。
        let overlay_support_aa = materials.add(overlay(Color::srgb_u8(255, 24, 48), 0.86));
        let ring_support = materials.add(StandardMaterial {
            base_color: Color::srgba_u8(255, 150, 70, 235),
            emissive: LinearRgba::rgb(2.4, 0.9, 0.2),
            unlit: true,
            alpha_mode: AlphaMode::Blend,
            double_sided: false,
            cull_mode: Some(Face::Back),
            ..default()
        });
        let ring_white = materials.add(overlay(Color::WHITE, 0.65));
        let ring_gold = materials.add(overlay(Color::srgb_u8(255, 200, 80), 0.8));
        let selection_ring = materials.add(StandardMaterial {
            base_color: Color::srgba_u8(96, 232, 255, 210),
            emissive: LinearRgba::rgb(0.25, 1.6, 2.2),
            unlit: true,
            alpha_mode: AlphaMode::Blend,
            double_sided: false,
            cull_mode: Some(Face::Back),
            ..default()
        });
        // 与 Web 版旋翼盘一致：中性浅灰、10% 不透明、不写深度。
        let rotor_disc = materials.add(StandardMaterial {
            base_color: Color::srgba_u8(185, 192, 194, 26),
            unlit: true,
            alpha_mode: AlphaMode::Blend,
            double_sided: true,
            cull_mode: None,
            ..default()
        });
        // 默认双阵营调色板与旧版完全一致；更多 side 由 sync_side_palette 扩展。
        let palette = crate::view::SideStyle::default_palette();
        let flags: Vec<_> = palette
            .iter()
            .enumerate()
            .map(|(i, side)| materials.add(flag_material(i, side)))
            .collect();
        // 地面标记用更亮的阵营色（#5aa2dc / #d46755，与兵牌一致），
        // 半透明混合并把少量自发光烘焙进颜色，夜间也清晰。
        let objectives: Vec<_> = palette
            .iter()
            .enumerate()
            .map(|(i, side)| materials.add(objective_material(i, side)))
            .collect();
        let tracer = materials.add(StandardMaterial {
            base_color: Color::srgb_u8(255, 220, 120),
            emissive: LinearRgba::rgb(12.0, 6.0, 1.2),
            unlit: true,
            ..default()
        });
        let shell = materials.add(StandardMaterial {
            base_color: Color::srgb_u8(255, 190, 90),
            emissive: LinearRgba::rgb(8.0, 3.0, 0.4),
            unlit: true,
            ..default()
        });
        let explosion = materials.add(StandardMaterial {
            base_color: Color::srgb_u8(255, 168, 64),
            emissive: LinearRgba::rgb(14.0, 5.0, 0.8),
            unlit: true,
            alpha_mode: AlphaMode::Blend,
            ..default()
        });
        let flash = materials.add(StandardMaterial {
            base_color: Color::srgb_u8(255, 240, 200),
            emissive: LinearRgba::rgb(30.0, 20.0, 6.0),
            unlit: true,
            ..default()
        });
        let smoke = materials.add(StandardMaterial {
            // 爆烟：较亮的白色烟雾，负责发射瞬间的冲击感；球体封闭，开启背面剔除省一半片元。
            base_color: Color::srgba_u8(212, 212, 204, 132),
            unlit: true,
            alpha_mode: AlphaMode::Blend,
            double_sided: false,
            cull_mode: Some(Face::Back),
            ..default()
        });
        let smoke_field = materials.add(StandardMaterial {
            // 持续烟幕：半透明灰色球体，受场景光照影响，层叠后形成自然烟云；开启背面剔除减半过度绘制。
            base_color: Color::srgba_u8(126, 130, 128, 46),
            perceptual_roughness: 1.0,
            metallic: 0.0,
            alpha_mode: AlphaMode::Blend,
            double_sided: false,
            cull_mode: Some(Face::Back),
            ..default()
        });
        let wreck = materials.add(mat(Color::srgb_u8(26, 24, 22), 1.0, 0.0));
        let marker = materials.add(StandardMaterial {
            base_color: Color::srgba_u8(255, 255, 255, 220),
            unlit: true,
            alpha_mode: AlphaMode::Blend,
            double_sided: true,
            cull_mode: None,
            ..default()
        });

        Self {
            vertex_material,
            unit_material,
            vertex_material_night,
            unit_material_night,
            terrain_material,
            terrain_material_night,
            water_material,
            water_material_night,
            bridge_material,
            grid_material,
            grid_material_night,
            base_material,
            metal_material,
            overlay_green,
            overlay_red,
            overlay_gray,
            overlay_gold,
            overlay_cyan,
            overlay_deploy,
            overlay_fog,
            overlay_sight,
            overlay_support,
            overlay_support_blast,
            overlay_support_aa,
            ring_support,
            ring_white,
            ring_gold,
            selection_ring,
            rotor_disc,
            flags,
            objectives,
            tracer,
            shell,
            explosion,
            flash,
            smoke,
            smoke_field,
            wreck,
            marker,
            tree_pine,
            tree_broad,
            rock,
            building_array_material,
            building_array_material_fast,
            building_array_material_night,
            building_array_material_night_fast,
            building_layers,
            terrain_palette: style.terrain,
            terrain_defs,
            flag_pole,
            flag_cloth,
            hq_rings,
            keypoint_outline,
            marker_ring,
            selection_ring_mesh,
            tracer_mesh,
            shell_mesh,
            bomb_mesh,
            explosion_mesh,
            smoke_mesh,
            ring_mesh,
            hover_hex_mesh,
            rotor_mesh,
            sky_mesh,
            sky_material_day,
            sky_material_night,
            water_night_fast,
            unit_night_fast,
            vertex_night_fast,
        }
    }
}

fn build_pine() -> Mesh {
    let mut mb = MeshBuilder::new();
    let trunk = rgb(0x5b4632);
    // 树干两端被地面与树冠遮挡，树冠圆锥底面在俯视镜头下不可见：使用无盖几何省去 50% 三角形。
    mb.cylinder_open(Vec3::new(0.0, 1.5, 0.0), 0.22, 3.0, 6, trunk);
    let leaf_a = rgb(0x3d6338);
    let leaf_b = rgb(0x4d7442);
    mb.cone_open(Vec3::new(0.0, 1.8, 0.0), 2.0, 3.6, 7, leaf_a);
    mb.cone_open(Vec3::new(0.0, 3.6, 0.0), 1.55, 3.0, 7, leaf_b);
    mb.cone_open(Vec3::new(0.0, 5.2, 0.0), 1.0, 2.4, 7, leaf_a);
    mb.build()
}

fn build_broadleaf() -> Mesh {
    let mut mb = MeshBuilder::new();
    let trunk = rgb(0x5b4632);
    mb.cylinder_open(Vec3::new(0.0, 1.7, 0.0), 0.3, 3.4, 6, trunk);
    let leaf_a = rgb(0x4a6f3c);
    let leaf_b = rgb(0x577d47);
    mb.sphere(Vec3::new(0.0, 4.6, 0.0), 2.5, 4, 7, leaf_a);
    mb.sphere(Vec3::new(1.2, 3.9, 0.6), 1.7, 3, 6, leaf_b);
    mb.sphere(Vec3::new(-1.1, 4.1, -0.7), 1.5, 3, 6, leaf_a);
    mb.build()
}

fn build_rock() -> Mesh {
    let mut mb = MeshBuilder::new();
    let c = rgb(0x7b776c);
    let c2 = rgb(0x6a675f);
    mb.sphere(Vec3::new(0.0, 1.0, 0.0), 1.5, 4, 6, c);
    mb.sphere(Vec3::new(0.9, 0.6, 0.35), 0.9, 4, 5, c2);
    mb.sphere(Vec3::new(-0.8, 0.5, -0.4), 0.7, 4, 5, c);
    mb.build()
}

fn build_flag_pole() -> Mesh {
    let mut mb = MeshBuilder::new();
    mb.cylinder(Vec3::new(0.0, 2.6, 0.0), 0.08, 5.2, 6, rgb(0x6b7074));
    mb.cylinder(Vec3::new(0.0, 0.15, 0.0), 0.32, 0.3, 8, rgb(0x3c3f40));
    mb.build()
}

fn build_flag_cloth() -> Mesh {
    let mut mb = MeshBuilder::new();
    mb.box_(
        Vec3::new(0.0, 0.0, 0.0),
        Vec3::new(1.9, 1.0, 0.06),
        Color::WHITE,
    );
    mb.build()
}

/// 大本营地面标记：三个同心圆环，半径依次为六边形边长的 0.9、1.1、1.3 倍。
///
/// 圆环带以目标半径为中线，宽度取边长的 7.5%，既保证清晰可辨，又不会
/// 把三圈糊成一条光带。颜色由材质提供（阵营色），顶点色保持白色。
fn build_hq_rings() -> Mesh {
    let mut mb = MeshBuilder::new().without_baked_light();
    let thickness = crate::hexmap::HEX_RADIUS * 0.075;
    for scale in [0.9, 1.1, 1.3] {
        let radius = crate::hexmap::HEX_RADIUS * scale;
        mb.ring(
            Vec3::ZERO,
            radius - thickness * 0.5,
            radius + thickness * 0.5,
            36,
            Color::WHITE,
        );
    }
    mb.build()
}

/// 关键据点地面标记：格心平顶内的加粗六边形轮廓（比普通网格粗约 2.5 倍）。
///
/// 半径收在 0.70R 以内，避免坡地上外圈悬在斜边上方。
fn build_keypoint_outline() -> Mesh {
    let mut mb = MeshBuilder::new().without_baked_light();
    let outer = crate::hexmap::hex_corners(Vec2::ZERO, crate::hexmap::HEX_RADIUS * 0.70);
    let inner = crate::hexmap::hex_corners(Vec2::ZERO, crate::hexmap::HEX_RADIUS * 0.62);
    for i in 0..6 {
        let j = (i + 1) % 6;
        let p0 = Vec3::new(inner[i].x, 0.0, inner[i].y);
        let p1 = Vec3::new(outer[i].x, 0.0, outer[i].y);
        let p2 = Vec3::new(outer[j].x, 0.0, outer[j].y);
        let p3 = Vec3::new(inner[j].x, 0.0, inner[j].y);
        mb.quad([p0, p1, p2, p3], Vec3::Y, Color::WHITE);
    }
    mb.build()
}

/// 悬停格六边形描边：用真正的网格绘制，半径收在平顶内，避免坡地悬空。
pub fn build_hover_hex_outline() -> Mesh {
    let mut mb = MeshBuilder::new();
    let outer = crate::hexmap::hex_corners(Vec2::ZERO, crate::hexmap::HEX_RADIUS * 0.70);
    let inner = crate::hexmap::hex_corners(Vec2::ZERO, crate::hexmap::HEX_RADIUS * 0.64);
    for i in 0..6 {
        let j = (i + 1) % 6;
        let y = 0.0;
        let p0 = Vec3::new(inner[i].x, y, inner[i].y);
        let p1 = Vec3::new(outer[i].x, y, outer[i].y);
        let p2 = Vec3::new(outer[j].x, y, outer[j].y);
        let p3 = Vec3::new(inner[j].x, y, inner[j].y);
        mb.quad([p0, p1, p2, p3], Vec3::Y, Color::WHITE);
    }
    mb.build()
}

pub fn build_marker_ring(inner: f32, outer: f32, color: Color) -> Mesh {
    let mut mb = MeshBuilder::new();
    mb.ring(Vec3::ZERO, inner, outer, 48, color);
    mb.build()
}

pub fn _face_cull() -> Option<Face> {
    Some(Face::Back)
}

/// 旗帜材质：深色底 + 少量自发光。前两个 side 使用旧版精确值。
fn flag_material(side: usize, style: &crate::view::SideStyle) -> StandardMaterial {
    let [r, g, b] = style.dark;
    let emissive = match side {
        0 => LinearRgba::rgb(0.02, 0.1, 0.2),
        1 => LinearRgba::rgb(0.2, 0.02, 0.01),
        _ => {
            let c = Color::srgb_u8(r, g, b).to_linear();
            LinearRgba::rgb(c.red * 0.2, c.green * 0.2, c.blue * 0.2)
        }
    };
    StandardMaterial {
        base_color: Color::srgb_u8(r, g, b),
        emissive,
        double_sided: true,
        cull_mode: None,
        ..default()
    }
}

/// 据点地面标记材质：主色半透明 + 自发光。前两个 side 使用旧版精确值。
fn objective_material(side: usize, style: &crate::view::SideStyle) -> StandardMaterial {
    let [r, g, b] = style.color;
    let emissive = match side {
        0 => LinearRgba::rgb(0.05, 0.16, 0.28),
        1 => LinearRgba::rgb(0.28, 0.06, 0.03),
        _ => {
            let c = Color::srgb_u8(r, g, b).to_linear();
            LinearRgba::rgb(c.red * 0.4, c.green * 0.4, c.blue * 0.4)
        }
    };
    StandardMaterial {
        base_color: Color::srgba_u8(r, g, b, 235),
        emissive,
        unlit: true,
        alpha_mode: AlphaMode::Blend,
        double_sided: false,
        cull_mode: Some(Face::Back),
        ..default()
    }
}

impl WorldAssets {
    /// 按画质档位与昼夜模式取单位材质（白天保持原 unlit 烘焙材质，黑夜有阴影时使用冷月光 PBR 材质）。
    pub fn unit_material_for(
        &self,
        detail: crate::config::ModelDetail,
        night: bool,
    ) -> &Handle<StandardMaterial> {
        match (detail.is_optimized(), night) {
            (true, false) => &self.unit_material,
            (false, false) => &self.vertex_material,
            (true, true) => &self.unit_material_night,
            (false, true) => &self.vertex_material_night,
        }
    }

    /// 黑夜无实时阴影时使用的轻量月光单位材质（~1/6 PBR 片元指令）。
    pub fn unit_night_fast_for(
        &self,
        detail: crate::config::ModelDetail,
    ) -> &Handle<crate::material::NightLitMaterial> {
        if detail.is_optimized() {
            &self.unit_night_fast
        } else {
            &self.vertex_night_fast
        }
    }

    /// 按 side 取旗帜材质（越界回退到 0）。
    pub fn flag_material(&self, side: usize) -> Handle<StandardMaterial> {
        self.flags
            .get(side)
            .or_else(|| self.flags.first())
            .cloned()
            .unwrap_or_default()
    }

    /// 按 side 取据点地面标记材质（越界回退到 0）。
    pub fn objective_material(&self, side: usize) -> Handle<StandardMaterial> {
        self.objectives
            .get(side)
            .or_else(|| self.objectives.first())
            .cloned()
            .unwrap_or_default()
    }

    /// 视图调色板变化时扩展/刷新 side 材质（句柄保持稳定）。
    pub fn sync_side_palette(
        &mut self,
        materials: &mut Assets<StandardMaterial>,
        sides: &[crate::view::SideStyle],
    ) {
        for (i, side) in sides.iter().enumerate() {
            if i >= self.flags.len() {
                self.flags.push(materials.add(flag_material(i, side)));
                self.objectives.push(materials.add(objective_material(i, side)));
                continue;
            }
            if let Some(m) = materials.get_mut(&self.flags[i]) {
                *m = flag_material(i, side);
            }
            if let Some(m) = materials.get_mut(&self.objectives[i]) {
                *m = objective_material(i, side);
            }
        }
    }
}
