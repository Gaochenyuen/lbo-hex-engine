//! 战术支援的 3D 表现：待抵达的落点标记、炮兵齐射与空中支援（机炮 / 制导炸弹）。
//!
//! 游戏侧只给出「哪里落了弹、谁被击毁」（[`StrikeSpec`]，来自
//! [`crate::view::EffectEvent::Strike`]）；弹道、机型与节奏都在这里。
//! 旧版的 `session.resolve_strike_impact` 已剥离：伤害/击毁由游戏在
//! 下一帧视图表达，引擎只生成残骸与镜头震动。

use super::assets::WorldAssets;
use super::fx::{
    spawn_explosion_with_light, spawn_muzzle_flash, spawn_smoke_cloud, spawn_tracer_thick,
    spawn_wrecks,
};
use super::terrain::tile_center_y;
use super::WorldRoot;
use crate::camera::{CameraFocus, CameraShake};
use crate::config::EngineConfig;
use crate::hexmap::axial_to_world;
use crate::input::EngineInput;
use crate::mesh_kit::{rgb, MeshBuilder};
use crate::registry::{ModelCache, ModelRegistry};
use crate::view::{AaShotView, Hex, KilledView, WorldView};
use crate::ViewFrame;
use bevy::prelude::*;
use std::collections::HashMap;

/// 一次支援打击的视觉参数（通用命名；游戏规则不下沉）。
#[derive(Clone, Debug)]
pub struct StrikeSpec {
    pub side: u8,
    /// "barrage" | "smoke" | "strafe" | "bomb"。
    pub style: String,
    pub center: Hex,
    pub blast: Vec<Hex>,
    pub targets: Vec<Hex>,
    pub killed_units: Vec<KilledView>,
    pub aa_shots: Vec<AaShotView>,
    pub aircraft_lost: bool,
}

/// 支援来袭方向（单位向量，XZ 平面）：从呼叫方阵地一侧飞入。
/// 阵地取己方大本营（keypoints 中 kind=="hq"），其次取部署区中心；
/// 都没有时从地图西侧斜向进入。
pub fn support_origin_dir(view: &WorldView, side: u8, target: Hex) -> Vec3 {
    let center = axial_to_world(target);
    let home = view
        .keypoints
        .iter()
        .find(|kp| kp.kind == "hq" && kp.owner == Some(side))
        .map(|kp| axial_to_world(kp.hex))
        .or_else(|| {
            let cells: Vec<Hex> = view.interaction.deploy_cells.iter().copied().collect();
            (!cells.is_empty())
                .then(|| cells.iter().map(|h| axial_to_world(*h)).sum::<Vec2>() / cells.len() as f32)
        });
    let dir = home
        .map(|h| center - h)
        .filter(|d| d.length_squared() > 1.0)
        .unwrap_or_else(|| Vec2::new(1.0, 0.35))
        .normalize_or_zero();
    Vec3::new(dir.x, 0.0, dir.y)
}

/// 稳定的伪随机数（0..1），只取决于输入，保证同一次支援每次重放画面一致。
fn jitter(a: i32, b: i32, salt: i32) -> f32 {
    let v = (a as f32 * 12.9898 + b as f32 * 78.233 + salt as f32 * 37.719).sin() * 43758.55;
    v.fract().abs()
}

/// 某一格的爆心位置：格心上方 `lift` 米。
fn strike_hex_pos(map: &crate::view::MapView, h: Hex, lift: f32) -> Vec3 {
    let c = axial_to_world(h);
    Vec3::new(c.x, tile_center_y(map, h) + lift, c.y)
}

// ---------------------------------------------------------------- 支援机型

/// 程序化喷气机回退：机身 + 机鼻 + 三角翼 + 平尾/垂尾 + 座舱（+X 机头，米制）。
/// 程序化喷气机回退：机身 + 机鼻 + 三角翼 + 平尾/垂尾 + 座舱（+X 机头，米制）。
pub(crate) fn fallback_jet() -> Mesh {
    let body = rgb(0x6b6f72);
    let dark = rgb(0x3c4145);
    let glass = rgb(0x2a4a60);
    let mut mb = MeshBuilder::new();
    // 机身：沿 +X 的圆台，前端略细。
    mb.cylinder_axis(
        Vec3::new(0.0, 0.0, 0.0),
        1.3,
        1.55,
        14.0,
        12,
        Quat::from_rotation_z(-std::f32::consts::FRAC_PI_2),
        body,
    );
    let seg = 12;
    let ring = |x: f32, radius: f32| -> Vec<Vec3> {
        (0..seg)
            .map(|i| {
                let a = i as f32 / seg as f32 * std::f32::consts::TAU;
                Vec3::new(x, a.cos() * radius, a.sin() * radius)
            })
            .collect()
    };
    // 机鼻（指向 +X）与尾锥（指向 -X）。
    let nose_tip = Vec3::new(11.0, 0.0, 0.0);
    for (i, p) in ring(7.0, 1.3).iter().enumerate() {
        let q = ring(7.0, 1.3)[(i + 1) % seg];
        mb.tri([*p, q, nose_tip], Vec3::X, dark);
    }
    let tail_tip = Vec3::new(-9.0, 0.0, 0.0);
    for (i, p) in ring(-7.0, 1.55).iter().enumerate() {
        let q = ring(-7.0, 1.55)[(i + 1) % seg];
        mb.tri([*p, q, tail_tip], Vec3::NEG_X, dark);
    }
    // 左右镜像的一片薄翼：上下面各一个三角形（厚度 0.25）。
    let mut wing = |a: Vec3, b: Vec3, c: Vec3| {
        let mirror = |p: Vec3| Vec3::new(p.x, p.y, -p.z);
        let lift = |p: Vec3, dy: f32| Vec3::new(p.x, p.y + dy, p.z);
        let (top, bottom) = (0.12, -0.12);
        mb.tri([lift(a, top), lift(b, top), lift(c, top)], Vec3::Y, body);
        mb.tri(
            [lift(b, bottom), lift(a, bottom), lift(c, bottom)],
            Vec3::NEG_Y,
            dark,
        );
        mb.tri(
            [
                lift(mirror(b), top),
                lift(mirror(a), top),
                lift(mirror(c), top),
            ],
            Vec3::Y,
            body,
        );
        mb.tri(
            [
                lift(mirror(a), bottom),
                lift(mirror(b), bottom),
                lift(mirror(c), bottom),
            ],
            Vec3::NEG_Y,
            dark,
        );
    };
    // 三角翼（后掠）与平尾。
    wing(
        Vec3::new(3.4, 0.0, 1.2),
        Vec3::new(-4.2, 0.0, 1.2),
        Vec3::new(-3.6, 0.0, 8.4),
    );
    wing(
        Vec3::new(-5.2, 0.3, 1.2),
        Vec3::new(-8.2, 0.3, 1.2),
        Vec3::new(-8.0, 0.3, 4.0),
    );
    // 垂尾（两侧面）。
    for (z, out) in [(0.16, Vec3::Z), (-0.16, Vec3::NEG_Z)] {
        mb.quad(
            [
                Vec3::new(-3.6, 1.2, z),
                Vec3::new(-7.6, 1.2, z),
                Vec3::new(-8.4, 5.0, z),
                Vec3::new(-6.4, 5.0, z),
            ],
            out,
            dark,
        );
    }
    // 座舱。
    mb.ellipsoid(
        Vec3::new(3.6, 1.2, 0.0),
        Vec3::new(2.4, 0.8, 1.0),
        5,
        10,
        false,
        glass,
    );
    mb.build()
}

/// 攻击机网格：(faction, slot) → 网格；slot 0 扫射、1 投弹。
/// 内置军事模型包提供 HVM 机型；缺失时回退程序化喷气机。
#[derive(Resource)]
pub struct StrikeAircraft {
    models: HashMap<(u8, usize), Handle<Mesh>>,
    fallback: Handle<Mesh>,
}

impl FromWorld for StrikeAircraft {
    fn from_world(world: &mut World) -> Self {
        #[cfg(feature = "military-models")]
        let dir = {
            let root = world
                .get_resource::<crate::config::AssetRoot>()
                .map(|r| r.0.clone())
                .unwrap_or_else(|| crate::config::resolve_assets_dir(&None));
            root.join("models/aircraft")
        };
        let mut meshes = world.resource_mut::<Assets<Mesh>>();
        let fallback = meshes.add(fallback_jet());
        #[allow(unused_mut)]
        let mut models = HashMap::new();
        #[cfg(feature = "military-models")]
        {
            #[derive(Default, serde::Deserialize)]
            #[serde(default, deny_unknown_fields)]
            struct Files {
                us: [Option<String>; 2],
                ru: [Option<String>; 2],
            }
            let files: Files = crate::world::models::read_bindings(&dir, "bindings.json");
            for (faction, slots) in [(0u8, files.us), (1u8, files.ru)] {
                for (slot, file) in slots.into_iter().enumerate() {
                    let Some(file) = file else { continue };
                    if let Ok(template) = crate::hvm::load_template(&dir.join(&file)) {
                        models.insert((faction, slot), meshes.add(template.body));
                    }
                }
            }
        }
        Self { models, fallback }
    }
}

impl StrikeAircraft {
    pub fn pick(&self, faction: u8, slot: usize) -> Handle<Mesh> {
        self.models
            .get(&(faction, slot.min(1)))
            .cloned()
            .unwrap_or_else(|| self.fallback.clone())
    }
}

// ---------------------------------------------------------------- 炮兵齐射

/// 一发从场外飞来的支援炮弹。
#[derive(Component)]
pub struct StrikeShell {
    from: Vec3,
    to: Vec3,
    /// 发射前的等待（镜头提前量 + 制造齐射的先后）。
    delay: f32,
    t: f32,
    dur: f32,
    /// 第一发落地时生成整次支援的残骸。
    resolves: Option<StrikeSpec>,
    /// 是否生成临时点光。
    light: bool,
}

/// 支援开始前留给镜头的提前量（秒）：镜头先平滑移到落点，炮弹随后才落地。
const STRIKE_LEAD_IN: f32 = 0.7;
/// 齐射最多生成的炮弹数（覆盖区每格一发，有单位的格子再加码）。
const BARRAGE_MAX_SHELLS: usize = 26;

/// 炮兵齐射：覆盖区每格至少一发炮弹，有单位的格子加码一发，从场外先后砸下。
fn spawn_barrage(
    commands: &mut Commands,
    root: Entity,
    assets: &WorldAssets,
    map: &crate::view::MapView,
    strike: &StrikeSpec,
    dir: Vec3,
) {
    let casualty_hexes: Vec<Hex> = strike.killed_units.iter().map(|k| k.hex).collect();
    let mut hexes = strike.blast.clone();
    // 有单位的格子先落弹：残骸出现在对应格的爆点上。
    hexes.sort_by_key(|h| !casualty_hexes.contains(h));
    for h in &casualty_hexes {
        if let Some(at) = hexes.iter().position(|x| *x == *h) {
            hexes.insert(at + 1, *h);
        }
    }
    let count = hexes.len().min(BARRAGE_MAX_SHELLS);
    for (i, h) in hexes.iter().take(count).enumerate() {
        let j = jitter(h.q, h.r, i as i32 + 1);
        let to = strike_hex_pos(map, *h, 1.4);
        let from = to - dir * 250.0 + Vec3::Y * (165.0 + j * 30.0);
        commands.spawn((
            Mesh3d(assets.tracer_mesh.clone()),
            MeshMaterial3d(assets.tracer.clone()),
            Transform::from_translation(from)
                .with_rotation(Quat::from_rotation_arc(Vec3::X, (to - from).normalize()))
                .with_scale(Vec3::new(9.0, 1.5, 1.5)),
            // 等待落地的炮弹先不显示，免得亮条挂在半空。
            Visibility::Hidden,
            StrikeShell {
                from,
                to,
                delay: STRIKE_LEAD_IN + i as f32 * 0.05,
                t: 0.0,
                dur: 0.42 + j * 0.10,
                resolves: (i == 0).then(|| strike.clone()),
                // 密集齐射时每三发才配一个点光，控制同屏光源数量。
                light: i % 3 == 0,
            },
            ChildOf(root),
        ));
    }
}

// ---------------------------------------------------------------- 空中支援

mod flight;
use flight::{aa_impact_times, bomb_pose, orientation, AirRun, Flight, AA_FLIGHT, BOMB_FLIGHT};

impl AirRun {
    fn model_scale(self, cfg: &EngineConfig) -> f32 {
        let original = match self {
            Self::Strafe => 1.7,
            Self::Bomb => 1.35,
        };
        original * cfg.support_aircraft_scale
    }
}

#[derive(Clone, Copy, Default)]
struct AaEndpoint {
    position: Vec3,
    hull_offset: Vec3,
}

impl AaEndpoint {
    fn at_scale(self, scale: f32) -> Vec3 {
        self.position + self.hull_offset * scale
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum AaImpact {
    Missed,
    Bounced,
    Damaged,
    Destroyed,
}

struct Interception {
    at: f32,
    outcome: AaImpact,
    side: f32,
    end: AaEndpoint,
}

struct Crash {
    at: f32,
    from: Vec3,
    rotation: Quat,
    ground: Vec3,
}

#[derive(Component)]
pub struct Jet {
    flight: Flight,
    age: f32,
    next_action: usize,
    interceptions: Vec<Interception>,
    next_aa: usize,
    crash: Option<Crash>,
    strike: StrikeSpec,
}

impl Jet {
    pub fn firing_cannon(&self) -> bool {
        self.flight.run == AirRun::Strafe
            && self.next_action > 0
            && self.age - self.flight.actions[self.next_action - 1].at < 0.12
    }

    pub fn under_aa_fire(&self) -> bool {
        self.interceptions.last().is_some_and(|shot| {
            let elapsed = self.age - shot.at;
            (0.14..0.38).contains(&elapsed)
        })
    }

    fn pose(&self, t: f32) -> (Vec3, Quat) {
        let (mut pos, rotation) = self.flight.pose(t);
        let mut dodge = 0.0;
        let mut weight = 0.0_f32;
        let mut bank = 0.0;
        for shot in &self.interceptions {
            let dt = t - shot.at;
            match shot.outcome {
                AaImpact::Missed => {
                    // 侧倾避让，在导弹擦过的瞬间横向位移最大，再平滑回到航线。
                    let phase = (dt / 0.36).clamp(-1.0, 1.0);
                    let offset = shot.side * (1.0 - phase * phase).powi(2);
                    dodge += offset;
                    weight += offset.abs();
                }
                AaImpact::Damaged if dt >= 0.0 => {
                    bank += 0.14 + 0.7 * (-3.0 * dt).exp() * (dt * 15.0).sin();
                }
                _ => {}
            }
        }
        let dodge = dodge / weight.max(1.0);
        pos += self.flight.right * (8.0 * dodge);
        (pos, rotation * Quat::from_rotation_x(bank + 0.8 * dodge))
    }

    // 只交付这一格的伤亡记录。重复点射同一格时不会重复生成残骸。
    fn impact_at(&mut self, target: Vec3) -> Option<StrikeSpec> {
        let hex = crate::hexmap::world_to_axial(target.x, target.z);
        let mut impact = self.strike.clone();
        impact.killed_units.retain(|k| k.hex == hex);
        self.strike.killed_units.retain(|k| k.hex != hex);
        // 首次攻击即使没有伤亡也要释放空的缓冲。
        (self.next_action == 0 || !impact.killed_units.is_empty()).then_some(impact)
    }
}

#[derive(Component)]
pub struct AaMissile {
    from: Vec3,
    to: AaEndpoint,
    launch: f32,
    age: f32,
}

#[derive(Component)]
pub struct Bomb {
    from: Vec3,
    to: Vec3,
    age: f32,
    resolves: Option<StrikeSpec>,
}

/// 同时取景交火点、载机和目标，返回镜头焦点与距离。
#[allow(clippy::too_many_arguments)]
fn spawn_air_support(
    commands: &mut Commands,
    root: Entity,
    assets: &WorldAssets,
    aircraft: &StrikeAircraft,
    cfg: &EngineConfig,
    map: &crate::view::MapView,
    strike: &StrikeSpec,
    dir: Vec3,
    center: Vec3,
    run: AirRun,
) -> (Vec3, f32) {
    let mut points: Vec<Vec3> = strike
        .targets
        .iter()
        .map(|h| strike_hex_pos(map, *h, 1.4))
        .collect();
    if points.is_empty() {
        points.push(center + Vec3::Y * 1.4);
    }
    let flight = Flight::new(run, center, dir, &points);
    let times = aa_impact_times(strike.aa_shots.len(), flight.actions[0].at);
    let interceptions = strike
        .aa_shots
        .iter()
        .zip(times)
        .enumerate()
        .map(|(i, (shot, at))| {
            let outcome = if strike.aircraft_lost && i + 1 == strike.aa_shots.len() {
                AaImpact::Destroyed
            } else if shot.damaged {
                AaImpact::Damaged
            } else if shot.hit {
                AaImpact::Bounced
            } else {
                AaImpact::Missed
            };
            Interception {
                at,
                outcome,
                side: if i % 2 == 0 { 1.0 } else { -1.0 },
                end: AaEndpoint::default(),
            }
        })
        .collect();
    let mut jet = Jet {
        flight,
        age: 0.0,
        next_action: 0,
        interceptions,
        next_aa: 0,
        crash: None,
        strike: strike.clone(),
    };
    let release = jet.flight.pose(jet.flight.actions[0].at).0;
    let mut near = center.min(release);
    let mut far = center.max(release);
    for p in &points {
        near = near.min(*p);
        far = far.max(*p);
    }
    for (i, shot) in strike.aa_shots.iter().enumerate() {
        let intercept = &jet.interceptions[i];
        let (pos, rot) = jet.pose(intercept.at);
        // 导弹在机身高度爆炸；脱靶的一发从避让方向的另一侧飞过。
        let mut end = AaEndpoint {
            position: pos,
            hull_offset: rot * Vec3::Y * 3.0,
        };
        if intercept.outcome == AaImpact::Missed {
            end.position -= jet.flight.right * (intercept.side * 22.0);
        }
        let to = end.at_scale(cfg.support_aircraft_scale);
        let from = strike_hex_pos(map, shot.shooter, 1.2);
        near = near.min(to).min(from);
        far = far.max(to).max(from);
        commands.spawn((
            Mesh3d(assets.tracer_mesh.clone()),
            MeshMaterial3d(assets.tracer.clone()),
            Transform::from_translation(from)
                .with_rotation(orientation(to - from, 0.0))
                .with_scale(Vec3::new(6.0, 5.0, 5.0)),
            Visibility::Hidden,
            AaMissile {
                from,
                to: end,
                launch: intercept.at - AA_FLIGHT,
                age: 0.0,
            },
            ChildOf(root),
        ));
        jet.interceptions[i].end = end;
    }
    // 盘旋覆盖整个圆，而不只是第一发点射的位置。
    if run == AirRun::Strafe {
        near = near.min(center - Vec3::new(36.0, 0.0, 36.0));
        far = far.max(center + Vec3::new(36.0, 0.0, 36.0));
    }
    let scale = run.model_scale(cfg);
    let (start, rotation) = jet.pose(0.0);
    // 默认装备方案：side 0 美制、side 1 俄制（与旧版 BlueUs 一致）。
    let faction = strike.side;
    let slot = if run == AirRun::Strafe { 0 } else { 1 };
    commands.spawn((
        Mesh3d(aircraft.pick(faction, slot)),
        MeshMaterial3d(assets.vertex_material.clone()),
        Transform::from_translation(start)
            .with_rotation(rotation)
            .with_scale(Vec3::splat(scale)),
        jet,
        ChildOf(root),
    ));
    (
        (near + far) * 0.5,
        (80.0 + (far - near).xz().length() * 1.15).max(180.0),
    )
}

fn fire_gun(
    commands: &mut Commands,
    root: Entity,
    assets: &WorldAssets,
    meshes: &mut Assets<Mesh>,
    pose: Transform,
    action: flight::Action,
) {
    let muzzle = pose.transform_point(Vec3::new(8.1, 1.0, 0.0));
    let offset = pose.rotation * Vec3::Z * (action.pulse as f32 - 1.0) * 0.85;
    let hit = action.target + offset;
    spawn_muzzle_flash(commands, root, assets, muzzle, 1.1);
    spawn_tracer_thick(commands, root, assets, muzzle, hit, 4.0);
    spawn_explosion_with_light(commands, root, assets, meshes, hit, 2.3, action.pulse == 0);
}

// ---------------------------------------------------------------- 演出推进

/// 生成一次战术支援的演出。
#[allow(clippy::too_many_arguments)]
pub fn spawn_strike(
    commands: &mut Commands,
    root: Entity,
    assets: &WorldAssets,
    aircraft: &StrikeAircraft,
    cfg: &EngineConfig,
    view: &WorldView,
    strike: &StrikeSpec,
    focus: &mut EventWriter<CameraFocus>,
) {
    let map = &view.map;
    let dir = support_origin_dir(view, strike.side, strike.center);
    if dir.length_squared() < 1e-4 {
        return;
    }
    let center = strike_hex_pos(map, strike.center, 0.0);
    crate::perf::event_with("fx.strike", || {
        serde_json::json!({
            "style": strike.style,
            "side": strike.side,
            "center": format!("{:?}", strike.center),
            "blast": strike.blast.len(),
            "targets": strike.targets.len(),
            "killed": strike.killed_units.len(),
            "aa": strike.aa_shots.len(),
            "aircraft_lost": strike.aircraft_lost,
        })
    });
    let (focus_pos, zoom) = match strike.style.as_str() {
        "smoke" => {
            // 烟幕没有弹着伤害：只在落点生成一团白色烟幕，持久烟幕由
            // `fx::sync_smoke_field` 按 view.smoke 接管。
            let at = strike_hex_pos(map, strike.center, 1.0);
            spawn_smoke_cloud(commands, root, assets, at, 40);
            (center, 165.0)
        }
        "strafe" => spawn_air_support(
            commands, root, assets, aircraft, cfg, map, strike, dir, center, AirRun::Strafe,
        ),
        "bomb" => spawn_air_support(
            commands, root, assets, aircraft, cfg, map, strike, dir, center, AirRun::Bomb,
        ),
        _ => {
            spawn_barrage(commands, root, assets, map, strike, dir);
            (center, 165.0)
        }
    };
    focus.write(CameraFocus {
        target: focus_pos.xz(),
        zoom: Some(zoom),
    });
}

/// 空中支援演出使用的缩放时间步：`cfg.support_speed` 是播放倍率，
/// 1.0 为原速，默认 2/3 表示放慢到原来的 1.5 倍时长。
/// 只作用于攻击机、航空炸弹与防空导弹；炮兵齐射保持原速。
fn air_playback_dt(dt: f32, speed: f32) -> f32 {
    dt * speed.clamp(0.05, 4.0)
}

/// 每帧推进支援演出：炮弹飞行、攻击机开火/投弹、炸弹下落。
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub fn tick_support(
    mut commands: Commands,
    time: Res<Time>,
    frame: Option<Res<ViewFrame>>,
    root: Query<Entity, With<WorldRoot>>,
    assets: Res<WorldAssets>,
    mut meshes: ResMut<Assets<Mesh>>,
    registry: Res<ModelRegistry>,
    mut cache: ResMut<ModelCache>,
    cfg: Res<EngineConfig>,
    mut shake: EventWriter<CameraShake>,
    mut impacts: EventWriter<EngineInput>,
    mut q: Query<(
        Entity,
        &mut Transform,
        Option<&mut Visibility>,
        Option<&mut StrikeShell>,
        Option<&mut Jet>,
        Option<&mut Bomb>,
        Option<&mut AaMissile>,
    )>,
) {
    let _perf = crate::perf::span("world.support.tick_support");
    let (Some(frame), Ok(root)) = (frame, root.single()) else {
        return;
    };
    let map = &frame.view.map;
    let dt = time.delta_secs();
    // 空中支援单独可调播放速度；炮兵弹道仍用原始 dt。
    let air_dt = air_playback_dt(dt, cfg.support_speed);

    for (e, mut tf, mut visibility, shell, jet, bomb, missile) in &mut q {
        if let Some(mut shell) = shell {
            if shell.delay > 0.0 {
                shell.delay -= dt;
                continue;
            }
            shell.t += dt;
            let k = (shell.t / shell.dur).clamp(0.0, 1.0);
            // 先慢后快：远处的小亮点加速砸向地面。
            tf.translation = shell.from.lerp(shell.to, k * k);
            if let Some(visibility) = visibility.as_deref_mut() {
                *visibility = Visibility::Inherited;
            }
            if k >= 1.0 {
                let pos = shell.to;
                let resolves = shell.resolves.take();
                let light = shell.light;
                commands.entity(e).despawn();
                spawn_explosion_with_light(
                    &mut commands,
                    root,
                    &assets,
                    &mut meshes,
                    pos,
                    6.2,
                    light,
                );
                shake.write(CameraShake { strength: 0.30 });
                if let Some(strike) = resolves {
                    land_strike(
                        &mut commands,
                        root,
                        &assets,
                        &mut meshes,
                        &registry,
                        &mut cache,
                        &cfg,
                        map,
                        &strike,
                        0.45,
                        &mut shake,
                        &mut impacts,
                    );
                }
            }
        }
        if let Some(mut missile) = missile {
            missile.age += air_dt;
            if missile.age < missile.launch {
                continue;
            }
            let k = ((missile.age - missile.launch) / AA_FLIGHT).clamp(0.0, 1.0);
            // 先慢后快：助推段离架，随后直取目标。
            let to = missile.to.at_scale(cfg.support_aircraft_scale);
            tf.translation = missile.from.lerp(to, k * k);
            tf.rotation = orientation(to - missile.from, 0.0);
            if let Some(visibility) = visibility.as_deref_mut() {
                *visibility = Visibility::Inherited;
            }
            if k >= 1.0 {
                // 弹着效果由攻击机在同一帧生成（见下），导弹到这里就消失。
                commands.entity(e).despawn();
            }
        }
        if let Some(mut jet) = jet {
            jet.age += air_dt;
            let (pos, rotation) = jet.pose(jet.age);
            tf.translation = pos;
            tf.rotation = rotation;
            tf.scale = Vec3::splat(jet.flight.run.model_scale(&cfg));
            while let Some(shot) = jet.interceptions.get(jet.next_aa) {
                if shot.at > jet.age {
                    break;
                }
                let impact = shot.end.at_scale(cfg.support_aircraft_scale);
                let size = match shot.outcome {
                    AaImpact::Missed => 3.5,
                    AaImpact::Bounced => 2.2,
                    AaImpact::Damaged => 5.5,
                    AaImpact::Destroyed => 9.0,
                };
                spawn_explosion_with_light(
                    &mut commands,
                    root,
                    &assets,
                    &mut meshes,
                    impact,
                    size,
                    shot.outcome != AaImpact::Missed,
                );
                if shot.outcome == AaImpact::Bounced || shot.outcome == AaImpact::Damaged {
                    // 机身接触处短促飞散的火星。
                    let (_, rot) = jet.pose(shot.at);
                    for side in [-1.0, 0.0, 1.0] {
                        let tip = impact + rot * Vec3::new(-5.0, 3.0, side * 5.0);
                        spawn_tracer_thick(&mut commands, root, &assets, impact, tip, 3.0);
                    }
                }
                if shot.outcome == AaImpact::Destroyed {
                    let (from, rotation) = jet.pose(shot.at);
                    let mut ground = from + jet.flight.dir * 19.0;
                    let hex = crate::hexmap::world_to_axial(ground.x, ground.z);
                    ground.y = tile_center_y(map, hex) + 1.0;
                    spawn_smoke_cloud(&mut commands, root, &assets, impact, 6);
                    jet.crash = Some(Crash {
                        at: shot.at,
                        from,
                        rotation,
                        ground,
                    });
                }
                jet.next_aa += 1;
            }
            if let Some(crash) = &jet.crash {
                let k = ((jet.age - crash.at) / 0.82).clamp(0.0, 1.0);
                tf.translation = crash.from.lerp(crash.ground, k);
                tf.translation.y = crash.from.y + (crash.ground.y - crash.from.y) * k * k;
                tf.rotation = crash.rotation
                    * Quat::from_rotation_z(-1.05 * k)
                    * Quat::from_rotation_x(4.1 * k);
                if k >= 1.0 {
                    spawn_explosion_with_light(
                        &mut commands,
                        root,
                        &assets,
                        &mut meshes,
                        crash.ground,
                        8.5,
                        true,
                    );
                    spawn_smoke_cloud(&mut commands, root, &assets, crash.ground, 14);
                    commands.entity(e).despawn();
                    land_strike(
                        &mut commands,
                        root,
                        &assets,
                        &mut meshes,
                        &registry,
                        &mut cache,
                        &cfg,
                        map,
                        &jet.strike,
                        0.55,
                        &mut shake,
                        &mut impacts,
                    );
                }
                continue;
            }

            while let Some(&action) = jet.flight.actions.get(jet.next_action) {
                if action.at > jet.age {
                    break;
                }
                let (translation, rotation) = jet.pose(action.at);
                let pose = Transform {
                    translation,
                    rotation,
                    scale: tf.scale,
                };
                let resolves = if action.pulse == 0 {
                    jet.impact_at(action.target)
                } else {
                    None
                };
                match jet.flight.run {
                    AirRun::Strafe => {
                        fire_gun(&mut commands, root, &assets, &mut meshes, pose, action);
                        if let Some(strike) = resolves {
                            land_strike(
                                &mut commands,
                                root,
                                &assets,
                                &mut meshes,
                                &registry,
                                &mut cache,
                                &cfg,
                                map,
                                &strike,
                                0.40,
                                &mut shake,
                                &mut impacts,
                            );
                        }
                    }
                    AirRun::Bomb => {
                        let from = pose.translation - Vec3::Y * (1.4 * cfg.support_aircraft_scale);
                        let age = jet.age - action.at;
                        let (pos, rotation) = bomb_pose(from, action.target, age);
                        let bomb = commands
                            .spawn((
                                Mesh3d(assets.bomb_mesh.clone()),
                                MeshMaterial3d(assets.vertex_material.clone()),
                                Transform::from_translation(pos).with_rotation(rotation),
                                Bomb {
                                    from,
                                    to: action.target,
                                    age,
                                    resolves,
                                },
                                ChildOf(root),
                            ))
                            .id();
                        // 短曳迹随弹身转向，在地块与单位标记之间也能辨认飞行方向。
                        commands.spawn((
                            Mesh3d(assets.tracer_mesh.clone()),
                            MeshMaterial3d(assets.tracer.clone()),
                            Transform::from_xyz(-4.4, 0.0, 0.0)
                                .with_scale(Vec3::new(4.5, 6.0, 6.0)),
                            ChildOf(bomb),
                        ));
                    }
                }
                jet.next_action += 1;
            }
            if jet.age >= jet.flight.exit_at {
                commands.entity(e).despawn();
            }
        }
        if let Some(mut bomb) = bomb {
            bomb.age += air_dt;
            let (pos, rotation) = bomb_pose(bomb.from, bomb.to, bomb.age);
            tf.translation = pos;
            tf.rotation = rotation;
            if bomb.age >= BOMB_FLIGHT {
                commands.entity(e).despawn();
                spawn_explosion_with_light(
                    &mut commands,
                    root,
                    &assets,
                    &mut meshes,
                    bomb.to,
                    6.5,
                    true,
                );
                if let Some(strike) = bomb.resolves.take() {
                    land_strike(
                        &mut commands,
                        root,
                        &assets,
                        &mut meshes,
                        &registry,
                        &mut cache,
                        &cfg,
                        map,
                        &strike,
                        0.55,
                        &mut shake,
                        &mut impacts,
                    );
                }
            }
        }
    }
}

/// 支援弹药落地：生成本次弹着对应的残骸与镜头震动。
#[allow(clippy::too_many_arguments)]
fn land_strike(
    commands: &mut Commands,
    root: Entity,
    assets: &WorldAssets,
    meshes: &mut Assets<Mesh>,
    registry: &ModelRegistry,
    cache: &mut ModelCache,
    cfg: &EngineConfig,
    map: &crate::view::MapView,
    strike: &StrikeSpec,
    shake_strength: f32,
    shake: &mut EventWriter<CameraShake>,
    impacts: &mut EventWriter<EngineInput>,
) {
    spawn_wrecks(
        commands,
        root,
        assets,
        meshes,
        registry,
        cache,
        cfg,
        map,
        &strike.killed_units,
    );
    for k in &strike.killed_units {
        impacts.write(EngineInput::SupportImpact {
            side: k.side,
            label: k.label.clone(),
            hex: k.hex,
        });
    }
    shake.write(CameraShake {
        strength: shake_strength,
    });
}

// ---------------------------------------------------------------- 待抵达标记

/// 已呼叫、尚未抵达的落点区域（只显示观察方自己的请求）。
#[derive(Component)]
pub struct SupportMarker;

/// 落点中心的脉冲环。
#[derive(Component)]
pub struct SupportMarkerRing {
    phase: f32,
}

#[derive(Resource, Default)]
pub struct SupportMarkerState {
    entities: Vec<Entity>,
    key: (u64, u64),
}

/// 已呼叫的支援在地图上标出落点：橙色区域 + 中心脉冲环。
/// 覆盖区/搜索区由游戏侧计算后通过 `view.support_markers` 下发。
pub fn sync_support_markers(
    mut commands: Commands,
    frame: Option<Res<ViewFrame>>,
    root: Query<Entity, With<WorldRoot>>,
    assets: Res<WorldAssets>,
    terrain_cache: Res<super::terrain::TerrainCache>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut state: ResMut<SupportMarkerState>,
) {
    let _perf = crate::perf::span("world.support.sync_support_markers");
    let (Some(frame), Ok(root)) = (frame, root.single()) else {
        return;
    };
    let view = &frame.view;
    let key = (view.revision, view.scene_revision);
    if state.key == key {
        return;
    }
    state.key = key;
    for e in state.entities.drain(..) {
        if let Ok(mut ec) = commands.get_entity(e) {
            ec.despawn();
        }
    }
    let map = &view.map;
    let use_cache = terrain_cache.scene_revision == view.scene_revision && terrain_cache.cols > 0;
    for marker in view
        .support_markers
        .iter()
        .filter(|m| m.side == view.interaction.viewer_side)
    {
        if marker.area.is_empty() {
            continue;
        }
        let overlay = if use_cache {
            terrain_cache.build_overlay_mesh(&marker.area, 0.16)
        } else {
            crate::world::terrain::build_overlay_mesh(map, &marker.area, 0.16)
        };
        state.entities.push(
            commands
                .spawn((
                    Mesh3d(meshes.add(overlay)),
                    MeshMaterial3d(assets.overlay_support_blast.clone()),
                    Transform::default(),
                    SupportMarker,
                    ChildOf(root),
                ))
                .id(),
        );
        let pos = strike_hex_pos(map, marker.hex, 0.55);
        let c = marker.hex;
        state.entities.push(
            commands
                .spawn((
                    Mesh3d(assets.ring_mesh.clone()),
                    MeshMaterial3d(assets.ring_support.clone()),
                    Transform::from_translation(pos).with_scale(Vec3::splat(5.5)),
                    SupportMarkerRing {
                        phase: (c.q as f32 * 0.9 + c.r as f32 * 1.3)
                            .rem_euclid(std::f32::consts::TAU),
                    },
                    ChildOf(root),
                ))
                .id(),
        );
    }
}

/// 待抵达标记的脉冲环呼吸（仅视锥内更新，避免视锥外触发无意义变换传播）。
pub fn animate_support_markers(
    time: Res<Time>,
    mut rings: Query<
        (&mut Transform, &SupportMarkerRing, Option<&ViewVisibility>),
        With<SupportMarkerRing>,
    >,
) {
    let _perf = crate::perf::span("world.support.animate_support_markers");
    if rings.is_empty() {
        return;
    }
    let t = time.elapsed_secs();
    for (mut tf, ring, view_vis) in &mut rings {
        if view_vis.is_none_or(|vv| vv.get()) {
            let s = 5.2 + (t * 4.6 + ring.phase).sin() * 0.5;
            tf.scale = Vec3::splat(s);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aa_fire_lands_before_the_first_ground_attack() {
        for count in 0..=32 {
            for first in [1.8, 2.12] {
                let times: Vec<_> = aa_impact_times(count, first).collect();
                assert_eq!(times.len(), count);
                assert!(times.windows(2).all(|w| w[0] <= w[1]));
                assert!(times.iter().all(|&t| t >= AA_FLIGHT && t < first));
            }
        }
    }

    /// 空中支援整体播放速度默认是当前速度的 2/3；设置项可调。
    #[test]
    fn air_support_playback_defaults_to_two_thirds() {
        let cfg = EngineConfig::default();
        assert!(
            (cfg.support_speed - 2.0 / 3.0).abs() < 1e-6,
            "默认空袭播放速度应为 2/3：{}",
            cfg.support_speed
        );
        assert!((air_playback_dt(1.0, cfg.support_speed) - 2.0 / 3.0).abs() < 1e-6);
        assert!((air_playback_dt(1.0, 1.0) - 1.0).abs() < 1e-6);
        assert!((air_playback_dt(1.0, 2.0) - 2.0).abs() < 1e-6);
    }

    #[test]
    fn origin_comes_from_callers_side_as_a_unit_vector() {
        use crate::view::{KeypointView, MapView, SideStyle};
        let mut view = WorldView {
            revision: 1,
            scene_revision: 1,
            map: MapView { cols: 12, rows: 8, ..default() },
            sides: SideStyle::default_palette(),
            units: Default::default(),
            air_units: Default::default(),
            smoke: Default::default(),
            keypoints: vec![KeypointView {
                hex: Hex::new(0, 4),
                kind: "hq".into(),
                owner: Some(0),
                label: String::new(),
            }],
            fog: Default::default(),
            ghosts: Vec::new(),
            fog_fire_marks: Default::default(),
            interaction: Default::default(),
            support_markers: Vec::new(),
            effects: Vec::new(),
            test_mode: false,
            preview_zones: Vec::new(),
        };
        let home = axial_to_world(view.keypoints[0].hex);
        for target in [Hex::ZERO, Hex::new(3, 2), Hex::new(-2, 5)] {
            let dir = support_origin_dir(&view, 0, target);
            let flat = Vec2::new(dir.x, dir.z);
            assert!((flat.length() - 1.0).abs() < 1e-4, "应为单位向量：{dir:?}");
            assert!(dir.y.abs() < 1e-6, "来袭方向应平行于地面");
            let away = axial_to_world(target) - home;
            assert!(
                flat.dot(away) > 0.0,
                "应从己方阵地一侧来袭：{dir:?}，阵地 {home:?}，落点 {target:?}"
            );
        }
        // 没有大本营时回退到部署区中心。
        view.keypoints.clear();
        view.interaction.deploy_cells = [Hex::new(0, 3), Hex::new(1, 3)].into_iter().collect();
        let dir = support_origin_dir(&view, 0, Hex::new(6, 4));
        assert!((Vec2::new(dir.x, dir.z).length() - 1.0).abs() < 1e-4);
    }
}