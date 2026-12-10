//! 旧版 catalog dump：与 Luau content/catalog.luau 的 dump 对拍。
//! Stats/UnitRules/Weapon 只派生 Deserialize，这里手工构造同形 JSON。

use serde_json::{json, Value};
use spearhead_content::catalog::{UnitRules, Weapon};
use spearhead_content::unit::{EquipmentFaction, UnitKind};
use spearhead_regiments::map::GameMap;

fn weapon_json(w: &Weapon) -> Value {
    json!({
        "armored_hit_rate": w.armored_hit_rate,
        "adjacent_building_hit": w.adjacent_building_hit,
        "adjacent_building_suppression": w.adjacent_building_suppression,
        "efficient_range_pct": w.efficient_range_pct,
        "long_range_deflect_pct": w.long_range_deflect_pct,
        "bunker": w.bunker, "grenade": w.grenade, "recoilless": w.recoilless,
        "machine_gun": w.machine_gun, "name": w.name, "ammo_name": w.ammo_name,
        "attack": w.attack, "range": w.range, "hit_rate": w.hit_rate,
        "air_only": w.air_only, "vehicles_only": w.vehicles_only,
        "needs_setup": w.needs_setup, "direct_vehicle_gun": w.direct_vehicle_gun,
        "heavy_mg": w.heavy_mg, "no_heavy_damage": w.no_heavy_damage,
        "fixed_double_chance": w.fixed_double_chance, "tank_gun": w.tank_gun,
        "efficient_autocannon": w.efficient_autocannon, "extended_rocket": w.extended_rocket,
        "area_hit": w.area_hit, "suppression": w.suppression,
    })
}

fn cargo_class_str(c: spearhead_content::catalog::CargoClass) -> &'static str {
    use spearhead_content::catalog::CargoClass as C;
    match c { C::Infantry => "infantry", C::Supply => "supply", C::Towed => "towed", C::Equipment => "equipment" }
}

fn ai_role_str(r: spearhead_content::catalog::AiRole) -> &'static str {
    use spearhead_content::catalog::AiRole as A;
    match r { A::AntiArmor => "AntiArmor", A::AntiAir => "AntiAir", A::AntiInfantry => "AntiInfantry",
        A::Recon => "Recon", A::FireSupport => "FireSupport", A::Transport => "Transport", A::Line => "Line" }
}

fn rules_json(r: &UnitRules) -> Value {
    json!({
        "ai_roles": r.ai_roles.as_ref().map(|v| v.iter().map(|(role, w)| json!([ai_role_str(*role), w])).collect::<Vec<_>>()), "configurable_loadout": r.configurable_loadout,
        "supplies": r.supplies, "headquarters": r.headquarters,
        "night_vision": r.night_vision, "light_vehicle": r.light_vehicle, "tow": r.tow,
        "interception": r.interception, "intercept_base_stats": r.intercept_base_stats,
        "evasion_label": r.evasion_label, "cover_concealment": r.cover_concealment,
        "maneuver_hit_pct": r.maneuver_hit_pct, "passive_hit_pct": r.passive_hit_pct,
        "air_hit_pct": r.air_hit_pct, "flare_hit_pct": r.flare_hit_pct,
        "shields": r.shields, "flares": r.flares, "smoke_radius": r.smoke_radius,
        "area_suppression": r.area_suppression, "suppress_foot_only": r.suppress_foot_only,
        "legacy_cargo": r.legacy_cargo.as_ref().map(|c| json!({
            "weight": c.weight, "replacement": c.replacement, "hp": c.hp})),
        "cargo_class": cargo_class_str(r.cargo_class), "accepts": r.accepts.iter().map(|c| cargo_class_str(*c)).collect::<Vec<_>>(), "airlift": r.airlift,
        "logistics_value": r.logistics_value,
        "primary": weapon_json(&r.primary),
        "secondary": r.secondary.as_ref().map(weapon_json),
        "tertiary": r.tertiary.as_ref().map(weapon_json),
    })
}

fn stats_json(s: &spearhead_content::catalog::Stats) -> Value {
    json!({
        "action_count": s.action_count, "armor": s.armor, "attack": s.attack,
        "attack_cost": s.attack_cost, "capacity": s.capacity, "cargo_weight": s.cargo_weight,
        "concealment": s.concealment, "evasion_pct": s.evasion_pct, "hit_rate": s.hit_rate,
        "max_aa_ammo": s.max_aa_ammo, "max_ammo": s.max_ammo, "max_hp": s.max_hp,
        "max_missile_ammo": s.max_missile_ammo, "movement": s.movement, "range": s.range,
        "recruit_cost": s.recruit_cost, "survivability": s.survivability, "value": s.value,
        "vision": s.vision,
    })
}

pub fn dump_catalog() -> Value {
    spearhead_regiments::initialize_content();
    let cat = spearhead_content::catalog::units();
    let mut out = serde_json::Map::new();
    for (kind, d) in cat.entries() {
        let class = match d.class {
            spearhead_content::catalog::UnitClass::Infantry => "infantry",
            spearhead_content::catalog::UnitClass::Ground => "ground",
            spearhead_content::catalog::UnitClass::Air => "air",
        };
        out.insert(d.id.clone(), json!({
            "order": d.order, "class": class, "token": d.token, "name": d.name,
            "recruitable": d.recruitable, "targets": {"air": d.targets.air, "ground": d.targets.ground},
            "behavior_base": kind.behavior().base().variant_name(),
            "stats_us": stats_json(d.stats(EquipmentFaction::Us)),
            "stats_ru": stats_json(d.stats(EquipmentFaction::Ru)),
            "rules_us": rules_json(d.rules_for(EquipmentFaction::Us)),
            "rules_ru": rules_json(d.rules_for(EquipmentFaction::Ru)),
        }));
    }
    Value::Object(out)
}
pub fn dump_maps() -> Value {
    spearhead_regiments::initialize_content();
    let root = std::env::var("LBO_ORACLE_ROOT").unwrap_or_else(|_| "/home/qiruigao/spearhead-regiments-codex".into());
    let dir = std::path::Path::new(&root).join("maps");
    let mut out = serde_json::Map::new();
    let mut files: Vec<_> = std::fs::read_dir(dir).unwrap()
        .flatten().map(|e| e.path())
        .filter(|p| p.extension().map(|x| x == "json").unwrap_or(false))
        .collect();
    files.sort();
    for path in files {
        let name = path.file_stem().unwrap().to_string_lossy().to_string();
        let Ok(custom) = spearhead_content::mapdef::CustomMap::load(&path) else { continue };
        // scenario.rs 建图段
        let mut map = GameMap::new(custom.cols, custom.rows);
        map.time_of_day = custom.time_of_day;
        for (c, r) in &custom.obstacles { map.add_obstacle(*c, *r); }
        for (c, r) in &custom.forests { map.add_forest(*c, *r); }
        map.building_types = custom.building_types.clone();
        for (c, r) in &custom.buildings { map.add_building(*c, *r); }
        for (c, r) in &custom.water { map.add_water(*c, *r); }
        for (c, r) in &custom.roads { map.add_road(*c, *r); }
        for (c, r, e) in &custom.elevations { map.add_elevation(*c, *r, *e); }
        out.insert(name, json!({
            "custom": custom,
            "game_map": map,
        }));
    }
    Value::Object(out)
}
