//! 无头视觉 QA：渲染内置模型陈列馆 + 一张演示战场截图。
//!
//! 用法：
//! ```text
//! cargo run -p hexfield-render --example gallery -- --out-dir /tmp/hexfield
//! ```
//! 输出 `<out-dir>/gallery.png`（全部模型键，美制/俄制并排）与
//! `<out-dir>/scene.png`（演示 WorldView：地形/建筑/单位/据点）。
//!
//! 软件渲染环境可尝试 `WGPU_BACKEND=gl`（lavapipe/llvmpipe）。

use hexfield_render::config::EngineConfig;
use hexfield_render::view::{
    FogView, Hex, InteractionView, KeypointView, MapView, SideStyle, UnitView, WorldView,
};
use std::path::PathBuf;

fn unit(model: &str, side: u8, faction: u8, pos: Hex, label: &str, hp: i32) -> UnitView {
    UnitView {
        model: model.into(),
        variant: String::new(),
        side,
        faction,
        pos,
        label: label.into(),
        hp,
        max_hp: hp.max(2),
        actions_left: 2,
        foot: matches!(
            model,
            "InfantrySquad" | "MechInfantry" | "SpecialForces" | "WeaponsSquad"
                | "MortarSquad" | "Atgm" | "Javelin" | "Sniper" | "AaInfantry"
                | "HmgGunner" | "Grenadier"
        ),
        air: matches!(model, "AttackHeli" | "TransportHeli" | "HeavyTransportHeli" | "Drone"),
        deployed: model == "Howitzer",
        rooftop: false,
        suppressed: false,
        display_suppression: 0,
        missile_mode: false,
        aa_mode: false,
        visible: true,
        passengers: Vec::new(),
        height: 0.0,
        hover: match model {
            "AttackHeli" => 7.7,
            "TransportHeli" => 8.4,
            "HeavyTransportHeli" => 9.2,
            "Drone" => 9.8,
            _ => 0.0,
        },
        squad_weapon: String::new(),
    }
}

/// 演示视图：16×10 测试地图 + 若干单位 + 据点。
fn demo_view() -> WorldView {
    let mut map = MapView { cols: 16, rows: 10, ..Default::default() };
    let at = |col: i32, row: i32| hexfield_render::hexmap::offset_to_axial(col, row);
    for (c, r) in [(2, 2), (3, 2), (2, 3), (12, 7), (13, 7), (13, 8)] {
        map.forests.insert(at(c, r));
    }
    for (c, r) in [(7, 1), (8, 1), (7, 8)] {
        map.obstacles.insert(at(c, r));
    }
    // 一条纵向河流 + 道路桥。
    for r in 0..10 {
        if r != 5 {
            map.water.insert(at(9, r));
        }
    }
    for c in 0..16 {
        map.roads.insert(at(c, 5));
    }
    for (c, r) in [(4, 6), (5, 6), (4, 7), (11, 2), (11, 3)] {
        map.buildings.insert(at(c, r));
    }
    map.building_types.insert(at(11, 2), "hospital".into());
    map.building_types.insert(at(11, 3), "school".into());
    map.elevations.insert(at(7, 1), 2);
    map.elevations.insert(at(8, 1), 1);
    map.elevations.insert(at(13, 8), 1);

    let mut units = std::collections::BTreeMap::new();
    let mut air_units = std::collections::BTreeMap::new();
    for (u, air) in [
        (unit("Tank", 0, 0, at(3, 5), "A", 2), false),
        (unit("HeavyTank", 0, 0, at(5, 4), "B", 2), false),
        (unit("Ifv", 0, 0, at(4, 4), "C", 2), false),
        (unit("InfantrySquad", 0, 0, at(4, 6), "D", 3), false),
        (unit("Howitzer", 0, 0, at(2, 7), "E", 2), false),
        (unit("Scout", 0, 0, at(6, 6), "F", 2), false),
        (unit("AttackHeli", 0, 0, at(6, 3), "G", 2), true),
        (unit("Tank", 1, 1, at(12, 5), "1", 2), false),
        (unit("HeavyTank", 1, 1, at(13, 4), "2", 2), false),
        (unit("CavalryIfv", 1, 1, at(11, 6), "3", 2), false),
        (unit("WeaponsSquad", 1, 1, at(11, 2), "4", 2), false),
        (unit("MortarSquad", 1, 1, at(12, 8), "5", 2), false),
        (unit("TransportHeli", 1, 1, at(13, 2), "6", 2), true),
    ] {
        if air {
            air_units.insert(u.pos, u);
        } else {
            units.insert(u.pos, u);
        }
    }

    WorldView {
        revision: 1,
        scene_revision: 1,
        map,
        sides: SideStyle::default_palette(),
        units,
        air_units,
        smoke: Default::default(),
        keypoints: vec![
            KeypointView { hex: at(1, 5), kind: "hq".into(), owner: Some(0), label: "HQ-B".into() },
            KeypointView { hex: at(14, 5), kind: "hq".into(), owner: Some(1), label: "HQ-R".into() },
            KeypointView { hex: at(8, 5), kind: "keypoint".into(), owner: Some(0), label: "KP".into() },
        ],
        fog: FogView { reveal_all: true, ..Default::default() },
        ghosts: Vec::new(),
        fog_fire_marks: Default::default(),
        interaction: InteractionView {
            viewer_side: 0,
            selected: Some(hexfield_render::view::SelectedView {
                side: 0,
                label: "A".into(),
                air: false,
                pos: at(3, 5),
            }),
            reachable: [at(4, 5), at(3, 4), at(2, 5)].into_iter().collect(),
            path_preview: vec![at(3, 5), at(4, 5), at(5, 5), at(6, 5)],
            ..Default::default()
        },
        support_markers: vec![hexfield_render::view::SupportMarkerView {
            kind: "artillery".into(),
            hex: at(12, 5),
            side: 0,
            area: [at(12, 5), at(11, 5), at(13, 5), at(12, 4), at(12, 6)]
                .into_iter()
                .collect(),
        }],
        effects: Vec::new(),
        test_mode: true,
        preview_zones: Vec::new(),
    }
}

fn main() {
    let mut out_dir = PathBuf::from("/tmp/hexfield");
    let mut width = 1600u32;
    let mut height = 900u32;
    let mut only_scene = false;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--out-dir" => out_dir = PathBuf::from(args.next().expect("--out-dir 需要路径")),
            "--width" => width = args.next().unwrap().parse().unwrap(),
            "--height" => height = args.next().unwrap().parse().unwrap(),
            "--scene-only" => only_scene = true,
            other => eprintln!("未知参数：{other}"),
        }
    }
    std::fs::create_dir_all(&out_dir).expect("创建输出目录");

    let mut cfg = EngineConfig::default();
    cfg.width = width;
    cfg.height = height;

    if !only_scene {
        let mut gallery_cfg = cfg.clone();
        gallery_cfg.width = 3200;
        gallery_cfg.height = 1800;
        let (app, tick) = hexfield_render::headless::gallery(
            gallery_cfg,
            out_dir.join("gallery.png"),
            None,
        );
        hexfield_render::headless::run(app, tick);
    }

    let (app, tick) = hexfield_render::headless::scene(
        demo_view(),
        cfg,
        out_dir.join("scene.png"),
        None,
    );
    hexfield_render::headless::run(app, tick);
    println!("输出目录：{}", out_dir.display());
}