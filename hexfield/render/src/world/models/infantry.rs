//! Blender 步兵模型、班组编成与架设武器。
use super::figures::FigureLibrary;
use super::super::mesh_kit::MeshBuilder;
use super::super::model_kit::*;
use super::ModelFaction;
use bevy::prelude::*;
pub use crate::registry::{InfantryState, Motion, WeaponMode};

/// 步兵班组人数（与 Web 版 `soldierCount` 完全一致）。
pub fn soldier_count(kind: &str, hp: i32) -> i32 {
    match kind {
        "InfantrySquad" => {
            (hp * 4).clamp(0, 12)
        }
        "SpecialForces" => (hp * 4).clamp(0, 8),
        // 武器班/机械化步兵班 8 人（2 个 4 人小组，受损 1HP 后只剩 1 组）。
        "WeaponsSquad" | "MechInfantry" => (hp * 4).clamp(0, 8),
        // 迫击炮班 8 人（1 个 8 人炮组）。
        "MortarSquad" => (hp * 4).clamp(0, 8),
        "Headquarters" => 1,
        "Atgm"
        | "Javelin"
        | "Sniper"
        | "AaInfantry"
        | "HmgGunner"
        | "Grenadier" => 2,
        _ => 2,
    }
}

/// 班组内每名士兵的局部位置（米）。
fn squad_slots(n: i32) -> Vec<[f32; 3]> {
    // Stagger adjacent files and leave room for a fully prone figure and its prop.
    if n == 8 {
        // 8 人班分成两个 4 人小组，组间留出间距；受损到 1HP 时只剩一个 4 人组。
        return (0..8)
            .map(|i| {
                let team = i / 4;
                let slot = i % 4;
                let x = (team as f32 - 0.5) * 3.8 + (slot % 2) as f32 * 0.9;
                let z = ((slot / 2) as f32 - 0.5) * 1.35;
                [x, z, 0.]
            })
            .collect();
    }
    let files = n.clamp(1, 4);
    let ranks = (n + files - 1) / files;
    (0..n)
        .map(|i| {
            let file = i % files;
            let x = (i / files) as f32 - (ranks - 1) as f32 * 0.5;
            let z = file as f32 - (files - 1) as f32 * 0.5;
            [x * 2.65 + (file % 2) as f32 * 0.32, z * 1.15, 0.]
        })
        .collect()
}

/* ------------------------------------------------------------------ */
/* 武器班 / 迫击炮班：按火力组布置武器与士兵                            */
/* ------------------------------------------------------------------ */

#[derive(Clone, Copy)]
struct KitColors {
    metal: Color,
    metal_light: Color,
    olive: Color,
    olive_dark: Color,
}

fn offset(origin: Vec3, x: f32, y: f32, z: f32) -> Vec3 {
    origin + Vec3::new(x, y, z)
}

fn push_tripod(mb: &mut MeshBuilder, hub: Vec3, spread: f32, back: f32, color: Color) {
    for (dx, dz) in [(0.34, spread), (0.34, -spread), (-back, 0.0)] {
        mb.cylinder_between(
            hub,
            Vec3::new(hub.x + dx, 0.015, hub.z + dz),
            0.04,
            5,
            color,
        );
    }
    mb.box_(
        Vec3::new(hub.x, hub.y + 0.02, hub.z),
        Vec3::new(0.18, 0.12, 0.18),
        color,
    );
}

/// 中型机枪：三脚架、机匣、长枪管和弹箱。
fn push_hmg_emplacement(mb: &mut MeshBuilder, origin: Vec3, kit: KitColors) {
    push_tripod(mb, offset(origin, 0.0, 0.55, 0.0), 0.55, 0.5, kit.metal);
    mb.box_(
        offset(origin, 0.0, 0.67, 0.0),
        Vec3::new(0.62, 0.22, 0.18),
        kit.olive_dark,
    );
    mb.box_(
        offset(origin, -0.1, 0.81, 0.0),
        Vec3::new(0.3, 0.07, 0.16),
        kit.metal_light,
    );
    mb.box_(
        offset(origin, -0.48, 0.57, 0.0),
        Vec3::new(0.24, 0.2, 0.13),
        kit.olive,
    );
    mb.box_(
        offset(origin, -0.12, 0.43, 0.23),
        Vec3::new(0.34, 0.26, 0.14),
        kit.olive_dark,
    );
    mb.cylinder_between(
        offset(origin, 0.3, 0.71, 0.0),
        offset(origin, 1.27, 0.72, 0.0),
        0.034,
        6,
        kit.metal,
    );
    mb.cylinder_between(
        offset(origin, 1.27, 0.72, 0.0),
        offset(origin, 1.42, 0.72, 0.0),
        0.055,
        6,
        kit.metal_light,
    );
}

/// 反坦克导弹发射组：三脚架、发射筒、CLU 瞄准具。
fn push_atgm_emplacement(mb: &mut MeshBuilder, origin: Vec3, kit: KitColors) {
    push_tripod(mb, offset(origin, 0.0, 0.55, 0.0), 0.58, 0.48, kit.metal);
    mb.box_(
        offset(origin, 0.0, 0.73, 0.0),
        Vec3::new(0.14, 0.34, 0.14),
        kit.olive_dark,
    );
    let tube_rear = offset(origin, -0.64, 0.91, 0.0);
    let tube_front = offset(origin, 0.96, 0.94, 0.0);
    mb.cylinder_between_radii(tube_rear, tube_front, 0.105, 0.1, 8, kit.olive);
    mb.cylinder_between(
        offset(origin, -0.76, 0.9, 0.0),
        tube_rear,
        0.12,
        8,
        kit.olive_dark,
    );
    mb.cylinder_between(
        tube_front,
        offset(origin, 1.08, 0.94, 0.0),
        0.12,
        8,
        kit.olive_dark,
    );
    mb.box_(
        offset(origin, -0.08, 1.14, 0.0),
        Vec3::new(0.42, 0.2, 0.28),
        kit.olive_dark,
    );
    mb.box_(
        offset(origin, -0.22, 1.29, 0.0),
        Vec3::new(0.14, 0.09, 0.18),
        kit.metal_light,
    );
    mb.box_(
        offset(origin, 0.14, 1.11, 0.0),
        Vec3::new(0.18, 0.12, 0.24),
        kit.metal,
    );
}

/// 自动榴弹发射器：三脚架、短粗炮管、弹鼓与供弹机匣。
fn push_agl_emplacement(mb: &mut MeshBuilder, origin: Vec3, kit: KitColors) {
    push_tripod(mb, offset(origin, 0.0, 0.55, 0.0), 0.52, 0.46, kit.metal);
    mb.box_(
        offset(origin, 0.0, 0.68, 0.0),
        Vec3::new(0.5, 0.24, 0.22),
        kit.olive_dark,
    );
    mb.box_(
        offset(origin, -0.06, 0.82, 0.0),
        Vec3::new(0.28, 0.08, 0.2),
        kit.metal_light,
    );
    mb.cylinder_between(
        offset(origin, 0.2, 0.73, 0.0),
        offset(origin, 0.98, 0.75, 0.0),
        0.048,
        6,
        kit.metal,
    );
    mb.cylinder_between(
        offset(origin, 0.98, 0.75, 0.0),
        offset(origin, 1.12, 0.75, 0.0),
        0.072,
        6,
        kit.metal_light,
    );
    let z_axis = Quat::from_rotation_x(std::f32::consts::FRAC_PI_2);
    cyl_rot(
        mb,
        0.18,
        0.18,
        0.17,
        kit.olive,
        origin.x - 0.02,
        0.58,
        origin.z + 0.25,
        10,
        z_axis,
    );
    mb.box_(
        offset(origin, -0.38, 0.59, 0.0),
        Vec3::new(0.18, 0.18, 0.12),
        kit.olive,
    );
}

/// 迫击炮：方形座板、身管、两脚架、瞄准具与弹药箱。
fn push_mortar_emplacement(mb: &mut MeshBuilder, origin: Vec3, kit: KitColors) {
    mb.box_(
        offset(origin, 0.15, 0.06, 0.0),
        Vec3::new(0.9, 0.12, 0.9),
        kit.olive_dark,
    );
    let breech = offset(origin, 0.22, 0.12, 0.0);
    let muzzle = offset(origin, 0.92, 1.6, 0.0);
    mb.cylinder_between_radii(breech, muzzle, 0.12, 0.095, 10, kit.metal);
    let dir = (muzzle - breech).normalize_or_zero();
    mb.cylinder_between(
        muzzle - dir * 0.1,
        muzzle + dir * 0.04,
        0.145,
        10,
        kit.metal_light,
    );
    // Handwheel and cross shaft meet the two glove sockets of the kneeling crew.
    mb.cylinder_between(
        offset(origin, 0.65, 0.95, 0.18),
        offset(origin, 0.81, 0.95, 0.21),
        0.035,
        8,
        kit.olive_dark,
    );
    mb.cylinder_between(
        offset(origin, 0.73, 1.07, 0.16),
        offset(origin, 0.73, 0.95, 0.20),
        0.025,
        8,
        kit.metal,
    );
    let hub = breech + (muzzle - breech) * 0.43;
    for dz in [0.62f32, -0.62] {
        mb.cylinder_between(hub, offset(origin, 0.48, 0.015, dz), 0.038, 5, kit.metal);
    }
    mb.box_(
        offset(origin, 0.64, 0.84, 0.0),
        Vec3::new(0.22, 0.1, 0.22),
        kit.olive_dark,
    );
    mb.box_(
        offset(origin, 0.73, 1.1, 0.16),
        Vec3::new(0.2, 0.13, 0.12),
        kit.metal_light,
    );
    mb.box_(
        offset(origin, 0.55, 0.18, -0.72),
        Vec3::new(0.52, 0.34, 0.32),
        kit.olive,
    );
    mb.box_(
        offset(origin, 0.55, 0.36, -0.72),
        Vec3::new(0.46, 0.04, 0.26),
        kit.olive_dark,
    );
}

fn cyl_rot(
    mb: &mut MeshBuilder,
    rt: f32,
    rb: f32,
    h: f32,
    color: Color,
    x: f32,
    y: f32,
    z: f32,
    seg: usize,
    rot: Quat,
) {
    mb.cylinder_axis(Vec3::new(x, y, z), rt, rb, h, seg, rot, color);
}

/// 远距超轻量风格化士兵（~48 三角形/人，相对 2,403 面的 `lod_` 雕塑减少 ~50× 面数）：
/// 保留美/俄迷彩与头盔色调、站/蹲/卧三种姿态高度与步枪/发射筒剪影，135m+ 俯视下观感无缝衔接。
fn push_far_soldier(
    mb: &mut MeshBuilder,
    faction: ModelFaction,
    pose: &str,
    weapon: &str,
    base: Vec3,
    yaw: f32,
) -> Vec3 {
    let (uniform, vest, helmet, gun, tube) = match faction {
        ModelFaction::Us => (
            Color::srgb_u8(116, 111, 88),
            Color::srgb_u8(138, 126, 94),
            Color::srgb_u8(94, 91, 74),
            Color::srgb_u8(46, 49, 52),
            Color::srgb_u8(78, 90, 62),
        ),
        ModelFaction::Ru => (
            Color::srgb_u8(66, 80, 58),
            Color::srgb_u8(56, 68, 50),
            Color::srgb_u8(54, 67, 48),
            Color::srgb_u8(40, 44, 48),
            Color::srgb_u8(64, 78, 54),
        ),
    };
    let rot = Quat::from_rotation_y(yaw);
    let place = |local: Vec3| base + rot * local;
    let is_heavy = matches!(weapon, "tube" | "guided" | "aa" | "packed_mortar");
    let is_long = matches!(weapon, "scope" | "mg" | "agl");

    if pose == "prone" {
        // 卧姿：沿 +X 俯卧，保留低矮剪影与狙击步枪轮廓
        mb.box_rot(place(Vec3::new(-0.42, 0.14, 0.0)), Vec3::new(0.76, 0.22, 0.36), rot, uniform);
        mb.box_rot(place(Vec3::new(0.22, 0.18, 0.0)), Vec3::new(0.54, 0.26, 0.42), rot, vest);
        mb.box_rot(place(Vec3::new(0.58, 0.27, 0.0)), Vec3::new(0.24, 0.24, 0.24), rot, helmet);
        mb.box_rot(
            place(Vec3::new(0.88, 0.26, 0.10)),
            Vec3::new(0.78, 0.09, 0.09),
            rot,
            gun,
        );
        return place(Vec3::new(1.24, 0.28, 0.08));
    }

    let crouch = matches!(pose, "kneel" | "cover" | "crew" | "mortar");
    if crouch {
        // 蹲/隐蔽/操作姿态：总高约 1.18m
        mb.box_rot(place(Vec3::new(-0.04, 0.26, 0.0)), Vec3::new(0.38, 0.52, 0.38), rot, uniform);
        mb.box_rot(place(Vec3::new(0.02, 0.72, 0.0)), Vec3::new(0.34, 0.48, 0.44), rot, vest);
        mb.box_rot(place(Vec3::new(0.06, 1.07, 0.0)), Vec3::new(0.24, 0.24, 0.25), rot, helmet);
        if is_heavy {
            mb.box_rot(place(Vec3::new(0.20, 0.96, 0.18)), Vec3::new(1.05, 0.14, 0.14), rot, tube);
            place(Vec3::new(0.78, 0.96, 0.18))
        } else if weapon != "controls" && weapon != "case" {
            let len = if is_long { 0.86 } else { 0.64 };
            mb.box_rot(place(Vec3::new(0.34, 0.80, 0.12)), Vec3::new(len, 0.09, 0.08), rot, gun);
            place(Vec3::new(0.34 + len * 0.5, 0.80, 0.12))
        } else {
            place(Vec3::new(0.42, 0.78, 0.0))
        }
    } else {
        // 站姿 / 瞄准 / 行进：总高约 1.72m
        let step = match pose {
            "step_l" => 0.08,
            "step_r" => -0.08,
            _ => 0.0,
        };
        mb.box_rot(place(Vec3::new(step, 0.40, 0.0)), Vec3::new(0.28, 0.80, 0.36), rot, uniform);
        mb.box_rot(place(Vec3::new(0.0, 1.08, 0.0)), Vec3::new(0.30, 0.60, 0.44), rot, vest);
        mb.box_rot(place(Vec3::new(0.02, 1.54, 0.0)), Vec3::new(0.25, 0.26, 0.25), rot, helmet);
        if is_heavy {
            mb.box_rot(place(Vec3::new(0.18, 1.38, 0.19)), Vec3::new(1.08, 0.14, 0.14), rot, tube);
            place(Vec3::new(0.78, 1.38, 0.19))
        } else if weapon != "controls" && weapon != "case" {
            let len = if is_long { 0.88 } else { 0.66 };
            mb.box_rot(place(Vec3::new(0.36, 1.18, 0.12)), Vec3::new(len, 0.09, 0.08), rot, gun);
            place(Vec3::new(0.36 + len * 0.5, 1.18, 0.12))
        } else {
            place(Vec3::new(0.45, 1.16, 0.0))
        }
    }
}

impl InfantryState {
    fn stepping(self) -> bool {
        matches!(self.motion, Motion::StepLeft | Motion::StepRight)
    }

    fn figure(
        self,
        figures: &FigureLibrary,
        mb: &mut MeshBuilder,
        faction: ModelFaction,
        slot: usize,
        base: Vec3,
        yaw: f32,
        rest: &str,
        weapon: &str,
    ) -> Vec3 {
        let pose = match self.motion {
            Motion::Rooftop if weapon == "rifle" || weapon == "under" => "kneel",
            Motion::Cover => "cover",
            Motion::StepLeft | Motion::StepRight => {
                if (self.motion == Motion::StepLeft) == (slot % 2 == 0) {
                    "step_l"
                } else {
                    "step_r"
                }
            }
            Motion::Aim if rest == "ready" && matches!(weapon, "rifle" | "mg" | "under") => "aim",
            _ => rest,
        };
        if self.far {
            push_far_soldier(mb, faction, pose, weapon, base, yaw)
        } else {
            figures.append(mb, faction, self.coarse, pose, weapon, base, yaw)
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Station {
    MachineGun,
    Missile,
    Grenade,
}

fn station(
    figures: &FigureLibrary,    mb: &mut MeshBuilder,
    faction: ModelFaction,
    state: InfantryState,
    kit: KitColors,
    origin: Vec3,
    count: i32,
    weapon: Station,
    emplaced: bool,
    active: bool,
) -> Option<Vec3> {
    let mut muzzle = None;
    if count == 0 {
        return None;
    }
    let emplaced = emplaced && !state.stepping();
    if emplaced {
        match weapon {
            Station::MachineGun => push_hmg_emplacement(mb, origin, kit),
            Station::Missile => push_atgm_emplacement(mb, origin, kit),
            Station::Grenade => push_agl_emplacement(mb, origin, kit),
        }
    }
    for slot in 0..count as usize {
        if slot == 0 && emplaced && state.motion != Motion::Cover {
            let (pose, position, yaw) = match weapon {
                Station::MachineGun => ("crew", offset(origin, -0.83, 0., 0.), 0.),
                Station::Grenade => ("crew", offset(origin, -0.74, 0., 0.), 0.),
                Station::Missile => (
                    "mortar",
                    offset(origin, -0.15, 0., 0.48),
                    std::f32::consts::FRAC_PI_2,
                ),
            };
            if state.far {
                push_far_soldier(mb, faction, pose, "controls", position, yaw);
            } else {
                figures.append(mb, faction, state.coarse, pose, "controls", position, yaw);
            }
            let front = match weapon {
                Station::MachineGun => offset(origin, 1.42, 0.72, 0.),
                Station::Grenade => offset(origin, 1.12, 0.75, 0.),
                Station::Missile => offset(origin, 1.08, 0.94, 0.),
            };
            muzzle = Some(front);
            continue;
        }
        let (x, z) = [(-1.05, 0.), (-0.35, 1.02), (-2.2, -0.65), (-1.85, 1.)][slot];
        let (pose, prop) = match (slot, emplaced, weapon) {
            (0, false, Station::Missile) => ("kneel", "guided"),
            (0, false, Station::MachineGun) => ("ready", "mg"),
            (0, false, Station::Grenade) => ("ready", "agl"),
            (1, false, _) => ("ready", "case"),
            (_, _, _) if active && slot == 1 => ("kneel", "rifle"),
            _ => ("ready", "rifle"),
        };
        let front = state.figure(figures,mb, faction, slot, offset(origin, x, 0., z), 0., pose, prop);
        if slot == 0 {
            muzzle = Some(front);
        }
    }
    muzzle
}

/// Build one shared squad mesh for the displayed head count and presentation state.
pub(super) fn build_infantry_body(
    figures: &FigureLibrary,
    kind: &str,
    faction: ModelFaction,
    hp: i32,
    deployed: bool,
    state: InfantryState,
    squad_weapon: &str,
    mb: &mut MeshBuilder,
) -> Option<Vec3> {
    let mut muzzle = None;
    let n = soldier_count(kind, hp);
    let kit = KitColors {
        metal: rgb(palette::METAL),
        metal_light: rgb(palette::METAL_LIGHT),
        olive: rgb(palette::OLIVE),
        olive_dark: rgb(palette::OLIVE_DARK),
    };
    match kind {
        "WeaponsSquad" => {
            // 8 人 = 2 个 4 人小组：火力组（中型机枪）+ 支援组（按当前模式选择
            // 反坦克导弹/榴弹发射器）。受损 1HP 后只保留当前模式的一个 4 人组。
            let two_teams = n >= 8;
            let active_weapon = match state.mode {
                WeaponMode::Primary => Station::MachineGun,
                WeaponMode::Secondary => Station::Missile,
                WeaponMode::Third => Station::Grenade,
            };
            if two_teams {
                let front = station(
                    figures,
                    mb,
                    faction,
                    state,
                    kit,
                    Vec3::new(-1.7, 0., -1.3),
                    4,
                    Station::MachineGun,
                    true,
                    state.mode == WeaponMode::Primary,
                );
                if state.mode == WeaponMode::Primary {
                    muzzle = front;
                }
                let support = if state.mode == WeaponMode::Third {
                    Station::Grenade
                } else {
                    Station::Missile
                };
                let front = station(
                    figures,
                    mb,
                    faction,
                    state,
                    kit,
                    Vec3::new(1.7, 0., 1.3),
                    4,
                    support,
                    support == Station::Grenade && deployed,
                    state.mode == WeaponMode::Secondary || state.mode == WeaponMode::Third,
                );
                if state.mode != WeaponMode::Primary {
                    muzzle = front;
                }
            } else if n > 0 {
                muzzle = station(
                    figures,
                    mb,
                    faction,
                    state,
                    kit,
                    Vec3::ZERO,
                    n,
                    active_weapon,
                    active_weapon == Station::MachineGun
                        || (active_weapon == Station::Grenade && deployed),
                    true,
                );
            }
        }
        "HmgGunner" | "Grenadier" | "Atgm" => {
            let weapon = match kind {
                "HmgGunner" => Station::MachineGun,
                "Grenadier" => Station::Grenade,
                _ => Station::Missile,
            };
            muzzle = station(
                figures,
                mb,
                faction,
                state,
                kit,
                Vec3::ZERO,
                n,
                weapon,
                deployed || kind == "Atgm",
                true,
            );
        }
        "MortarSquad" => {
            let origin = Vec3::new(0.55, 0., 0.);
            if !state.stepping() {
                push_mortar_emplacement(mb, origin, kit);
                muzzle = Some(offset(origin, 0.936, 1.637, 0.));
            }
            for (i, (x, z)) in [
                (0.73, 0.56),
                (0.12, -1.3),
                (-0.85, 0.9),
                (-1.2, -0.8),
                (-2.35, 1.05),
                (-2.55, -1.),
                (-3.7, 0.1),
                (-0.8, 2.05),
            ]
            .into_iter()
            .take(n as usize)
            .enumerate()
            {
                let base = offset(origin, x, 0., z);
                if i == 0 && !state.stepping() && state.motion != Motion::Cover {
                    if state.far {
                        push_far_soldier(
                            mb,
                            faction,
                            "mortar",
                            "controls",
                            base,
                            std::f32::consts::FRAC_PI_2,
                        );
                    } else {
                        figures.append(
                            mb,
                            faction,
                            state.coarse,
                            "mortar",
                            "controls",
                            base,
                            std::f32::consts::FRAC_PI_2,
                        );
                    }
                } else {
                    let prop = match i {
                        0 if state.stepping() => "packed_mortar",
                        1 => "case",
                        _ => "rifle",
                    };
                    state.figure(figures,mb, faction, i, base, 0., "ready", prop);
                }
            }
        }
        _ => {
            for (i, slot) in squad_slots(n).into_iter().enumerate() {
                let specialist = i % 4 == 0;
                let (pose, weapon) = match (kind, state.mode, specialist) {
                    ("Sniper", _, true) => ("prone", "scope"),
                    ("Javelin", _, true) => ("kneel", "guided"),
                    ("AaInfantry", _, true) => ("aim", "aa"),
                    (_, WeaponMode::Secondary, true) => ("kneel", "tube"),
                    ("SpecialForces", WeaponMode::Third, true) => ("prone", "scope"),
                    (_, WeaponMode::Third, true) if squad_weapon == "gpmg" => ("aim", "mg"),
                    (_, WeaponMode::Third, true) => ("aim", "under"),
                    (_, WeaponMode::Primary, false)
                        if i % 4 == 2 && squad_weapon == "under" =>
                    {
                        ("ready", "under")
                    }
                    ("SpecialForces", _, _) => ("kneel", "rifle"),
                    _ if i % 4 == 1 => ("aim", "rifle"),
                    _ => ("ready", "rifle"),
                };
                let front = state.figure(
                    figures,
                    mb,
                    faction,
                    i,
                    Vec3::new(slot[0], 0., slot[1]),
                    slot[2],
                    pose,
                    weapon,
                );
                if i == 0 {
                    muzzle = Some(front);
                }
            }
        }
    }
    muzzle
}
#[cfg(test)]
mod tests {
    use super::*;

    const INFANTRY_KINDS: &[&str] = &[
        "InfantrySquad", "MechInfantry", "SpecialForces", "WeaponsSquad", "MortarSquad",
        "Atgm", "Javelin", "Sniper", "AaInfantry", "HmgGunner", "Grenadier",
    ];

    #[test]
    fn every_display_state_resolves_to_a_blender_figure() {
        for &kind in INFANTRY_KINDS {
            for motion in [
                Motion::Ready,
                Motion::Aim,
                Motion::Rooftop,
                Motion::Cover,
                Motion::StepLeft,
                Motion::StepRight,
            ] {
                for mode in [
                    WeaponMode::Primary,
                    WeaponMode::Secondary,
                    WeaponMode::Third,
                ] {
                    for (faction, coarse, deployed) in [
                        (ModelFaction::Us, false, false),
                        (ModelFaction::Ru, true, true),
                    ] {
                        let mut mesh = MeshBuilder::new();
                        let muzzle = build_infantry_body(super::super::figures::test_library(),
                            kind,
                            faction,
                            1,
                            deployed,
                            InfantryState {
                                motion,
                                mode,
                                coarse,
                                far: false,
                            },
                            "",
                            &mut mesh,
                        );
                        assert!(!mesh.is_empty(), "{kind} {motion:?} {mode:?}");
                        if motion == Motion::Aim {
                            assert!(muzzle.is_some_and(|p| p.is_finite() && p.y > 0.));
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn weapons_and_mortar_squads_scale_four_men_per_hp() {
        assert_eq!(soldier_count("WeaponsSquad", 2), 8);
        assert_eq!(soldier_count("WeaponsSquad", 1), 4);
        assert_eq!(soldier_count("MechInfantry", 2), 8);
        assert_eq!(soldier_count("MechInfantry", 1), 4);
        assert_eq!(soldier_count("MortarSquad", 2), 8);
        assert_eq!(soldier_count("MortarSquad", 1), 4);
    }

    #[test]
    fn weapon_squad_models_rebuild_with_fewer_figures() {
        let mut full = MeshBuilder::new();
        build_infantry_body(super::super::figures::test_library(),
            "WeaponsSquad",
            ModelFaction::Us,
            2,
            true,
            InfantryState::default(),
            "",
            &mut full,
        );
        let mut reduced = MeshBuilder::new();
        build_infantry_body(super::super::figures::test_library(),
            "WeaponsSquad",
            ModelFaction::Us,
            1,
            true,
            InfantryState::default(),
            "",
            &mut reduced,
        );
        assert!(!full.is_empty());
        assert!(!reduced.is_empty());

        let mut mortar = MeshBuilder::new();
        build_infantry_body(super::super::figures::test_library(),
            "MortarSquad",
            ModelFaction::Us,
            2,
            true,
            InfantryState::default(),
            "",
            &mut mortar,
        );
        assert!(!mortar.is_empty());
    }

    #[test]
    fn far_infantry_lod_reduces_triangles_dramatically() {
        let mut coarse = MeshBuilder::new();
        build_infantry_body(
            super::super::figures::test_library(),
            "InfantrySquad",
            ModelFaction::Us,
            3,
            false,
            InfantryState {
                motion: Motion::Ready,
                mode: WeaponMode::Primary,
                coarse: true,
                far: false,
            },
            "",
            &mut coarse,
        );
        let mut far = MeshBuilder::new();
        let muzzle = build_infantry_body(
            super::super::figures::test_library(),
            "InfantrySquad",
            ModelFaction::Us,
            3,
            false,
            InfantryState {
                motion: Motion::Aim,
                mode: WeaponMode::Primary,
                coarse: true,
                far: true,
            },
            "",
            &mut far,
        );
        assert!(muzzle.is_some_and(|p| p.is_finite() && p.y > 0.0));
        let coarse_tris = coarse.build().indices().unwrap().len() / 3;
        let far_tris = far.build().indices().unwrap().len() / 3;
        assert!(far_tris > 0 && far_tris < 1000, "far_tris={far_tris}");
        assert!(
            coarse_tris > far_tris * 20,
            "expected >20x reduction: coarse={coarse_tris}, far={far_tris}"
        );
    }
}
