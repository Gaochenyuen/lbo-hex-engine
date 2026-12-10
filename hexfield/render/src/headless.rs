//! 无头渲染截图（CI / 视觉回归）：不创建窗口，直接渲染到离屏纹理并保存 PNG。
//!
//! - [`scene`]：把任意 [`WorldView`] 渲染成一张战场截图；
//! - [`gallery`]：模型陈列馆，并排渲染内置模型包的全部模型键；
//! - [`ui`]：把任意 [`crate::ui::UiTree`] 渲染成一张 UI 截图（阶段 2b）。
//!
//! 旧版的对局演示驱动（demo_driver/support_demo/菜单脚本）属于游戏逻辑，
//! 已移除；宿主可以用连续 ViewFrame 自行驱动播放。

use crate::config::{
    resolve_assets_dir, AppState, AssetRoot, EngineConfig, HeadlessRender, PointerState,
    RenderTargetImage,
};
use crate::view::WorldView;
use crate::ViewFrame;
use bevy::app::AppExit;
use bevy::prelude::*;
use bevy::render::view::screenshot::{save_to_disk, Capturing, Screenshot};
use bevy::window::{ExitCondition, WindowPlugin};
use bevy::winit::WinitPlugin;
use std::path::PathBuf;
use std::time::Duration;

#[derive(Resource)]
struct ShotState {
    requested: bool,
    waited: u32,
}

/// 无头战场截图：渲染一帧 WorldView 并保存 PNG。
pub fn scene(
    view: WorldView,
    cfg: EngineConfig,
    output: PathBuf,
    assets: Option<PathBuf>,
) -> (App, Duration) {
    let assets = resolve_assets_dir(&assets);
    println!(
        "[hexfield] 无头渲染：{}×{} → {}",
        cfg.width,
        cfg.height,
        output.display()
    );
    crate::device::warn_if_power_limited();
    let tick = Duration::from_secs_f64(1.0 / 30.0);

    let mut app = App::new();
    app.insert_resource(cfg.clone())
        .insert_resource(AssetRoot(assets.clone()))
        .insert_resource(PointerState::default())
        .insert_resource(ViewFrame { view })
        .insert_resource(ClearColor(Color::srgb_u8(8, 12, 17)))
        .insert_resource(HeadlessRender {
            width: cfg.width,
            height: cfg.height,
            frames: 120,
            output: output.clone(),
        })
        .insert_resource(ShotState {
            requested: false,
            waited: 0,
        })
        .insert_resource(bevy::time::TimeUpdateStrategy::ManualDuration(tick))
        .add_plugins(
            DefaultPlugins
                .set(AssetPlugin {
                    file_path: assets.to_string_lossy().to_string(),
                    ..default()
                })
                .set(crate::device::render_plugin())
                .set(WindowPlugin {
                    primary_window: None,
                    exit_condition: ExitCondition::DontExit,
                    close_when_requested: false,
                })
                .disable::<WinitPlugin>(),
        )
        .init_state::<AppState>()
        .add_plugins(crate::app::EnginePlugin)
        .add_systems(Startup, enter_battle)
        .add_systems(Update, (trigger_shot, finish_shot));
    crate::app::configure_gizmos(&mut app);
    (app, tick)
}

/// Startup：创建离屏目标并进入战斗状态（ensure_world 在 Update 里建场景）。
fn enter_battle(world: &mut World) {
    let target = make_offscreen_target(world);
    world.insert_resource(RenderTargetImage(Some(target)));
    world.resource_mut::<NextState<AppState>>().set(AppState::InGame);
}

/// 无头 UI 截图：渲染一帧声明式 UI 树并保存 PNG（不创建战场）。
///
/// 自带一个清屏的 UI 相机（背景 = 主题 bg 色），引擎的 HUD 自举相机
/// 检测到已有 Camera2d 时跳过。世界系统因缺少 ViewFrame 全部空转。
pub fn ui(
    tree: crate::ui::UiTree,
    cfg: EngineConfig,
    output: PathBuf,
    assets: Option<PathBuf>,
) -> (App, Duration) {
    let assets = resolve_assets_dir(&assets);
    println!(
        "[hexfield] 无头 UI 渲染：{}×{} → {}",
        cfg.width,
        cfg.height,
        output.display()
    );
    crate::device::warn_if_power_limited();
    let tick = Duration::from_secs_f64(1.0 / 30.0);

    let mut app = App::new();
    app.insert_resource(cfg.clone())
        .insert_resource(AssetRoot(assets.clone()))
        .insert_resource(PointerState::default())
        .insert_resource(crate::ui::UiFrame {
            tree: Some(tree),
            revision: 1,
        })
        .insert_resource(ClearColor(Color::srgb_u8(7, 10, 14)))
        .insert_resource(HeadlessRender {
            width: cfg.width,
            height: cfg.height,
            frames: 90,
            output: output.clone(),
        })
        .insert_resource(ShotState {
            requested: false,
            waited: 0,
        })
        .insert_resource(bevy::time::TimeUpdateStrategy::ManualDuration(tick))
        .add_plugins(
            DefaultPlugins
                .set(AssetPlugin {
                    file_path: assets.to_string_lossy().to_string(),
                    ..default()
                })
                .set(crate::device::render_plugin())
                .set(WindowPlugin {
                    primary_window: None,
                    exit_condition: ExitCondition::DontExit,
                    close_when_requested: false,
                })
                .disable::<WinitPlugin>(),
        )
        .init_state::<AppState>()
        .add_plugins(crate::app::EnginePlugin)
        .add_systems(Startup, setup_ui_shot)
        .add_systems(Update, (trigger_shot, finish_shot));
    crate::app::configure_gizmos(&mut app);
    (app, tick)
}

/// Startup：离屏目标 + 清屏 UI 相机；进入 InGame（无 ViewFrame，世界空转）。
fn setup_ui_shot(world: &mut World) {
    let target = make_offscreen_target(world);
    world.insert_resource(RenderTargetImage(Some(target.clone())));
    let msaa = crate::config::msaa_setting(world.resource::<EngineConfig>().msaa);
    world.spawn((
        Camera2d,
        bevy::ui::IsDefaultUiCamera,
        bevy::render::view::RenderLayers::layer(31),
        Camera {
            hdr: false,
            order: 0,
            clear_color: bevy::render::camera::ClearColorConfig::Default,
            target: bevy::render::camera::RenderTarget::Image(target.into()),
            ..default()
        },
        msaa,
    ));
    world.resource_mut::<NextState<AppState>>().set(AppState::InGame);
}

/// 创建可截图的离屏渲染目标。
fn make_offscreen_target(world: &mut World) -> Handle<Image> {
    let (width, height) = {
        let h = world.resource::<HeadlessRender>();
        (h.width, h.height)
    };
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

/// 模型陈列馆：无头渲染内置模型包的全部模型键（需要 `military-models`）。
pub fn gallery(cfg: EngineConfig, output: PathBuf, assets: Option<PathBuf>) -> (App, Duration) {
    let assets = resolve_assets_dir(&assets);
    println!(
        "[hexfield] 模型陈列馆：{}×{} → {}",
        cfg.width,
        cfg.height,
        output.display()
    );
    let tick = Duration::from_secs_f64(1.0 / 30.0);
    let mut app = App::new();
    app.insert_resource(cfg.clone())
        .insert_resource(AssetRoot(assets.clone()))
        .insert_resource(ClearColor(Color::srgb_u8(10, 14, 20)))
        .insert_resource(HeadlessRender {
            width: cfg.width,
            height: cfg.height,
            frames: 40,
            output,
        })
        .insert_resource(ShotState {
            requested: false,
            waited: 0,
        })
        .insert_resource(bevy::time::TimeUpdateStrategy::ManualDuration(tick))
        .add_plugins(
            DefaultPlugins
                .set(AssetPlugin {
                    file_path: assets.to_string_lossy().to_string(),
                    ..default()
                })
                .set(crate::device::render_plugin())
                .set(WindowPlugin {
                    primary_window: None,
                    exit_condition: ExitCondition::DontExit,
                    close_when_requested: false,
                })
                .disable::<WinitPlugin>(),
        )
        .init_state::<AppState>()
        .add_plugins(crate::app::EnginePlugin)
        .add_systems(Startup, setup_gallery)
        .add_systems(Update, (spawn_gallery_models, trigger_shot, finish_shot).chain());
    (app, tick)
}

fn setup_gallery(world: &mut World) {
    let target = make_offscreen_target(world);
    world.insert_resource(RenderTargetImage(Some(target.clone())));
    world.init_resource::<crate::world::assets::WorldAssets>();
    world.spawn((
        Camera3d::default(),
        Camera {
            hdr: false,
            target: bevy::render::camera::RenderTarget::Image(target.into()),
            ..default()
        },
        Transform::from_xyz(0.0, 58.0, 100.0).looking_at(Vec3::new(0.0, 0.0, -6.0), Vec3::Y),
    ));
    world.insert_resource(AmbientLight {
        color: Color::srgb_u8(205, 215, 230),
        brightness: 900.0,
        ..default()
    });
    world.spawn((
        DirectionalLight {
            color: Color::srgb_u8(255, 244, 224),
            illuminance: 9_000.0,
            shadows_enabled: false,
            ..default()
        },
        Transform::from_xyz(60.0, 130.0, 80.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));
    // 深色地台
    let mut ground = crate::mesh_kit::MeshBuilder::new();
    ground.box_(
        Vec3::new(0.0, -0.4, -6.0),
        Vec3::new(230.0, 0.8, 110.0),
        crate::mesh_kit::rgb(0x2a2e2c),
    );
    let ground_mesh = world.resource_mut::<Assets<Mesh>>().add(ground.build());
    let ground_material = world
        .resource_mut::<Assets<StandardMaterial>>()
        .add(StandardMaterial {
            base_color: Color::WHITE,
            unlit: true,
            ..default()
        });
    world.spawn((
        Mesh3d(ground_mesh),
        MeshMaterial3d(ground_material),
        Transform::default(),
    ));
}

#[cfg(feature = "military-models")]
fn spawn_gallery_models(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    registry: Res<crate::registry::ModelRegistry>,
    mut cache: ResMut<crate::registry::ModelCache>,
    assets: Option<Res<crate::world::assets::WorldAssets>>,
    cfg: Res<EngineConfig>,
    mut done: Local<bool>,
    mut frames: Local<u32>,
) {
    use crate::world::models::{INFANTRY_KEYS, VEHICLE_KEYS};
    if *done {
        return;
    }
    *frames += 1;
    let Some(assets) = assets else {
        return;
    };
    // 等预制模板加载（缺失资产时最多等 60 帧后回退程序化模型）。
    if cfg.model_detail.uses_hvm() && !cache.has_templates() && *frames < 60 {
        return;
    }
    if registry.is_empty() {
        return;
    }
    *done = true;

    let vehicles: Vec<&str> = VEHICLE_KEYS.to_vec();
    let infantry: Vec<&str> = INFANTRY_KEYS.to_vec();
    let cols = 12usize;
    let spacing = Vec2::new(11.5, 14.5);
    let rows: Vec<Vec<&str>> = vehicles
        .chunks(cols)
        .map(|c| c.to_vec())
        .chain(infantry.chunks(cols).map(|c| c.to_vec()))
        .collect();
    let roster: Vec<(u8, usize)> = [0u8, 1u8]
        .iter()
        .flat_map(|side| (0..rows.len()).map(move |row| (*side, row)))
        .collect();
    for (i, (side, row)) in roster.iter().enumerate() {
        let list = &rows[*row];
        // 陈列馆默认蓝方美制、红方俄制（与旧版 BlueUs 方案一致）。
        let faction = if *side == 0 { 0 } else { 1 };
        for (j, &name) in list.iter().enumerate() {
            let hp = if infantry.contains(&name) {
                if name == "InfantrySquad" || name == "MechInfantry" { 3 } else { 2 }
            } else {
                2
            };
            let model = cache.get(
                &registry,
                name,
                *side,
                hp,
                true,
                faction,
                cfg.model_detail,
                &mut meshes,
            );
            let x = (j as f32 - (cols as f32 - 1.0) / 2.0) * spacing.x;
            let z = (i as f32 - rows.len() as f32 * 2.0 + 0.5) * spacing.y;
            let heading = if *side == 0 { 0.35 } else { -0.65 };
            let parent = commands
                .spawn((
                    Mesh3d(model.body.clone()),
                    MeshMaterial3d(assets.vertex_material.clone()),
                    Transform::from_xyz(x, 0.02, z).with_rotation(Quat::from_rotation_y(-heading)),
                ))
                .id();
            if let Some(turret) = &model.turret {
                commands.spawn((
                    Mesh3d(turret.clone()),
                    MeshMaterial3d(assets.vertex_material.clone()),
                    Transform::from_translation(model.turret_pivot),
                    ChildOf(parent),
                ));
            }
            for rotor in &model.rotors {
                let base = match rotor.axis {
                    crate::registry::RotorAxis::Z => {
                        Quat::from_rotation_z(std::f32::consts::FRAC_PI_2)
                    }
                    crate::registry::RotorAxis::X => {
                        Quat::from_rotation_x(std::f32::consts::FRAC_PI_2)
                    }
                    crate::registry::RotorAxis::Y => Quat::IDENTITY,
                };
                let rotor_entity = commands
                    .spawn((
                        Mesh3d(rotor.blades.clone()),
                        MeshMaterial3d(assets.vertex_material.clone()),
                        Transform::from_translation(rotor.offset)
                            .with_rotation(base * Quat::from_rotation_y(rotor.phase)),
                        crate::world::units::Rotor {
                            speed: 0.0,
                            phase: rotor.phase,
                            axis: rotor.axis,
                        },
                        ChildOf(parent),
                    ))
                    .id();
                if let Some(disc) = &rotor.disc {
                    commands.spawn((
                        Mesh3d(disc.clone()),
                        MeshMaterial3d(assets.rotor_disc.clone()),
                        Transform::default(),
                        ChildOf(rotor_entity),
                    ));
                }
            }
        }
    }
}

#[cfg(not(feature = "military-models"))]
fn spawn_gallery_models() {
    // 无内置模型包时陈列馆为空；宿主可注册自己的模型后复用本截图机制。
}

fn trigger_shot(
    mut commands: Commands,
    headless: Res<HeadlessRender>,
    target: Option<Res<RenderTargetImage>>,
    mut state: ResMut<ShotState>,
    mut frames: Local<u32>,
) {
    if state.requested {
        return;
    }
    *frames += 1;
    if *frames < headless.frames.max(2) {
        return;
    }
    let Some(target) = target else {
        return;
    };
    let Some(handle) = target.0.clone() else {
        return;
    };
    info!("开始截图：{}", headless.output.display());
    commands
        .spawn(Screenshot::image(handle))
        .observe(save_to_disk(headless.output.clone()));
    state.requested = true;
}

fn finish_shot(
    mut state: ResMut<ShotState>,
    capturing: Query<Entity, With<Capturing>>,
    mut exit: EventWriter<AppExit>,
) {
    if !state.requested {
        return;
    }
    state.waited += 1;
    // 等截图实体被消费、PNG 写入完成；再留若干帧余量。
    if state.waited > 8 && capturing.is_empty() {
        info!("截图完成，退出。");
        exit.write(AppExit::Success);
    }
    if state.waited > 300 {
        error!("截图超时，退出。");
        exit.write(AppExit::Success);
    }
}

/// 以固定步长驱动 App 直到退出（无头主循环）。
///
/// 与旧版 runtime 一致：先等插件构建完成并 finish/cleanup，
/// 再进入 update 循环（渲染世界的异步初始化依赖这一步）。
pub fn run(mut app: App, tick: Duration) {
    while app.plugins_state() == bevy::app::PluginsState::Adding {
        bevy::tasks::tick_global_task_pools_on_main_thread();
    }
    app.finish();
    app.cleanup();
    for _ in 0..100_000 {
        app.update();
        if let Some(exit) = app.should_exit() {
            let _ = exit;
            return;
        }
        std::thread::sleep(tick);
    }
    error!("无头渲染超过最大帧数，强制退出。");
}