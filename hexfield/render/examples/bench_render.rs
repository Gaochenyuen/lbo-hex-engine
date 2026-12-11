//! 渲染引擎开销计量与基准测试。
//!
//! 计量：
//! 1. 地图静态几何构建耗时、Mesh 实体数（draw calls）、总顶点数/三角形数、视锥剔除率；
//! 2. 高频交互路径耗时：build_overlay_mesh、pick_hex、build_minimap_image；
//! 3. 完整 Bevy 帧循环耗时（空闲总览、空闲拉近、镜头平移、支援瞄准悬停），
//!    含每帧脏实体数（Changed<Transform> / Changed<Node> / Changed<UnitVisual>）与可见 Mesh/三角形数；
//! 4. 可选离屏截图用于优化前后像素级视觉回归验证。

use bevy::app::PluginsState;
use bevy::prelude::*;
use bevy::render::mesh::Indices;
use bevy::render::view::ViewVisibility;
use bevy::window::{ExitCondition, WindowPlugin};
use bevy::winit::WinitPlugin;
use hexfield_render::camera::CameraRig;
use hexfield_render::config::{
    resolve_assets_dir, AppState, AssetRoot, EngineConfig, HeadlessRender, ModelDetail, MsaaLevel,
    PointerState, RenderTargetImage,
};
use hexfield_render::hexmap;
use hexfield_render::view::{
    FogView, Hex, InteractionView, KeypointView, MapView, SideStyle, UnitView, WorldView,
};
use hexfield_render::world::assets::WorldAssets;
use hexfield_render::world::units::UnitVisual;
use hexfield_render::ViewFrame;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

fn arg_value(args: &[String], key: &str) -> Option<String> {
    args.iter()
        .position(|a| a == key)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn has_flag(args: &[String], key: &str) -> bool {
    args.iter().any(|a| a == key)
}

fn load_map_json(path: &Path) -> WorldView {
    let text = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
    let v: serde_json::Value = serde_json::from_str(&text).expect("parse map json");
    let cols = v["cols"].as_i64().unwrap_or(20) as i32;
    let rows = v["rows"].as_i64().unwrap_or(20) as i32;
    let night = v["time_of_day"].as_str() == Some("night");

    let parse_set = |key: &str| -> BTreeSet<Hex> {
        let mut s = BTreeSet::new();
        if let Some(arr) = v[key].as_array() {
            for item in arr {
                if let Some(pair) = item.as_array() {
                    if pair.len() >= 2 {
                        let c = pair[0].as_i64().unwrap() as i32;
                        let r = pair[1].as_i64().unwrap() as i32;
                        s.insert(hexmap::offset_to_axial(c, r));
                    }
                }
            }
        }
        s
    };

    let mut building_types = BTreeMap::new();
    if let Some(obj) = v["building_types"].as_object() {
        for (k, val) in obj {
            let mut parts = k.split(',');
            if let (Some(cs), Some(rs), Some(kind)) = (parts.next(), parts.next(), val.as_str()) {
                if let (Ok(c), Ok(r)) = (cs.parse::<i32>(), rs.parse::<i32>()) {
                    building_types.insert(hexmap::offset_to_axial(c, r), kind.to_string());
                }
            }
        }
    }

    let mut elevations = BTreeMap::new();
    if let Some(arr) = v["elevations"].as_array() {
        for item in arr {
            if let Some(triple) = item.as_array() {
                if triple.len() >= 3 {
                    let c = triple[0].as_i64().unwrap() as i32;
                    let r = triple[1].as_i64().unwrap() as i32;
                    let e = triple[2].as_i64().unwrap() as i32;
                    elevations.insert(hexmap::offset_to_axial(c, r), e);
                }
            }
        }
    }

    let mut keypoints = Vec::new();
    if let Some(arr) = v["keypoints"].as_array() {
        for (i, kp) in arr.iter().enumerate() {
            let c = kp["col"].as_i64().unwrap_or(0) as i32;
            let r = kp["row"].as_i64().unwrap_or(0) as i32;
            let owner = match kp["team"].as_str() {
                Some("Player") => Some(0),
                Some("Ai") => Some(1),
                _ => None,
            };
            let kind = if kp["center"].as_bool().unwrap_or(false) {
                "hq"
            } else {
                "keypoint"
            };
            keypoints.push(KeypointView {
                hex: hexmap::offset_to_axial(c, r),
                kind: kind.to_string(),
                owner,
                label: format!("KP{i}"),
            });
        }
    }

    let mut units = BTreeMap::new();
    let mut air_units = BTreeMap::new();
    if let Some(arr) = v["units"].as_array() {
        for (i, u) in arr.iter().enumerate() {
            let c = u["col"].as_i64().unwrap_or(0) as i32;
            let r = u["row"].as_i64().unwrap_or(0) as i32;
            let h = hexmap::offset_to_axial(c, r);
            let side = if u["team"].as_str() == Some("Player") { 0 } else { 1 };
            let model = if let Some(s) = u["kind"].as_str() {
                s.to_string()
            } else if let Some(obj) = u["kind"].as_object() {
                obj.keys().next().cloned().unwrap_or_else(|| "Tank".into())
            } else {
                "Tank".into()
            };
            let air = matches!(
                model.as_str(),
                "AttackHeli" | "TransportHeli" | "HeavyTransportHeli" | "Drone"
            );
            let foot = matches!(
                model.as_str(),
                "InfantrySquad"
                    | "MechInfantry"
                    | "SpecialForces"
                    | "WeaponsSquad"
                    | "MortarSquad"
                    | "Atgm"
                    | "Javelin"
                    | "Sniper"
                    | "AaInfantry"
                    | "HmgGunner"
                    | "Grenadier"
            );
            let uv = UnitView {
                model,
                variant: String::new(),
                side,
                faction: side,
                pos: h,
                label: format!("U{i}"),
                hp: 3,
                max_hp: 3,
                actions_left: 2,
                foot,
                air,
                deployed: false,
                rooftop: false,
                suppressed: false,
                display_suppression: (i % 3) as i32,
                missile_mode: false,
                aa_mode: false,
                visible: true,
                passengers: Vec::new(),
                height: 0.0,
                hover: if air { 8.0 } else { 0.0 },
                squad_weapon: String::new(),
            };
            if air {
                air_units.insert(h, uv);
            } else {
                units.insert(h, uv);
            }
        }
    }

    let map = MapView {
        cols,
        rows,
        night,
        obstacles: parse_set("obstacles"),
        forests: parse_set("forests"),
        buildings: parse_set("buildings"),
        building_types,
        water: parse_set("water"),
        roads: parse_set("roads"),
        elevations,
        ..default()
    };

    WorldView {
        revision: 1,
        scene_revision: 1,
        map,
        sides: SideStyle::default_palette(),
        units,
        air_units,
        smoke: BTreeMap::new(),
        keypoints,
        fog: FogView {
            reveal_all: true,
            ..default()
        },
        ghosts: Vec::new(),
        fog_fire_marks: BTreeMap::new(),
        interaction: InteractionView::default(),
        support_markers: Vec::new(),
        effects: Vec::new(),
        test_mode: false,
        preview_zones: Vec::new(),
    }
}

fn synthetic_large_map(cols: i32, rows: i32) -> WorldView {
    let mut map = MapView {
        cols,
        rows,
        ..default()
    };
    let kinds = ["residential", "hospital", "school", "government", "mall", "warehouse"];
    for r in 0..rows {
        for c in 0..cols {
            let h = hexmap::offset_to_axial(c, r);
            let hash = (c.wrapping_mul(73856093) ^ r.wrapping_mul(19349663)).unsigned_abs();
            // 河流
            if (c - cols / 2).abs() <= 1 && r % 12 != 5 {
                map.water.insert(h);
                continue;
            }
            // 道路网
            if r % 8 == 5 || c % 10 == 4 {
                map.roads.insert(h);
                continue;
            }
            // 城区（连片建筑）
            let in_city = ((c / 8) + (r / 8)) % 3 == 0;
            if in_city && (hash % 100) < 62 {
                map.buildings.insert(h);
                let k = kinds[((c / 4 + r / 4) as usize) % kinds.len()];
                if k != "residential" {
                    map.building_types.insert(h, k.to_string());
                }
            } else if !in_city && (hash % 100) < 35 {
                map.forests.insert(h);
            } else if (hash % 100) < 6 {
                map.obstacles.insert(h);
            }
            let elev = ((c / 16) + (r / 16)) % 3;
            if elev > 0 {
                map.elevations.insert(h, elev);
            }
        }
    }

    let mut units = BTreeMap::new();
    let models = [
        ("Tank", false, false),
        ("HeavyTank", false, false),
        ("Ifv", false, false),
        ("Scout", false, false),
        ("InfantrySquad", true, false),
        ("WeaponsSquad", true, false),
        ("Howitzer", false, false),
        ("AaMgv", false, false),
    ];
    let mut uid = 0usize;
    for r in (2..rows - 2).step_by(6) {
        for c in (2..cols - 2).step_by(6) {
            if uid >= 140 {
                break;
            }
            let h = hexmap::offset_to_axial(c, r);
            if map.water.contains(&h) || map.obstacles.contains(&h) {
                continue;
            }
            let side = if c < cols / 2 { 0 } else { 1 };
            let (model, foot, air) = models[uid % models.len()];
            units.insert(
                h,
                UnitView {
                    model: model.to_string(),
                    variant: String::new(),
                    side,
                    faction: side,
                    pos: h,
                    label: format!("S{uid}"),
                    hp: 3,
                    max_hp: 3,
                    actions_left: 2,
                    foot,
                    air,
                    deployed: false,
                    rooftop: false,
                    suppressed: false,
                    display_suppression: (uid % 3) as i32,
                    missile_mode: false,
                    aa_mode: false,
                    visible: true,
                    passengers: Vec::new(),
                    height: 0.0,
                    hover: 0.0,
                    squad_weapon: String::new(),
                },
            );
            uid += 1;
        }
    }

    let keypoints = vec![
        KeypointView {
            hex: hexmap::offset_to_axial(3, rows / 2),
            kind: "hq".into(),
            owner: Some(0),
            label: "BlueHQ".into(),
        },
        KeypointView {
            hex: hexmap::offset_to_axial(cols - 4, rows / 2),
            kind: "hq".into(),
            owner: Some(1),
            label: "RedHQ".into(),
        },
        KeypointView {
            hex: hexmap::offset_to_axial(cols / 2, rows / 2),
            kind: "keypoint".into(),
            owner: None,
            label: "Center".into(),
        },
    ];

    WorldView {
        revision: 1,
        scene_revision: 1,
        map,
        sides: SideStyle::default_palette(),
        units,
        air_units: BTreeMap::new(),
        smoke: BTreeMap::new(),
        keypoints,
        fog: FogView {
            reveal_all: true,
            ..default()
        },
        ghosts: Vec::new(),
        fog_fire_marks: BTreeMap::new(),
        interaction: InteractionView::default(),
        support_markers: Vec::new(),
        effects: Vec::new(),
        test_mode: false,
        preview_zones: Vec::new(),
    }
}

fn mesh_tris(mesh: &Mesh) -> usize {
    match mesh.indices() {
        Some(Indices::U16(v)) => v.len() / 3,
        Some(Indices::U32(v)) => v.len() / 3,
        None => mesh.count_vertices() / 3,
    }
}

#[derive(Resource, Default)]
struct MeshStatsCache(std::collections::HashMap<AssetId<Mesh>, (usize, usize)>);

fn record_mesh_stats(meshes: Res<Assets<Mesh>>, mut cache: ResMut<MeshStatsCache>) {
    for (id, mesh) in meshes.iter() {
        cache
            .0
            .entry(id)
            .or_insert_with(|| (mesh.count_vertices(), mesh_tris(mesh)));
    }
}

#[derive(Resource, Default)]
struct DirtyCounters {
    changed_transforms: usize,
    changed_nodes: usize,
    changed_unit_visuals: usize,
    total_meshes: usize,
    visible_meshes: usize,
    total_tris: usize,
    visible_tris: usize,
    total_verts: usize,
    visible_verts: usize,
    double_sided_visible_tris: usize,
    ui_nodes: usize,
}

fn collect_dirty_and_visibility(
    mut counters: ResMut<DirtyCounters>,
    changed_tf: Query<(), Changed<Transform>>,
    changed_nodes: Query<(), Changed<Node>>,
    changed_units: Query<(), Changed<UnitVisual>>,
    all_nodes: Query<(), With<Node>>,
    mesh_q: Query<(&Mesh3d, Option<&MeshMaterial3d<StandardMaterial>>, Option<&ViewVisibility>)>,
    meshes: Res<Assets<Mesh>>,
    mesh_cache: Res<MeshStatsCache>,
    materials: Res<Assets<StandardMaterial>>,
) {
    counters.changed_transforms = changed_tf.iter().count();
    counters.changed_nodes = changed_nodes.iter().count();
    counters.changed_unit_visuals = changed_units.iter().count();
    counters.ui_nodes = all_nodes.iter().count();

    let mut total_meshes = 0usize;
    let mut visible_meshes = 0usize;
    let mut total_tris = 0usize;
    let mut visible_tris = 0usize;
    let mut total_verts = 0usize;
    let mut visible_verts = 0usize;
    let mut ds_vis_tris = 0usize;

    for (mesh3d, mat_opt, vis_opt) in &mesh_q {
        total_meshes += 1;
        let (verts, tris) = meshes
            .get(&mesh3d.0)
            .map(|m| (m.count_vertices(), mesh_tris(m)))
            .or_else(|| mesh_cache.0.get(&mesh3d.0.id()).copied())
            .unwrap_or((0, 0));
        total_verts += verts;
        total_tris += tris;
        let is_vis = vis_opt.map(|v| v.get()).unwrap_or(false);
        if is_vis {
            visible_meshes += 1;
            visible_verts += verts;
            visible_tris += tris;
            let is_ds = mat_opt
                .and_then(|mh| materials.get(&mh.0))
                .map(|m| m.cull_mode.is_none())
                .unwrap_or(false);
            if is_ds {
                ds_vis_tris += tris;
            }
        }
    }
    counters.total_meshes = total_meshes;
    counters.visible_meshes = visible_meshes;
    counters.total_tris = total_tris;
    counters.visible_tris = visible_tris;
    counters.total_verts = total_verts;
    counters.visible_verts = visible_verts;
    counters.double_sided_visible_tris = ds_vis_tris;
}

fn make_offscreen_target(world: &mut World, width: u32, height: u32) -> Handle<Image> {
    let mut images = world.resource_mut::<Assets<Image>>();
    let size = bevy::render::render_resource::Extent3d {
        width,
        height,
        depth_or_array_layers: 1,
    };
    let mut image = Image::new_fill(
        size,
        bevy::render::render_resource::TextureDimension::D2,
        &[0, 0, 0, 255],
        bevy::render::render_resource::TextureFormat::Rgba8UnormSrgb,
        bevy::asset::RenderAssetUsages::default(),
    );
    image.texture_descriptor.usage |= bevy::render::render_resource::TextureUsages::COPY_SRC
        | bevy::render::render_resource::TextureUsages::RENDER_ATTACHMENT
        | bevy::render::render_resource::TextureUsages::TEXTURE_BINDING;
    images.add(image)
}

fn bench_cpu_micro(name: &str, view: &WorldView) {
    let map = &view.map;
    println!("\n=== [CPU Microbench] {name} ({}x{} = {} hexes, bldg={}, forest={}, water={}, road={}, units={}) ===",
        map.cols, map.rows, map.cols * map.rows,
        map.buildings.len(), map.forests.len(), map.water.len(), map.roads.len(),
        view.units.len() + view.air_units.len()
    );

    // 1. Static map build breakdown using a minimal ECS world
    let t0 = Instant::now();
    let grid = hexfield_render::world::terrain::build_grid_mesh(map);
    let t_grid = t0.elapsed();

    let t0 = Instant::now();
    let water = hexfield_render::world::terrain::build_water_mesh(map);
    let t_water = t0.elapsed();

    let t0 = Instant::now();
    let road = hexfield_render::world::terrain::build_road_mesh(map);
    let t_road = t0.elapsed();

    // Overlay rebuild: small (20 cells) & large (all cells, simulating support_targets)
    let small_cells: Vec<Hex> = (0..20)
        .map(|i| hexmap::offset_to_axial(i % map.cols, i / map.cols))
        .collect();
    let t0 = Instant::now();
    let iters = 20;
    let mut ov_small_verts = 0;
    for _ in 0..iters {
        let m = hexfield_render::world::terrain::build_overlay_mesh(map, &small_cells, 0.12);
        ov_small_verts = m.count_vertices();
    }
    let t_ov_small = t0.elapsed() / iters;

    let all_cells: Vec<Hex> = (0..map.rows)
        .flat_map(|r| (0..map.cols).map(move |c| hexmap::offset_to_axial(c, r)))
        .collect();
    let t0 = Instant::now();
    let ov_all = hexfield_render::world::terrain::build_overlay_mesh(map, &all_cells, 0.09);
    let t_ov_all = t0.elapsed();

    // pick_hex (500 calls)
    let center = hexfield_render::world::terrain::map_center(map);
    let origin = Vec3::new(center.x, 120.0, center.y + 80.0);
    let dir = (Vec3::new(center.x, 0.0, center.y) - origin).normalize();
    let t0 = Instant::now();
    let mut picked_hits = 0usize;
    for i in 0..500 {
        let off = Vec3::new(((i % 25) as f32 - 12.0) * 6.0, 0.0, ((i / 25) as f32 - 10.0) * 6.0);
        let d = (Vec3::new(center.x, 0.0, center.y) + off - origin).normalize();
        if hexfield_render::input::pick_hex(map, origin, d).is_some() {
            picked_hits += 1;
        }
    }
    let t_pick_500 = t0.elapsed();

    // build_minimap_image (20 calls)
    let t0 = Instant::now();
    for _ in 0..20 {
        let _img = hexfield_render::map_images::build_minimap_image(view);
    }
    let t_minimap = t0.elapsed() / 20;

    // TerrainCache-accelerated paths
    let t0 = Instant::now();
    let cache = hexfield_render::world::terrain::TerrainCache::build(1, map);
    let t_cache = t0.elapsed();

    let t0 = Instant::now();
    for _ in 0..20 {
        let _m = cache.build_overlay_mesh(&small_cells, 0.12);
    }
    let t_ov_small_cached = t0.elapsed() / 20;

    let t0 = Instant::now();
    let _ov_all_cached = cache.build_overlay_mesh(&all_cells, 0.09);
    let t_ov_all_cached = t0.elapsed();

    let t0 = Instant::now();
    let mut picked_cached = 0usize;
    for i in 0..500 {
        let off = Vec3::new(((i % 25) as f32 - 12.0) * 6.0, 0.0, ((i / 25) as f32 - 10.0) * 6.0);
        let d = (Vec3::new(center.x, 0.0, center.y) + off - origin).normalize();
        if hexfield_render::input::pick_hex_cached(&cache, origin, d).is_some() {
            picked_cached += 1;
        }
    }
    let t_pick_cached_500 = t0.elapsed();

    // Cached minimap update
    let mut mm_cache = hexfield_render::map_images::MinimapCache::default();
    let mut mm_buf = Vec::new();
    mm_cache.render_into(view, &mut mm_buf);
    let t0 = Instant::now();
    for _ in 0..50 {
        mm_cache.render_into(view, &mut mm_buf);
    }
    let t_minimap_cached = t0.elapsed() / 50;

    let _ = (center, origin, dir);
    println!("  TerrainCache build: {:7.2} ms (once per scene)", t_cache.as_secs_f64() * 1000.0);
    println!("  build_grid_mesh   : {:7.2} ms | verts={:6} tris={:6}", t_grid.as_secs_f64() * 1000.0, grid.count_vertices(), mesh_tris(&grid));
    println!("  build_water_mesh  : {:7.2} ms | verts={:6} tris={:6}", t_water.as_secs_f64() * 1000.0, water.count_vertices(), mesh_tris(&water));
    println!("  build_road_mesh   : {:7.2} ms | verts={:6} tris={:6}", t_road.as_secs_f64() * 1000.0, road.count_vertices(), mesh_tris(&road));
    println!("  overlay(20 hexes) : {:7.2} ms (uncached) | {:7.3} ms (cached) | verts={:6}", t_ov_small.as_secs_f64() * 1000.0, t_ov_small_cached.as_secs_f64() * 1000.0, ov_small_verts);
    println!("  overlay(full map) : {:7.2} ms (uncached) | {:7.2} ms (cached) | verts={:6} tris={:6}", t_ov_all.as_secs_f64() * 1000.0, t_ov_all_cached.as_secs_f64() * 1000.0, ov_all.count_vertices(), mesh_tris(&ov_all));
    println!("  pick_hex x500     : {:7.2} ms (uncached) | {:7.3} ms (cached, {:.4} ms/call, hits={}/{})", t_pick_500.as_secs_f64() * 1000.0, t_pick_cached_500.as_secs_f64() * 1000.0, t_pick_cached_500.as_secs_f64() * 1000.0 / 500.0, picked_hits, picked_cached);
    println!("  minimap bake      : {:7.2} ms (cold)     | {:7.3} ms (cached)", t_minimap.as_secs_f64() * 1000.0, t_minimap_cached.as_secs_f64() * 1000.0);
}

fn bench_bevy_app(name: &str, view: WorldView, detail: ModelDetail, msaa: MsaaLevel, shot_dir: Option<&Path>) {
    let assets = resolve_assets_dir(&None);
    let cfg = EngineConfig {
        width: 1600,
        height: 900,
        model_detail: detail,
        msaa,
        ..default()
    };
    let tick = Duration::from_secs_f64(1.0 / 60.0);

    let mut app = App::new();
    app.insert_resource(cfg.clone())
        .insert_resource(AssetRoot(assets.clone()))
        .insert_resource(PointerState::default())
        .insert_resource(ViewFrame { view: view.clone() })
        .insert_resource(ClearColor(Color::srgb_u8(8, 12, 17)))
        .insert_resource(HeadlessRender {
            width: cfg.width,
            height: cfg.height,
            frames: 1000,
            output: PathBuf::from("/tmp/unused.png"),
        })
        .insert_resource(DirtyCounters::default())
        .insert_resource(MeshStatsCache::default())
        .insert_resource(bevy::time::TimeUpdateStrategy::ManualDuration(tick))
        .add_plugins(
            DefaultPlugins
                .set(AssetPlugin {
                    file_path: assets.to_string_lossy().to_string(),
                    ..default()
                })
                .set(hexfield_render::device::render_plugin())
                .set(WindowPlugin {
                    primary_window: None,
                    exit_condition: ExitCondition::DontExit,
                    close_when_requested: false,
                })
                .disable::<WinitPlugin>(),
        )
        .init_state::<AppState>()
        .add_plugins(hexfield_render::app::EnginePlugin)
        .add_systems(PostUpdate, record_mesh_stats)
        .add_systems(Last, collect_dirty_and_visibility);
    hexfield_render::app::configure_gizmos(&mut app);

    let t_init = Instant::now();
    while app.plugins_state() == PluginsState::Adding {
        bevy::tasks::tick_global_task_pools_on_main_thread();
    }
    app.finish();
    app.cleanup();

    let target = make_offscreen_target(app.world_mut(), cfg.width, cfg.height);
    app.world_mut().insert_resource(RenderTargetImage(Some(target.clone())));
    app.world_mut().resource_mut::<NextState<AppState>>().set(AppState::InGame);

    // Frame 0..5: build scene + load templates + settle camera & badges
    let t_build_start = Instant::now();
    for _ in 0..8 {
        app.update();
    }
    let t_build = t_build_start.elapsed();
    let _ = t_init;

    // Inspect scene mesh breakdown by category
    let (terrain_entities, building_entities, decor_entities, unit_entities) = {
        let world = app.world_mut();
        let mut q = world.query::<(Entity, &Mesh3d, Option<&Name>, Option<&UnitVisual>)>();
        let mut t_cnt = 0usize;
        let mut d_cnt = 0usize;
        let mut u_cnt = 0usize;
        let mut other_cnt = 0usize;
        for (_, _, n, u) in q.iter(world) {
            if u.is_some() {
                u_cnt += 1;
            } else if let Some(nm) = n {
                if nm.as_str().starts_with("terrain-decor-") {
                    d_cnt += 1;
                } else {
                    t_cnt += 1;
                }
            } else {
                other_cnt += 1;
            }
        }
        (t_cnt, other_cnt, d_cnt, u_cnt)
    };

    // Wait for spawn animations to finish (~25 frames at 60Hz = 0.42s > 0.28s spawn_t)
    for _ in 0..30 {
        app.update();
    }

    // Mode 1: Idle Overview (full map)
    let mut times_overview = Vec::with_capacity(40);
    for _ in 0..40 {
        let t = Instant::now();
        app.update();
        times_overview.push(t.elapsed().as_secs_f64() * 1000.0);
    }
    print_camera_visibility_breakdown("Overview", app.world_mut());
    let c_overview = {
        let c = app.world().resource::<DirtyCounters>();
        (
            c.total_meshes,
            c.visible_meshes,
            c.total_verts,
            c.visible_verts,
            c.total_tris,
            c.visible_tris,
            c.double_sided_visible_tris,
            c.changed_transforms,
            c.changed_nodes,
            c.changed_unit_visuals,
            c.ui_nodes,
        )
    };

    if let Some(dir) = shot_dir {
        save_shot(&mut app, target.clone(), dir.join(format!("{name}_overview.png")));
    }

    // Mode 2: Zoomed-in Tactical View (distance = 85.0)
    {
        let mut rig = app.world_mut().resource_mut::<CameraRig>();
        rig.distance = 85.0;
        rig.target_distance = 85.0;
    }
    for _ in 0..10 {
        app.update();
    }
    let mut times_zoom = Vec::with_capacity(40);
    for _ in 0..40 {
        let t = Instant::now();
        app.update();
        times_zoom.push(t.elapsed().as_secs_f64() * 1000.0);
    }
    print_camera_visibility_breakdown("Zoomed-In", app.world_mut());
    let c_zoom = {
        let c = app.world().resource::<DirtyCounters>();
        (
            c.total_meshes,
            c.visible_meshes,
            c.total_verts,
            c.visible_verts,
            c.total_tris,
            c.visible_tris,
            c.double_sided_visible_tris,
            c.changed_transforms,
            c.changed_nodes,
            c.changed_unit_visuals,
        )
    };

    if let Some(dir) = shot_dir {
        save_shot(&mut app, target.clone(), dir.join(format!("{name}_zoom.png")));
    }

    // Mode 3: Active Camera Panning
    let mut times_pan = Vec::with_capacity(40);
    for i in 0..40 {
        {
            let mut rig = app.world_mut().resource_mut::<CameraRig>();
            rig.target_focus.x += if i % 2 == 0 { 3.5 } else { 2.5 };
        }
        let t = Instant::now();
        app.update();
        times_pan.push(t.elapsed().as_secs_f64() * 1000.0);
    }

    // Mode 4: Active Support-Aim Hovering (hover hex changes every frame!)
    let all_hexes: BTreeSet<Hex> = (0..view.map.rows)
        .flat_map(|r| (0..view.map.cols).map(move |c| hexmap::offset_to_axial(c, r)))
        .collect();
    {
        let mut vf = app.world_mut().resource_mut::<ViewFrame>();
        vf.view.interaction.support_aim = Some("artillery".into());
        vf.view.interaction.support_targets = all_hexes;
    }
    app.update();
    let mut times_support_hover = Vec::with_capacity(20);
    for i in 0..20 {
        let h = hexmap::offset_to_axial(10 + (i % 15), 10 + (i / 15));
        let blast: BTreeSet<Hex> = std::iter::once(h).chain(h.neighbors()).collect();
        {
            let mut vf = app.world_mut().resource_mut::<ViewFrame>();
            vf.view.interaction.hover = Some(h);
            vf.view.interaction.support_blast = blast;
        }
        let t = Instant::now();
        app.update();
        times_support_hover.push(t.elapsed().as_secs_f64() * 1000.0);
    }

    let stats = |v: &mut Vec<f64>| -> (f64, f64, f64) {
        v.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let mean = v.iter().sum::<f64>() / v.len() as f64;
        let p50 = v[v.len() / 2];
        let p95 = v[(v.len() * 95 / 100).min(v.len() - 1)];
        (mean, p50, p95)
    };
    let (ov_mean, ov_p50, ov_p95) = stats(&mut times_overview);
    let (zm_mean, zm_p50, zm_p95) = stats(&mut times_zoom);
    let (pn_mean, pn_p50, pn_p95) = stats(&mut times_pan);
    let (sh_mean, sh_p50, sh_p95) = stats(&mut times_support_hover);

    println!("\n=== [Bevy Full-Frame Bench] {name} (detail={detail:?}, msaa={msaa:?}) ===");
    println!("  Scene build + warmup (8f): {:7.2} ms", t_build.as_secs_f64() * 1000.0);
    println!("  Mesh entities breakdown  : total={} (decor_chunks={}, units={}, named_other={}, unnamed_bldg_terrain_children={})",
        c_overview.0, decor_entities, unit_entities, terrain_entities, building_entities);
    println!("  Total scene geometry     : verts={:<8} tris={:<8} ui_nodes={}", c_overview.2, c_overview.4, c_overview.10);
    println!("  [Overview]  visible      : meshes={:4}/{:<4} ({:5.1}%) | verts={:7}/{:<7} | tris={:7}/{:<7} ({:5.1}%) | double_sided_tris={}",
        c_overview.1, c_overview.0, 100.0 * c_overview.1 as f64 / c_overview.0.max(1) as f64,
        c_overview.3, c_overview.2,
        c_overview.5, c_overview.4, 100.0 * c_overview.5 as f64 / c_overview.4.max(1) as f64,
        c_overview.6);
    println!("  [Overview]  dirty/frame  : Transform={} | UI Node={} | UnitVisual={}",
        c_overview.7, c_overview.8, c_overview.9);
    println!("  [Overview]  frame time   : mean={:6.2} ms | p50={:6.2} ms | p95={:6.2} ms", ov_mean, ov_p50, ov_p95);
    println!("  [Zoomed-In] visible      : meshes={:4}/{:<4} ({:5.1}%) | verts={:7}/{:<7} | tris={:7}/{:<7} ({:5.1}%) | double_sided_tris={}",
        c_zoom.1, c_zoom.0, 100.0 * c_zoom.1 as f64 / c_zoom.0.max(1) as f64,
        c_zoom.3, c_zoom.2,
        c_zoom.5, c_zoom.4, 100.0 * c_zoom.5 as f64 / c_zoom.4.max(1) as f64,
        c_zoom.6);
    println!("  [Zoomed-In] dirty/frame  : Transform={} | UI Node={} | UnitVisual={}",
        c_zoom.7, c_zoom.8, c_zoom.9);
    println!("  [Zoomed-In] frame time   : mean={:6.2} ms | p50={:6.2} ms | p95={:6.2} ms", zm_mean, zm_p50, zm_p95);
    println!("  [Panning]   frame time   : mean={:6.2} ms | p50={:6.2} ms | p95={:6.2} ms", pn_mean, pn_p50, pn_p95);
    println!("  [SuppHover] frame time   : mean={:6.2} ms | p50={:6.2} ms | p95={:6.2} ms", sh_mean, sh_p50, sh_p95);
    let _ = WorldAssets::from_world;
}

fn print_camera_visibility_breakdown(label: &str, world: &mut World) {
    use bevy::render::primitives::Aabb;
    use bevy::render::view::{VisibleEntities, VisibilityClass};
    use hexfield_render::camera::MainCamera;
    use hexfield_render::world::units::TurretPivot;
    use hexfield_render::world::KeypointVisual;

    let mut cam_q = world.query_filtered::<(&VisibleEntities, &GlobalTransform, &Camera), With<MainCamera>>();
    let mut cam_vis_set = std::collections::HashSet::new();
    let mut cam_pos = Vec3::ZERO;
    if let Ok((vis, gt, _)) = cam_q.single(world) {
        cam_pos = gt.translation();
        for entities in vis.entities.values() {
            for &e in entities {
                cam_vis_set.insert(e);
            }
        }
    }

    let mut all_cams_q = world.query::<(Entity, &VisibleEntities, Option<&MainCamera>, Option<&Camera2d>)>();
    let mut cam_summaries = Vec::new();
    for (e, ve, is_main, is_2d) in all_cams_q.iter(world) {
        let count: usize = ve.entities.values().map(|v| v.len()).sum();
        cam_summaries.push(format!("{:?}(main={},2d={})={}", e, is_main.is_some(), is_2d.is_some(), count));
    }

    #[derive(Default)]
    struct Cat {
        total: usize,
        vis: usize,
        no_aabb: usize,
        total_tris: usize,
        vis_tris: usize,
        vis_verts: usize,
    }
    let mut cats: BTreeMap<&'static str, Cat> = BTreeMap::new();

    let mut mesh_q = world.query::<(
        Entity,
        &Mesh3d,
        Option<&Name>,
        Option<&UnitVisual>,
        Option<&TurretPivot>,
        Option<&KeypointVisual>,
        Option<&Aabb>,
        Option<&VisibilityClass>,
    )>();
    // Collect entity info first to avoid borrow conflict with Assets<Mesh>
    let items: Vec<_> = mesh_q
        .iter(world)
        .map(|(e, m, name, u, t, kp, aabb, vc)| {
            let cat = if u.is_some() {
                "unit_body"
            } else if t.is_some() {
                "unit_turret"
            } else if kp.is_some() {
                "keypoint"
            } else if let Some(n) = name {
                let s = n.as_str();
                if s.starts_with("terrain-opaque-") {
                    "terrain_opaque"
                } else if s.starts_with("terrain-decor-") {
                    "decor_chunk"
                } else if s.starts_with("buildings-") {
                    "building_chunk"
                } else if s.starts_with("terrain-ground-") {
                    "terrain_chunk"
                } else if s.starts_with("terrain-grid-") {
                    "grid_chunk"
                } else {
                    "map_other"
                }
            } else {
                "misc"
            };
            (e, m.0.clone(), cat, aabb.is_some(), vc.is_some())
        })
        .collect();
    let meshes = world.resource::<Assets<Mesh>>();
    let mesh_cache = world.resource::<MeshStatsCache>();
    for (e, handle, cat, has_aabb, _has_vc) in items {
        let entry = cats.entry(cat).or_default();
        entry.total += 1;
        if !has_aabb {
            entry.no_aabb += 1;
        }
        let (verts, tris) = meshes
            .get(&handle)
            .map(|m| (m.count_vertices(), mesh_tris(m)))
            .or_else(|| mesh_cache.0.get(&handle.id()).copied())
            .unwrap_or((0, 0));
        entry.total_tris += tris;
        if cam_vis_set.contains(&e) {
            entry.vis += 1;
            entry.vis_tris += tris;
            entry.vis_verts += verts;
        }
    }
    println!("  [{label}] cam_pos={cam_pos:.1} | cameras: {}", cam_summaries.join(", "));
    for (cat, c) in &cats {
        println!(
            "    {:20}: vis={:4}/{:<4} (no_aabb={:3}) | vis_tris={:9}/{:<9} | vis_verts={:9}",
            cat, c.vis, c.total, c.no_aabb, c.vis_tris, c.total_tris, c.vis_verts
        );
    }
}

fn save_shot(app: &mut App, target: Handle<Image>, path: PathBuf) {
    use bevy::render::view::screenshot::{save_to_disk, Capturing, Screenshot};
    if let Some(p) = path.parent() {
        let _ = std::fs::create_dir_all(p);
    }
    app.world_mut()
        .spawn(Screenshot::image(target))
        .observe(save_to_disk(path.clone()));
    for _ in 0..30 {
        app.update();
        let mut q = app.world_mut().query_filtered::<Entity, With<Capturing>>();
        if q.iter(app.world()).next().is_none() {
            break;
        }
    }
    // extra frames to ensure disk flush
    for _ in 0..5 {
        app.update();
    }
    println!("  Saved screenshot: {}", path.display());
}

fn bench_interaction(city_view: WorldView, detail: ModelDetail, msaa: MsaaLevel) {
    println!("\n=== INTERACTION BENCHMARK (detail={detail:?}, msaa={msaa:?}) ===");

    // 1. CPU badge rasterization benchmark on real HVM models
    {
        use hexfield_render::badges::{BadgeAssets, BadgeIcons};
        use hexfield_render::registry::{ModelCache, ModelRegistry, TemplateSet, UnitModel};
        use hexfield_render::world::models::{badge_icons, figures, register_military_models, vehicle_assets};
        use std::sync::Arc;

        let root = resolve_assets_dir(&None);
        let figs = Arc::new(figures::FigureLibrary::load(&root));
        let mut registry = ModelRegistry::default();
        register_military_models(&mut registry, figs);
        let mut icons = BadgeIcons::default();
        badge_icons::register_badge_icons(&mut icons);

        let mut meshes = Assets::<Mesh>::default();
        let mut images = Assets::<Image>::default();
        let mut cache = ModelCache::default();
        let dir = root.join("models/vehicles");
        let templates = vehicle_assets::load_all(&dir);
        let rotor_catalog: vehicle_assets::Rotors =
            hexfield_render::world::models::read_bindings(&dir, "rotors.json");
        for ((name, faction), template) in templates {
            let vehicle_assets::VehicleTemplate {
                body_full,
                turret_full,
                body,
                turret,
                turret_pivot,
                height,
                uses_simplified,
            } = template;
            let rotors = vehicle_assets::build_rotors(&rotor_catalog, &name, faction, &mut meshes);
            let mut make = |body: Mesh, turret: Option<Mesh>, rotors: Vec<hexfield_render::registry::RotorSpec>| UnitModel {
                muzzle: None,
                body: meshes.add(body),
                turret: turret.map(|m| meshes.add(m)),
                turret_pivot,
                rotors,
                height,
                foot: false,
            };
            let full = make(body_full, turret_full, rotors.clone());
            let opt = if uses_simplified {
                make(body, turret, rotors)
            } else {
                full.clone()
            };
            cache.insert_templates(
                &name,
                faction,
                TemplateSet {
                    full,
                    near: opt.clone(),
                    far: opt,
                },
            );
        }

        let sides = SideStyle::default_palette();
        let mut badges = BadgeAssets::default();
        let test_units = [
            ("Tank", 0u8, 0u8),
            ("Tank", 1, 1),
            ("HeavyTank", 1, 1),
            ("Ifv", 1, 1),
            ("Truck", 1, 1),
            ("AaLauncher", 1, 1),
            ("AttackHeli", 0, 0),
        ];
        let mut total_ms = 0.0f64;
        let mut max_ms = 0.0f64;
        for (name, side, faction) in test_units {
            let t0 = Instant::now();
            let _ = badges.get(
                name, side, faction, detail, &sides, &icons, &registry, &mut cache, &mut meshes, &mut images,
            );
            let ms = t0.elapsed().as_secs_f64() * 1000.0;
            total_ms += ms;
            max_ms = max_ms.max(ms);
            println!("  badge {name:12} (side={side}, fac={faction}): {ms:7.2} ms");
        }
        println!("  badges total (7 units): {total_ms:7.2} ms | max single: {max_ms:7.2} ms");
    }

    // 2. WorldView serde round-trip benchmark
    {
        let json_str = serde_json::to_string(&city_view).expect("serialize WorldView");
        let n = 20;
        let t0 = Instant::now();
        for _ in 0..n {
            let _: WorldView = serde_json::from_str(&json_str).expect("deserialize WorldView");
        }
        let avg_ms = t0.elapsed().as_secs_f64() * 1000.0 / n as f64;
        println!("  WorldView serde_json::from_str (51x42, {} KB): {avg_ms:6.2} ms/call", json_str.len() / 1024);
    }

    // 3. Full Bevy frame benchmark: camera zoom across LOD + unit placement in deploy mode
    let mut deploy_view = city_view.clone();
    deploy_view.units.clear();
    deploy_view.air_units.clear();
    deploy_view.interaction.deploy_cells = (0..10)
        .flat_map(|r| (0..10).map(move |c| hexmap::offset_to_axial(c, r)))
        .collect();

    let cfg = EngineConfig {
        width: 1280,
        height: 720,
        model_detail: detail,
        msaa,
        shadows: false,
        perf_debug: false,
        fps_cap: 0,
        ..default()
    };
    let assets = resolve_assets_dir(&None);
    let mut app = App::new();
    app.insert_resource(cfg.clone())
        .insert_resource(AssetRoot(assets.clone()))
        .insert_resource(ClearColor(Color::srgb_u8(8, 12, 17)))
        .add_plugins(
            DefaultPlugins
                .set(AssetPlugin {
                    file_path: assets.to_string_lossy().to_string(),
                    ..default()
                })
                .set(hexfield_render::device::render_plugin())
                .set(WindowPlugin {
                    primary_window: None,
                    exit_condition: ExitCondition::DontExit,
                    ..default()
                })
                .disable::<WinitPlugin>(),
        )
        .init_state::<AppState>()
        .add_plugins(hexfield_render::app::EnginePlugin);

    let mut image = Image::new_fill(
        bevy::render::render_resource::Extent3d {
            width: cfg.width,
            height: cfg.height,
            depth_or_array_layers: 1,
        },
        bevy::render::render_resource::TextureDimension::D2,
        &[0, 0, 0, 255],
        bevy::render::render_resource::TextureFormat::Bgra8UnormSrgb,
        bevy::asset::RenderAssetUsages::default(),
    );
    image.texture_descriptor.usage =
        bevy::render::render_resource::TextureUsages::TEXTURE_BINDING
            | bevy::render::render_resource::TextureUsages::COPY_DST
            | bevy::render::render_resource::TextureUsages::COPY_SRC
            | bevy::render::render_resource::TextureUsages::RENDER_ATTACHMENT;
    let target = app.world_mut().resource_mut::<Assets<Image>>().add(image);
    app.insert_resource(RenderTargetImage(Some(target)))
        .insert_resource(HeadlessRender {
            width: cfg.width,
            height: cfg.height,
            frames: 1,
            output: PathBuf::new(),
        })
        .insert_resource(ViewFrame::new(deploy_view))
        .insert_resource(PointerState::default())
        .insert_resource(NextState::Pending(AppState::InGame));

    while app.plugins_state() == PluginsState::Adding {
        std::thread::sleep(Duration::from_millis(5));
    }
    app.finish();
    app.cleanup();
    for _ in 0..8 {
        app.update();
    }

    // Measure placing 8 distinct unit types (first-time badges + meshes + highlights)
    let placements = [
        ("Tank", 0u8, 0u8, false, false),
        ("HeavyTank", 1, 1, false, false),
        ("Ifv", 1, 1, false, false),
        ("Truck", 1, 1, false, false),
        ("AaLauncher", 1, 1, false, false),
        ("AttackHeli", 0, 0, true, false),
        ("InfantrySquad", 0, 0, false, true),
        ("Tank", 0, 0, false, false), // repeat type
    ];
    let mut place_spikes = Vec::new();
    for (idx, (model, side, faction, air, foot)) in placements.iter().enumerate() {
        let h = hexmap::offset_to_axial((idx as i32) + 1, 2);
        {
            let mut vf = app.world_mut().resource_mut::<ViewFrame>();
            vf.view.revision += 1;
            let u = UnitView {
                model: (*model).to_string(),
                variant: String::new(),
                side: *side,
                faction: *faction,
                pos: h,
                label: format!("P{idx}"),
                hp: if *foot { 4 } else { 3 },
                max_hp: if *foot { 4 } else { 3 },
                actions_left: 2,
                foot: *foot,
                air: *air,
                deployed: false,
                rooftop: false,
                suppressed: false,
                display_suppression: 0,
                missile_mode: false,
                aa_mode: false,
                visible: true,
                passengers: Vec::new(),
                height: 0.0,
                hover: if *air { 7.7 } else { 0.0 },
                squad_weapon: String::new(),
            };
            if *air {
                vf.view.air_units.insert(h, u);
            } else {
                vf.view.units.insert(h, u);
            }
        }
        // Frame 1 spawns unit + BadgeRequest; Frame 2 runs fulfill_requests!
        let t1 = Instant::now();
        app.update();
        let ms1 = t1.elapsed().as_secs_f64() * 1000.0;
        let t2 = Instant::now();
        app.update();
        let ms2 = t2.elapsed().as_secs_f64() * 1000.0;
        let peak = ms1.max(ms2);
        place_spikes.push(peak);
        println!("  place #{idx} {model:14} (side={side},fac={faction}): f1={ms1:6.2} ms, f2(badge)={ms2:6.2} ms, peak={peak:6.2} ms");
    }
    let max_place = place_spikes.iter().copied().fold(0.0f64, f64::max);
    let avg_place = place_spikes.iter().sum::<f64>() / place_spikes.len() as f64;
    println!("  placement peak={max_place:.2} ms | avg peak={avg_place:.2} ms");

    // Populate all units from city_view and measure camera zoom + pan across LOD boundary
    {
        let mut vf = app.world_mut().resource_mut::<ViewFrame>();
        vf.view.units = city_view.units;
        vf.view.air_units = city_view.air_units;
        vf.view.revision += 1;
    }
    for _ in 0..10 {
        app.update();
    }

    let mut zoom_times = Vec::new();
    for step in 0..40 {
        let dist = 210.0 - (step as f32) * 3.8; // sweeps 210 -> 58 across LOD thresholds
        {
            let mut rig = app.world_mut().resource_mut::<CameraRig>();
            rig.target_distance = dist;
            rig.distance = dist;
            rig.target_focus.x += 1.8;
            rig.focus.x += 1.8;
        }
        let t0 = Instant::now();
        app.update();
        zoom_times.push(t0.elapsed().as_secs_f64() * 1000.0);
    }
    zoom_times.sort_by(|a, b| a.total_cmp(b));
    let z_avg = zoom_times.iter().sum::<f64>() / zoom_times.len() as f64;
    let z_p95 = zoom_times[(zoom_times.len() * 95 / 100).min(zoom_times.len() - 1)];
    let z_max = *zoom_times.last().unwrap();
    println!("  camera pan+zoom 40 frames (147 units): avg={z_avg:6.2} ms | p95={z_p95:6.2} ms | max={z_max:6.2} ms");
}

fn build_stress_hud_tree(unit_count: usize, fps_tick: u32) -> hexfield_render::ui::UiTree {
    use hexfield_render::ui::{TextSpec, UiKind, UiNode, UiStyle, UiTree, UiVal};
    let mut unit_rows = Vec::with_capacity(unit_count + 1);
    unit_rows.push(UiNode {
        kind: UiKind::Text,
        id: Some("unit_list_count".into()),
        text: Some(TextSpec {
            content: format!("我方单位 {unit_count}"),
            font_size: Some(12.0),
            ..default()
        }),
        ..default()
    });
    for i in 0..unit_count.min(75) {
        unit_rows.push(UiNode {
            kind: UiKind::Button,
            id: Some(format!("unit_row_{i}")),
            style: UiStyle {
                width: Some(UiVal::Percent(100.0)),
                flex_direction: Some("row".into()),
                justify_content: Some("space_between".into()),
                ..default()
            },
            children: vec![
                UiNode {
                    kind: UiKind::Text,
                    id: Some(format!("unit_row_name_{i}")),
                    text: Some(TextSpec {
                        content: format!("M1A2 坦克 #{i}"),
                        font_size: Some(11.0),
                        ..default()
                    }),
                    ..default()
                },
                UiNode {
                    kind: UiKind::Text,
                    id: Some(format!("unit_row_hp_{i}")),
                    text: Some(TextSpec {
                        content: "3/3  2/2".into(),
                        font_size: Some(10.0),
                        ..default()
                    }),
                    ..default()
                },
            ],
            ..default()
        });
    }
    UiTree {
        root: UiNode {
            kind: UiKind::Node,
            id: Some("hud_root".into()),
            style: UiStyle {
                position_type: Some("absolute".into()),
                width: Some(UiVal::Percent(100.0)),
                height: Some(UiVal::Percent(100.0)),
                ..default()
            },
            children: vec![
                UiNode {
                    kind: UiKind::Node,
                    id: Some("topbar".into()),
                    style: UiStyle {
                        position_type: Some("absolute".into()),
                        top: Some(UiVal::Px(0.0)),
                        left: Some(UiVal::Px(0.0)),
                        width: Some(UiVal::Percent(100.0)),
                        height: Some(UiVal::Px(56.0)),
                        flex_direction: Some("row".into()),
                        justify_content: Some("space_between".into()),
                        ..default()
                    },
                    children: vec![UiNode {
                        kind: UiKind::Node,
                        id: Some("topbar_left".into()),
                        style: UiStyle {
                            flex_direction: Some("row".into()),
                            ..default()
                        },
                        children: vec![
                            UiNode {
                                kind: UiKind::Text,
                                id: Some("hud_title".into()),
                                text: Some(TextSpec {
                                    content: "矛头部队".into(),
                                    font_size: Some(19.0),
                                    ..default()
                                }),
                                ..default()
                            },
                            UiNode {
                                kind: UiKind::Text,
                                id: Some("text_fps".into()),
                                text: Some(TextSpec {
                                    content: format!("{} FPS", 60 + (fps_tick % 5)),
                                    font_size: Some(11.0),
                                    ..default()
                                }),
                                ..default()
                            },
                        ],
                        ..default()
                    }],
                    ..default()
                },
                UiNode {
                    kind: UiKind::Node,
                    id: Some("minimap_panel".into()),
                    style: UiStyle {
                        position_type: Some("absolute".into()),
                        right: Some(UiVal::Px(16.0)),
                        top: Some(UiVal::Px(72.0)),
                        width: Some(UiVal::Px(300.0)),
                        flex_direction: Some("column".into()),
                        ..default()
                    },
                    children: vec![UiNode {
                        kind: UiKind::Minimap,
                        id: Some("minimap".into()),
                        style: UiStyle {
                            width: Some(UiVal::Px(282.0)),
                            height: Some(UiVal::Px(148.0)),
                            ..default()
                        },
                        ..default()
                    }],
                    ..default()
                },
                UiNode {
                    kind: UiKind::Node,
                    id: Some("unit_list".into()),
                    style: UiStyle {
                        position_type: Some("absolute".into()),
                        right: Some(UiVal::Px(16.0)),
                        top: Some(UiVal::Px(292.0)),
                        width: Some(UiVal::Px(300.0)),
                        height: Some(UiVal::Px(410.0)),
                        flex_direction: Some("column".into()),
                        ..default()
                    },
                    children: unit_rows,
                    ..default()
                },
            ],
            ..default()
        },
    }
}

fn bench_orbit_zoom(
    label: &str,
    view: WorldView,
    detail: ModelDetail,
    msaa: MsaaLevel,
    shadows: bool,
    frames: usize,
) {
    let unit_count = view.units.len() + view.air_units.len();
    let cfg = EngineConfig {
        width: 1600,
        height: 900,
        model_detail: detail,
        msaa,
        shadows,
        perf_debug: false,
        fps_cap: 0,
        ..default()
    };
    let assets = resolve_assets_dir(&None);
    let mut app = App::new();
    app.insert_resource(cfg.clone())
        .insert_resource(AssetRoot(assets.clone()))
        .insert_resource(ClearColor(Color::srgb_u8(8, 12, 17)))
        .add_plugins(
            DefaultPlugins
                .set(hexfield_render::app::thermal_task_pool_plugin())
                .set(AssetPlugin {
                    file_path: assets.to_string_lossy().to_string(),
                    ..default()
                })
                .set(hexfield_render::device::render_plugin())
                .set(WindowPlugin {
                    primary_window: None,
                    exit_condition: ExitCondition::DontExit,
                    ..default()
                })
                .disable::<WinitPlugin>(),
        )
        .init_state::<AppState>()
        .add_plugins(hexfield_render::app::EnginePlugin)
        .init_resource::<MeshStatsCache>()
        .add_systems(PostUpdate, record_mesh_stats);
    hexfield_render::app::configure_low_cpu_schedules(&mut app);

    let mut image = Image::new_fill(
        bevy::render::render_resource::Extent3d {
            width: cfg.width,
            height: cfg.height,
            depth_or_array_layers: 1,
        },
        bevy::render::render_resource::TextureDimension::D2,
        &[0, 0, 0, 255],
        bevy::render::render_resource::TextureFormat::Bgra8UnormSrgb,
        bevy::asset::RenderAssetUsages::default(),
    );
    image.texture_descriptor.usage =
        bevy::render::render_resource::TextureUsages::TEXTURE_BINDING
            | bevy::render::render_resource::TextureUsages::COPY_DST
            | bevy::render::render_resource::TextureUsages::COPY_SRC
            | bevy::render::render_resource::TextureUsages::RENDER_ATTACHMENT;
    let target = app.world_mut().resource_mut::<Assets<Image>>().add(image);
    let base_center = hexfield_render::world::terrain::map_center(&view.map);

    app.insert_resource(RenderTargetImage(Some(target)))
        .insert_resource(HeadlessRender {
            width: cfg.width,
            height: cfg.height,
            frames: 1,
            output: PathBuf::new(),
        })
        .insert_resource(ViewFrame::new(view))
        .insert_resource(PointerState::default())
        .insert_resource(NextState::Pending(AppState::InGame));

    while app.plugins_state() == PluginsState::Adding {
        std::thread::sleep(Duration::from_millis(5));
    }
    app.finish();
    app.cleanup();

    // Inject full HUD tree (topbar + minimap + 75-row unit list)
    {
        let mut uf = app.world_mut().resource_mut::<hexfield_render::ui::UiFrame>();
        uf.tree = Some(build_stress_hud_tree(unit_count, 0));
        uf.revision = 1;
    }

    // Warmup: let HVM templates, badges, HUD, and GPU pipelines settle
    for _ in 0..20 {
        app.update();
    }

    // Check GPU render adapter info
    let gpu_name = app
        .world()
        .get_resource::<bevy::render::renderer::RenderAdapterInfo>()
        .map(|a| format!("{} ({:?})", a.name, a.device_type))
        .unwrap_or_else(|| "unknown".into());

    // Measure continuous orbit (full 360°+ yaw) + pitch oscillation + back-and-forth zoom (55m <-> 260m)
    let mut times_ms = Vec::with_capacity(frames);
    let mut over_16_67 = 0usize;
    let mut over_12 = 0usize;
    let mut worst_frame = (0usize, 0.0f64, 0.0f32, 0.0f32);
    let t_wall = Instant::now();

    for f in 0..frames {
        let phase = f as f32 / frames as f32;
        let yaw = phase * std::f32::consts::TAU * 2.0; // 2 full 360° rotations
        // Back-and-forth zoom 3 full cycles between 55m (close-up) and 260m (full overview)
        let zoom_wave = 0.5 - 0.5 * (phase * std::f32::consts::TAU * 3.0).cos();
        let dist = 55.0 + zoom_wave * 205.0;
        let pitch = 0.55 + 0.55 * (0.5 + 0.5 * (phase * std::f32::consts::TAU * 1.5).sin());
        let focus = base_center
            + Vec2::new(
                (phase * std::f32::consts::TAU).sin() * 35.0,
                (phase * std::f32::consts::TAU).cos() * 25.0,
            );
        {
            let mut rig = app.world_mut().resource_mut::<CameraRig>();
            rig.yaw = yaw;
            rig.target_yaw = yaw;
            rig.distance = dist;
            rig.target_distance = dist;
            rig.pitch = pitch;
            rig.target_pitch = pitch;
            rig.focus = focus;
            rig.target_focus = focus;
        }
        // Simulate 0.5s HUD FPS text update every 30 frames
        if f > 0 && f % 30 == 0 {
            let mut uf = app.world_mut().resource_mut::<hexfield_render::ui::UiFrame>();
            uf.tree = Some(build_stress_hud_tree(unit_count, (f / 30) as u32));
            uf.revision += 1;
        }
        let t0 = Instant::now();
        app.update();
        let ms = t0.elapsed().as_secs_f64() * 1000.0;
        times_ms.push(ms);
        if ms > 16.67 {
            over_16_67 += 1;
        }
        if ms > 12.0 {
            over_12 += 1;
        }
        if ms > worst_frame.1 {
            worst_frame = (f, ms, dist, yaw);
        }
    }
    let total_wall_ms = t_wall.elapsed().as_secs_f64() * 1000.0;
    let mut sorted = times_ms.clone();
    sorted.sort_by(|a, b| a.total_cmp(b));
    let avg = times_ms.iter().sum::<f64>() / frames as f64;
    let p50 = sorted[frames / 2];
    let p95 = sorted[(frames * 95 / 100).min(frames - 1)];
    let p99 = sorted[(frames * 99 / 100).min(frames - 1)];
    let max = *sorted.last().unwrap();
    let fps_avg = 1000.0 / avg;
    let fps_p99 = 1000.0 / p99;
    let fps_min = 1000.0 / max;
    let pct_60 = (frames - over_16_67) as f64 * 100.0 / frames as f64;

    println!("\n=== ORBIT+ZOOM 60FPS STRESS [{label}] ===");
    println!("  GPU: {gpu_name} | 1600x900 | detail={detail:?} | msaa={msaa:?} | shadows={shadows} | units={unit_count} | frames={frames}");
    println!("  wall={total_wall_ms:.1} ms | avg={avg:.2} ms ({fps_avg:.1} FPS) | p50={p50:.2} ms | p95={p95:.2} ms | p99={p99:.2} ms ({fps_p99:.1} FPS) | max={max:.2} ms ({fps_min:.1} FPS)");
    println!("  <=16.67ms (60 FPS): {}/{} ({pct_60:.1}%) | >12ms: {over_12} | worst frame #{} = {:.2} ms @ dist={:.1}m yaw={:.2}",
        frames - over_16_67, frames, worst_frame.0, worst_frame.1, worst_frame.2, worst_frame.3);

    // Dump visibility stats at close (60m) and far (240m)
    for (tag, d) in [("near_60m", 60.0f32), ("far_240m", 240.0f32)] {
        {
            let mut rig = app.world_mut().resource_mut::<CameraRig>();
            rig.distance = d;
            rig.target_distance = d;
            rig.focus = base_center;
            rig.target_focus = base_center;
        }
        for _ in 0..8 {
            app.update();
        }
        print_camera_visibility_breakdown(tag, app.world_mut());
    }
}

#[cfg(unix)]
#[repr(C)]
struct Timeval {
    tv_sec: i64,
    tv_usec: i64,
}

#[cfg(unix)]
#[repr(C)]
struct Rusage {
    ru_utime: Timeval,
    ru_stime: Timeval,
    _pad: [i64; 14],
}

#[cfg(unix)]
extern "C" {
    fn getrusage(who: i32, usage: *mut Rusage) -> i32;
}

#[derive(Clone, Copy, Default)]
struct ProcCpuSample {
    user_ms: f64,
    sys_ms: f64,
    threads: usize,
    vol_ctxt: u64,
    nonvol_ctxt: u64,
}

fn sample_proc_cpu() -> ProcCpuSample {
    let mut s = ProcCpuSample::default();
    #[cfg(unix)]
    unsafe {
        let mut ru = std::mem::zeroed::<Rusage>();
        if getrusage(0 /* RUSAGE_SELF */, &mut ru) == 0 {
            s.user_ms = ru.ru_utime.tv_sec as f64 * 1000.0 + ru.ru_utime.tv_usec as f64 / 1000.0;
            s.sys_ms = ru.ru_stime.tv_sec as f64 * 1000.0 + ru.ru_stime.tv_usec as f64 / 1000.0;
        }
    }
    if let Ok(text) = std::fs::read_to_string("/proc/self/status") {
        for line in text.lines() {
            if let Some(v) = line.strip_prefix("Threads:") {
                s.threads = v.trim().parse().unwrap_or(0);
            } else if let Some(v) = line.strip_prefix("voluntary_ctxt_switches:") {
                s.vol_ctxt = v.trim().parse().unwrap_or(0);
            } else if let Some(v) = line.strip_prefix("nonvoluntary_ctxt_switches:") {
                s.nonvol_ctxt = v.trim().parse().unwrap_or(0);
            }
        }
    }
    s
}

#[derive(Resource, Default)]
struct CpuProfileCounters {
    frames: usize,
    changed_tf: usize,
    changed_gtf: usize,
    changed_node: usize,
    changed_unit: usize,
    total_entities: usize,
    mesh_entities: usize,
    ui_nodes: usize,
}

fn record_cpu_profile_counters(
    mut cnt: ResMut<CpuProfileCounters>,
    all_e: Query<Entity>,
    meshes: Query<(), With<Mesh3d>>,
    nodes: Query<(), With<Node>>,
    ch_tf: Query<(), Changed<Transform>>,
    ch_gtf: Query<(), Changed<GlobalTransform>>,
    ch_node: Query<(), Changed<Node>>,
    ch_unit: Query<(), Changed<UnitVisual>>,
) {
    cnt.frames += 1;
    cnt.changed_tf += ch_tf.iter().count();
    cnt.changed_gtf += ch_gtf.iter().count();
    cnt.changed_node += ch_node.iter().count();
    cnt.changed_unit += ch_unit.iter().count();
    cnt.total_entities = all_e.iter().count();
    cnt.mesh_entities = meshes.iter().count();
    cnt.ui_nodes = nodes.iter().count();
}

fn bench_cpu_profile(
    label: &str,
    view: WorldView,
    detail: ModelDetail,
    msaa: MsaaLevel,
    shadows: bool,
    frames: usize,
    compute_threads: Option<usize>,
    no_pipelined: bool,
    single_exec: bool,
) {
    let unit_count = view.units.len() + view.air_units.len();
    let cfg = EngineConfig {
        width: 1600,
        height: 900,
        model_detail: detail,
        msaa,
        shadows,
        perf_debug: false,
        fps_cap: 0,
        ..default()
    };
    let assets = resolve_assets_dir(&None);
    let mut app = App::new();
    let mut plugins = DefaultPlugins
        .set(hexfield_render::app::thermal_task_pool_plugin())
        .set(AssetPlugin {
            file_path: assets.to_string_lossy().to_string(),
            ..default()
        })
        .set(hexfield_render::device::render_plugin())
        .set(WindowPlugin {
            primary_window: None,
            exit_condition: ExitCondition::DontExit,
            ..default()
        })
        .disable::<WinitPlugin>();
    if let Some(n) = compute_threads {
        plugins = plugins.set(TaskPoolPlugin {
            task_pool_options: TaskPoolOptions {
                min_total_threads: n + 2,
                max_total_threads: n + 2,
                io: bevy::app::TaskPoolThreadAssignmentPolicy {
                    min_threads: 1,
                    max_threads: 1,
                    percent: 0.0,
                    on_thread_spawn: None,
                    on_thread_destroy: None,
                },
                async_compute: bevy::app::TaskPoolThreadAssignmentPolicy {
                    min_threads: 1,
                    max_threads: 1,
                    percent: 0.0,
                    on_thread_spawn: None,
                    on_thread_destroy: None,
                },
                compute: bevy::app::TaskPoolThreadAssignmentPolicy {
                    min_threads: n,
                    max_threads: n,
                    percent: 1.0,
                    on_thread_spawn: None,
                    on_thread_destroy: None,
                },
            },
        });
    }
    if no_pipelined {
        plugins = plugins.disable::<bevy::render::pipelined_rendering::PipelinedRenderingPlugin>();
    }
    app.insert_resource(cfg.clone())
        .insert_resource(AssetRoot(assets.clone()))
        .insert_resource(ClearColor(Color::srgb_u8(8, 12, 17)))
        .add_plugins(plugins)
        .init_state::<AppState>()
        .add_plugins(hexfield_render::app::EnginePlugin)
        .init_resource::<CpuProfileCounters>()
        .add_systems(Last, record_cpu_profile_counters);
    if single_exec || compute_threads.is_none() {
        hexfield_render::app::configure_low_cpu_schedules(&mut app);
    }

    let mut image = Image::new_fill(
        bevy::render::render_resource::Extent3d {
            width: cfg.width,
            height: cfg.height,
            depth_or_array_layers: 1,
        },
        bevy::render::render_resource::TextureDimension::D2,
        &[0, 0, 0, 255],
        bevy::render::render_resource::TextureFormat::Bgra8UnormSrgb,
        bevy::asset::RenderAssetUsages::default(),
    );
    image.texture_descriptor.usage =
        bevy::render::render_resource::TextureUsages::TEXTURE_BINDING
            | bevy::render::render_resource::TextureUsages::COPY_DST
            | bevy::render::render_resource::TextureUsages::COPY_SRC
            | bevy::render::render_resource::TextureUsages::RENDER_ATTACHMENT;
    let target = app.world_mut().resource_mut::<Assets<Image>>().add(image);
    let base_center = hexfield_render::world::terrain::map_center(&view.map);

    app.insert_resource(RenderTargetImage(Some(target)))
        .insert_resource(HeadlessRender {
            width: cfg.width,
            height: cfg.height,
            frames: 1,
            output: PathBuf::new(),
        })
        .insert_resource(ViewFrame::new(view))
        .insert_resource(PointerState::default())
        .insert_resource(NextState::Pending(AppState::InGame));

    while app.plugins_state() == PluginsState::Adding {
        std::thread::sleep(Duration::from_millis(5));
    }
    app.finish();
    app.cleanup();

    {
        let mut uf = app.world_mut().resource_mut::<hexfield_render::ui::UiFrame>();
        uf.tree = Some(build_stress_hud_tree(unit_count, 0));
        uf.revision = 1;
    }

    // Warmup & let unit spawn scale (0.28s) / camera settle
    let warmup_start = Instant::now();
    for i in 0..240 {
        app.update();
        if i >= 40 && warmup_start.elapsed() >= Duration::from_millis(320) {
            break;
        }
    }

    let gpu_name = app
        .world()
        .get_resource::<bevy::render::renderer::RenderAdapterInfo>()
        .map(|a| format!("{} ({:?})", a.name, a.device_type))
        .unwrap_or_else(|| "unknown".into());

    println!("\n=== CPU THERMAL PROFILE [{label}] ===");
    println!("  GPU: {gpu_name} | 1600x900 | detail={detail:?} | msaa={msaa:?} | shadows={shadows} | units={unit_count}");

    // 1) Idle battle (stationary camera, stationary ground units, hovering helis if any)
    {
        *app.world_mut().resource_mut::<CpuProfileCounters>() = CpuProfileCounters::default();
        let c0 = sample_proc_cpu();
        let t0 = Instant::now();
        for _ in 0..frames {
            app.update();
        }
        let wall_ms = t0.elapsed().as_secs_f64() * 1000.0;
        let c1 = sample_proc_cpu();
        let user_ms = (c1.user_ms - c0.user_ms).max(0.0);
        let sys_ms = (c1.sys_ms - c0.sys_ms).max(0.0);
        let cpu_ms = user_ms + sys_ms;
        let cpu_per_frame = cpu_ms / frames as f64;
        let wall_per_frame = wall_ms / frames as f64;
        let core_pct_60fps = cpu_per_frame * 60.0 / 10.0; // % of 1 full CPU core at 60 FPS
        let vol_pf = (c1.vol_ctxt.saturating_sub(c0.vol_ctxt)) as f64 / frames as f64;
        let nonvol_pf = (c1.nonvol_ctxt.saturating_sub(c0.nonvol_ctxt)) as f64 / frames as f64;
        let cnt = app.world().resource::<CpuProfileCounters>();
        let n = cnt.frames.max(1) as f64;
        println!(
            "  [IDLE {frames}f] wall={wall_per_frame:.2} ms/f | total_cpu={cpu_per_frame:.2} ms/f (user={:.2}, sys={:.2}) => @60FPS={core_pct_60fps:.1}% of 1 core | threads={} | ctxt_sw/f={vol_pf:.1}v+{nonvol_pf:.1}nv",
            user_ms / frames as f64,
            sys_ms / frames as f64,
            c1.threads,
        );
        println!(
            "    entities={} (mesh={}, ui_nodes={}) | dirty/f: tf={:.1}, gtf={:.1}, node={:.1}, unit={:.1}",
            cnt.total_entities,
            cnt.mesh_entities,
            cnt.ui_nodes,
            cnt.changed_tf as f64 / n,
            cnt.changed_gtf as f64 / n,
            cnt.changed_node as f64 / n,
            cnt.changed_unit as f64 / n,
        );
    }

    // 2) Active orbit + zoom (continuous camera movement + 0.5s FPS HUD refresh)
    {
        *app.world_mut().resource_mut::<CpuProfileCounters>() = CpuProfileCounters::default();
        let mut times_ms = Vec::with_capacity(frames);
        let c0 = sample_proc_cpu();
        let t0 = Instant::now();
        for f in 0..frames {
            let phase = f as f32 / frames as f32;
            let yaw = phase * std::f32::consts::TAU * 2.0;
            let zoom_wave = 0.5 - 0.5 * (phase * std::f32::consts::TAU * 3.0).cos();
            let dist = 55.0 + zoom_wave * 205.0;
            let pitch = 0.55 + 0.55 * (0.5 + 0.5 * (phase * std::f32::consts::TAU * 1.5).sin());
            let focus = base_center
                + Vec2::new(
                    (phase * std::f32::consts::TAU).sin() * 35.0,
                    (phase * std::f32::consts::TAU).cos() * 25.0,
                );
            {
                let mut rig = app.world_mut().resource_mut::<CameraRig>();
                rig.yaw = yaw;
                rig.target_yaw = yaw;
                rig.distance = dist;
                rig.target_distance = dist;
                rig.pitch = pitch;
                rig.target_pitch = pitch;
                rig.focus = focus;
                rig.target_focus = focus;
            }
            if f > 0 && f % 30 == 0 {
                let mut uf = app.world_mut().resource_mut::<hexfield_render::ui::UiFrame>();
                uf.tree = Some(build_stress_hud_tree(unit_count, (f / 30) as u32));
                uf.revision += 1;
            }
            let ft0 = Instant::now();
            app.update();
            times_ms.push(ft0.elapsed().as_secs_f64() * 1000.0);
        }
        let wall_ms = t0.elapsed().as_secs_f64() * 1000.0;
        let c1 = sample_proc_cpu();
        let user_ms = (c1.user_ms - c0.user_ms).max(0.0);
        let sys_ms = (c1.sys_ms - c0.sys_ms).max(0.0);
        let cpu_ms = user_ms + sys_ms;
        let cpu_per_frame = cpu_ms / frames as f64;
        let wall_per_frame = wall_ms / frames as f64;
        let core_pct_60fps = cpu_per_frame * 60.0 / 10.0;
        let vol_pf = (c1.vol_ctxt.saturating_sub(c0.vol_ctxt)) as f64 / frames as f64;
        let nonvol_pf = (c1.nonvol_ctxt.saturating_sub(c0.nonvol_ctxt)) as f64 / frames as f64;
        times_ms.sort_by(|a, b| a.total_cmp(b));
        let p99 = times_ms[(frames * 99 / 100).min(frames - 1)];
        let max = *times_ms.last().unwrap();
        let cnt = app.world().resource::<CpuProfileCounters>();
        let n = cnt.frames.max(1) as f64;
        println!(
            "  [ORBIT+ZOOM {frames}f] wall={wall_per_frame:.2} ms/f (p99={p99:.2}, max={max:.2}) | total_cpu={cpu_per_frame:.2} ms/f (user={:.2}, sys={:.2}) => @60FPS={core_pct_60fps:.1}% of 1 core | threads={} | ctxt_sw/f={vol_pf:.1}v+{nonvol_pf:.1}nv",
            user_ms / frames as f64,
            sys_ms / frames as f64,
            c1.threads,
        );
        println!(
            "    dirty/f: tf={:.1}, gtf={:.1}, node={:.1}, unit={:.1}",
            cnt.changed_tf as f64 / n,
            cnt.changed_gtf as f64 / n,
            cnt.changed_node as f64 / n,
            cnt.changed_unit as f64 / n,
        );
    }
}

fn render_sky_shots(city_day: WorldView, airport_night: WorldView, out_dir: &Path) {
    let mut city_night = city_day.clone();
    city_night.map.night = true;
    city_night.scene_revision += 1;

    let run_views = |view: WorldView, shots: &[(&str, f32, f32, f32)]| {
        let cfg = EngineConfig {
            width: 1280,
            height: 720,
            model_detail: ModelDetail::Optimized,
            msaa: MsaaLevel::X4,
            shadows: false,
            perf_debug: false,
            fps_cap: 0,
            ..default()
        };
        let assets = resolve_assets_dir(&None);
        let mut app = App::new();
        app.insert_resource(cfg.clone())
            .insert_resource(AssetRoot(assets.clone()))
            .insert_resource(ClearColor(Color::srgb_u8(8, 12, 17)))
            .add_plugins(
                DefaultPlugins
                    .set(hexfield_render::app::thermal_task_pool_plugin())
                    .set(AssetPlugin {
                        file_path: assets.to_string_lossy().to_string(),
                        ..default()
                    })
                    .set(hexfield_render::device::render_plugin())
                    .set(WindowPlugin {
                        primary_window: None,
                        exit_condition: ExitCondition::DontExit,
                        ..default()
                    })
                    .disable::<WinitPlugin>(),
            )
            .init_state::<AppState>()
            .add_plugins(hexfield_render::app::EnginePlugin);
        hexfield_render::app::configure_low_cpu_schedules(&mut app);

        let mut image = Image::new_fill(
            bevy::render::render_resource::Extent3d {
                width: cfg.width,
                height: cfg.height,
                depth_or_array_layers: 1,
            },
            bevy::render::render_resource::TextureDimension::D2,
            &[0, 0, 0, 255],
            bevy::render::render_resource::TextureFormat::Bgra8UnormSrgb,
            bevy::asset::RenderAssetUsages::default(),
        );
        image.texture_descriptor.usage =
            bevy::render::render_resource::TextureUsages::TEXTURE_BINDING
                | bevy::render::render_resource::TextureUsages::COPY_DST
                | bevy::render::render_resource::TextureUsages::COPY_SRC
                | bevy::render::render_resource::TextureUsages::RENDER_ATTACHMENT;
        let target = app.world_mut().resource_mut::<Assets<Image>>().add(image);
        let center = hexfield_render::world::terrain::map_center(&view.map);

        app.insert_resource(RenderTargetImage(Some(target.clone())))
            .insert_resource(HeadlessRender {
                width: cfg.width,
                height: cfg.height,
                frames: 1,
                output: PathBuf::new(),
            })
            .insert_resource(ViewFrame::new(view))
            .insert_resource(PointerState::default())
            .insert_resource(NextState::Pending(AppState::InGame));

        while app.plugins_state() == PluginsState::Adding {
            std::thread::sleep(Duration::from_millis(5));
        }
        app.finish();
        app.cleanup();
        for _ in 0..16 {
            app.update();
        }
        for &(file, dist, pitch, yaw) in shots {
            {
                let mut rig = app.world_mut().resource_mut::<CameraRig>();
                rig.focus = center;
                rig.target_focus = center;
                rig.distance = dist;
                rig.target_distance = dist;
                rig.pitch = pitch;
                rig.target_pitch = pitch;
                rig.yaw = yaw;
                rig.target_yaw = yaw;
            }
            for _ in 0..10 {
                app.update();
            }
            save_shot(&mut app, target.clone(), out_dir.join(format!("{file}.png")));
        }
    };

    // 白天：低仰角直视太阳+云层、低仰角蓝天白云全景、常规高俯视边界检验
    run_views(
        city_day,
        &[
            ("day_horizon_sun", 115.0, 0.18, -0.36),
            ("day_clouds_wide", 125.0, 0.20, 0.95),
            ("day_overview", 215.0, 0.88, 0.25),
        ],
    );
    // 黑夜：低仰角直视圆月+月晕夜云、低仰角繁星夜空、常规高俯视边界检验
    run_views(
        city_night,
        &[
            ("night_horizon_moon", 115.0, 0.18, 0.34),
            ("night_overview", 215.0, 0.88, 0.25),
        ],
    );
    run_views(
        airport_night,
        &[("night_airport_moon", 110.0, 0.18, 0.40)],
    );
}

fn render_day_night_pair(
    name: &str,
    view: WorldView,
    out_dir: &Path,
) {
    let cfg = EngineConfig {
        width: 1280,
        height: 720,
        model_detail: ModelDetail::Optimized,
        msaa: MsaaLevel::X4,
        shadows: false,
        perf_debug: false,
        fps_cap: 0,
        ..default()
    };
    let assets = resolve_assets_dir(&None);
    let mut app = App::new();
    app.insert_resource(cfg.clone())
        .insert_resource(AssetRoot(assets.clone()))
        .insert_resource(ClearColor(Color::srgb_u8(8, 12, 17)))
        .add_plugins(
            DefaultPlugins
                .set(AssetPlugin {
                    file_path: assets.to_string_lossy().to_string(),
                    ..default()
                })
                .set(hexfield_render::device::render_plugin())
                .set(WindowPlugin {
                    primary_window: None,
                    exit_condition: ExitCondition::DontExit,
                    ..default()
                })
                .disable::<WinitPlugin>(),
        )
        .init_state::<AppState>()
        .add_plugins(hexfield_render::app::EnginePlugin);

    let mut image = Image::new_fill(
        bevy::render::render_resource::Extent3d {
            width: cfg.width,
            height: cfg.height,
            depth_or_array_layers: 1,
        },
        bevy::render::render_resource::TextureDimension::D2,
        &[0, 0, 0, 255],
        bevy::render::render_resource::TextureFormat::Bgra8UnormSrgb,
        bevy::asset::RenderAssetUsages::default(),
    );
    image.texture_descriptor.usage =
        bevy::render::render_resource::TextureUsages::TEXTURE_BINDING
            | bevy::render::render_resource::TextureUsages::COPY_DST
            | bevy::render::render_resource::TextureUsages::COPY_SRC
            | bevy::render::render_resource::TextureUsages::RENDER_ATTACHMENT;
    let target = app.world_mut().resource_mut::<Assets<Image>>().add(image);
    let center = hexfield_render::world::terrain::map_center(&view.map);

    app.insert_resource(RenderTargetImage(Some(target.clone())))
        .insert_resource(HeadlessRender {
            width: cfg.width,
            height: cfg.height,
            frames: 1,
            output: PathBuf::new(),
        })
        .insert_resource(ViewFrame::new(view))
        .insert_resource(PointerState::default())
        .insert_resource(NextState::Pending(AppState::InGame));

    while app.plugins_state() == PluginsState::Adding {
        std::thread::sleep(Duration::from_millis(5));
    }
    app.finish();
    app.cleanup();
    for _ in 0..16 {
        app.update();
    }

    // Overview shot
    {
        let mut rig = app.world_mut().resource_mut::<CameraRig>();
        rig.focus = center;
        rig.target_focus = center;
        rig.distance = 195.0;
        rig.target_distance = 195.0;
        rig.pitch = 0.92;
        rig.target_pitch = 0.92;
        rig.yaw = 0.25;
        rig.target_yaw = 0.25;
    }
    for _ in 0..12 {
        app.update();
    }
    save_shot(&mut app, target.clone(), out_dir.join(format!("{name}_overview.png")));

    // Close-up shot focused on actual units (vehicles/infantry) + buildings + terrain
    let unit_focus = view_focus_on_units(&app);
    {
        let mut rig = app.world_mut().resource_mut::<CameraRig>();
        rig.focus = unit_focus.unwrap_or(center);
        rig.target_focus = rig.focus;
        rig.distance = 68.0;
        rig.target_distance = 68.0;
        rig.pitch = 0.65;
        rig.target_pitch = 0.65;
        rig.yaw = 0.45;
        rig.target_yaw = 0.45;
    }
    for _ in 0..12 {
        app.update();
    }
    save_shot(&mut app, target, out_dir.join(format!("{name}_close.png")));
}

fn view_focus_on_units(app: &App) -> Option<Vec2> {
    let vf = app.world().get_resource::<ViewFrame>()?;
    // Pick a vehicle (tank/IFV/truck) if present so close-up clearly showcases 3D unit models
    let pick = vf
        .view
        .units
        .values()
        .find(|u| !u.foot && !u.air)
        .or_else(|| vf.view.units.values().next())?;
    Some(hexmap::axial_to_world(pick.pos))
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let shot_dir = arg_value(&args, "--shots").map(PathBuf::from);
    let night_shots_dir = arg_value(&args, "--night-shots").map(PathBuf::from);
    let sky_shots_dir = arg_value(&args, "--sky-shots").map(PathBuf::from);
    let detail = match arg_value(&args, "--detail").as_deref() {
        Some("low") => ModelDetail::Low,
        Some("opt") | Some("optimized") => ModelDetail::Optimized,
        _ => ModelDetail::High,
    };
    let msaa = match arg_value(&args, "--msaa").as_deref() {
        Some("off") => MsaaLevel::Off,
        Some("2") => MsaaLevel::X2,
        _ => MsaaLevel::X4,
    };
    let shadows = has_flag(&args, "--shadows");
    let force_night = has_flag(&args, "--night");
    let skip_gpu = has_flag(&args, "--cpu-only");
    let interaction_only = has_flag(&args, "--interaction");
    let orbit_zoom = has_flag(&args, "--orbit-zoom");
    let cpu_profile = has_flag(&args, "--cpu-profile");
    let compute_threads: Option<usize> = arg_value(&args, "--threads").and_then(|s| s.parse().ok());
    let no_pipelined = has_flag(&args, "--no-pipelined");
    let single_exec = has_flag(&args, "--single-exec");
    let frames: usize = arg_value(&args, "--frames")
        .and_then(|s| s.parse().ok())
        .unwrap_or(240);

    let city_view = load_map_json(Path::new("maps/城市巷战_大会战.json"));
    if let Some(dir) = sky_shots_dir {
        let airport_night = load_map_json(Path::new("maps/坚守机场_夜晚_.json"));
        render_sky_shots(city_view, airport_night, &dir);
        return;
    }
    if cpu_profile {
        let mut city = city_view;
        let mut huge = synthetic_large_map(80, 80);
        if force_night {
            city.map.night = true;
            huge.map.night = true;
        }
        let suffix = if force_night { "_night" } else { "" };
        bench_cpu_profile(
            &format!("city_51x42{suffix}"),
            city,
            detail,
            msaa,
            shadows,
            frames,
            compute_threads,
            no_pipelined,
            single_exec,
        );
        bench_cpu_profile(
            &format!("huge_80x80{suffix}"),
            huge,
            detail,
            msaa,
            shadows,
            frames,
            compute_threads,
            no_pipelined,
            single_exec,
        );
        return;
    }
    if let Some(dir) = night_shots_dir {
        let airport_day = load_map_json(Path::new("maps/坚守机场.json"));
        let airport_night = load_map_json(Path::new("maps/坚守机场_夜晚_.json"));
        let mut city_night = city_view.clone();
        city_night.map.night = true;
        city_night.scene_revision += 1;
        render_day_night_pair("airport_day", airport_day, &dir);
        render_day_night_pair("airport_night", airport_night, &dir);
        render_day_night_pair("city_day", city_view, &dir);
        render_day_night_pair("city_night", city_night, &dir);
        return;
    }
    if orbit_zoom {
        let mut city_orbit = city_view;
        let mut huge_view = synthetic_large_map(80, 80);
        if force_night {
            city_orbit.map.night = true;
            huge_view.map.night = true;
        }
        let suffix = if force_night { "_night" } else { "" };
        bench_orbit_zoom(
            &format!("city_51x42{suffix}"),
            city_orbit,
            detail,
            msaa,
            shadows,
            frames,
        );
        bench_orbit_zoom(
            &format!("huge_80x80{suffix}"),
            huge_view,
            detail,
            msaa,
            shadows,
            frames,
        );
        return;
    }
    if interaction_only {
        bench_interaction(city_view, detail, msaa);
        return;
    }
    let bridge_view = load_map_json(Path::new("maps/桥头堡之战.json"));
    let huge_view = synthetic_large_map(80, 80);

    bench_cpu_micro("城市巷战_大会战", &city_view);
    bench_cpu_micro("桥头堡之战", &bridge_view);
    bench_cpu_micro("合成大图_80x80", &huge_view);

    if !skip_gpu {
        bench_bevy_app("city_51x42", city_view, detail, msaa, shot_dir.as_deref());
        bench_bevy_app("bridge_40x30", bridge_view, detail, msaa, shot_dir.as_deref());
        bench_bevy_app("huge_80x80", huge_view, detail, msaa, shot_dir.as_deref());
    }
}
