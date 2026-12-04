//! Howling Abyss world data: one NPC per recorded spawn, the Greater doodad facings, the Lion
//! Gate helper and the barrel models' proxies (the Bomber keg, Sorvell's Armory barrel).
//!
//! The data tests read only the shipped spawn files. The `real_` tests need
//! `AAEMU_COMPACT_DB` (spawn loading, doodad models) or `AAEMU_GAME_PAK` (the r208022 client
//! files: collision of the Greater rooms, the keg model).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::Value;

use crate::server::GameServer;
use crate::world::WorldInstance;

use super::{burntcastle_dungeon_tests::real_encounter_server, spawn_manager::TemplateExists};

const NORMAL: &str = "instance_howling_abyss";
const GREATER: &str = "instance_howling_abyss_2";
const ZONE: u32 = 280;
/// `Blackscale Corps Glutton` (Greater).
const GREATER_GLUTTON: u32 = 12767;

fn app_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("app")
}

fn spawn_rows(world: &str, file: &str) -> Vec<Value> {
    let path = app_path().join("Data/Worlds").join(world).join(file);
    let text = std::fs::read_to_string(&path).expect("spawn file");
    match serde_json::from_str(&text).expect("spawn json") {
        Value::Array(rows) => rows,
        _ => panic!("{} is not an array", path.display()),
    }
}

fn num(row: &Value, key: &str) -> f64 {
    row[key].as_f64().unwrap_or(0.0)
}

fn pos(row: &Value) -> [f64; 4] {
    let p = &row["Position"];
    [num(p, "X"), num(p, "Y"), num(p, "Z"), num(p, "Yaw")]
}

fn is_event_row(row: &Value) -> bool {
    row["NpcSpawnerIds"]
        .as_array()
        .is_some_and(|ids| ids.iter().any(|id| id.as_u64() != Some(0)))
}

fn yaw_difference(a: f64, b: f64) -> f64 {
    ((a - b).rem_euclid(360.0) + 180.0).rem_euclid(360.0) - 180.0
}

/// A plain NPC row's `Id` names one recorded NPC. The roaming Gluttons (spawner comment
/// `로머임`, "a roamer") and a few pulled NPCs were recorded at every point they were seen,
/// so the spawn files listed one NPC several times, as up to seven Gluttons in a room where
/// Normal has one.
#[test]
fn howling_npc_rows_with_one_id_place_one_npc() {
    for world in [NORMAL, GREATER] {
        let mut seen: HashMap<u64, [f64; 4]> = HashMap::new();
        for row in spawn_rows(world, "npc_spawns.json") {
            if is_event_row(&row) {
                continue;
            }
            let id = row["Id"].as_u64().expect("Id");
            if let Some(first) = seen.insert(id, pos(&row)) {
                panic!(
                    "{world}: Id {id} ({}) is placed at {first:?} and {:?}",
                    row["Title"],
                    pos(&row)
                );
            }
        }
    }
    // The Greater pack north of the Wailing Ranch matches Normal's: one Glutton with the Knight,
    // the Soulpriest and the Deceiver.
    let room = |p: [f64; 4]| (565.0..610.0).contains(&p[0]) && (525.0..555.0).contains(&p[1]);
    let gluttons = spawn_rows(GREATER, "npc_spawns.json")
        .into_iter()
        .filter(|r| r["UnitId"].as_u64() == Some(GREATER_GLUTTON as u64) && room(pos(r)))
        .count();
    assert_eq!(gluttons, 1);
}

/// Greater template of a gate and the Normal template at the same placement.
const GATE_PAIRS: &[(u64, u64)] = &[
    (6332, 5342), // Stone Gate (`boss03_battle_door_close`)
    (6346, 5127), // Iron Gate
    (6348, 5146), // Iron Gate
    (6355, 5746), // Door
    (6357, 5607), // Iron Gate
    (6360, 5748), // Howling Abyss Gate (Weeping Charnel House)
    (6363, 5608), // Iron Gate
    (6368, 5953), // Stone Gate (`boss04_door_close`)
];

/// The Greater file had no facing (`Yaw` 0) for most placements it shares with Normal,
/// including the gates of the Weeping Charnel House rooms, so they stood up to 162 degrees off
/// their doorways. Every shared placement now has Normal's facing.
#[test]
fn howling_greater_doodads_face_like_their_normal_placements() {
    let normal = spawn_rows(NORMAL, "doodad_spawns.json");
    let mut checked = 0;
    for row in spawn_rows(GREATER, "doodad_spawns.json") {
        let unit = row["UnitId"].as_u64().unwrap();
        let g = pos(&row);
        let partner = GATE_PAIRS
            .iter()
            .find(|(greater, _)| *greater == unit)
            .map_or(unit, |(_, n)| *n);
        // The Greater battle doors are several rows along each door's width line.
        let reach = if unit == 6332 { 8.0 } else { 1.0 };
        let Some(n) = normal
            .iter()
            .filter(|n| n["UnitId"].as_u64() == Some(partner))
            .map(pos)
            .filter(|n| {
                let d = (n[0] - g[0]).hypot(n[1] - g[1]).hypot(n[2] - g[2]);
                d < reach
            })
            .min_by(|a, b| {
                let da = (a[0] - g[0]).hypot(a[1] - g[1]);
                let db = (b[0] - g[0]).hypot(b[1] - g[1]);
                da.total_cmp(&db)
            })
        else {
            continue;
        };
        if g[3] != 0.0 && n[3] != g[3] {
            // Greater's own facing (kegs, the Awakening Hammer) is kept.
            continue;
        }
        assert!(
            yaw_difference(g[3], n[3]).abs() < 0.01,
            "Greater {} {unit} at {g:?} faces {} instead of Normal's {}",
            row["Title"],
            g[3],
            n[3]
        );
        checked += 1;
    }
    assert!(checked >= 75, "{checked} shared placements");
}

/// Greater's Lion Gate (6364) is the same invisible logic gate as Normal's (5603), but its
/// `doodad_almighties.model` is `경로: cgf://...` ("path: ..."): the client cannot load that
/// path and draws its placeholder model. Neither gate's logic family has a subscriber, so the
/// Greater placement uses 5603. Every doodad of both instances has a loadable model path.
#[test]
#[ignore = "needs AAEMU_COMPACT_DB"]
fn real_howling_doodad_models_are_loadable_paths() {
    let Ok(db) = std::env::var("AAEMU_COMPACT_DB") else {
        return;
    };
    let conn =
        rusqlite::Connection::open_with_flags(&db, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .unwrap();
    let model = |id: u64| -> String {
        conn.query_row(
            "SELECT model FROM doodad_almighties WHERE id = ?1",
            [id as i64],
            |r| r.get::<_, String>(0),
        )
        .unwrap_or_default()
    };
    assert!(
        model(6364).starts_with("경로:"),
        "the broken 6364 path is the reason for the swap"
    );
    let subscribers: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM doodad_func_logic_family_subscribers WHERE family_id IN \
             (SELECT family_id FROM doodad_func_logic_family_providers WHERE id IN (485, 559))",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(subscribers, 0, "the Lion Gates drive no subscriber");
    for world in [NORMAL, GREATER] {
        for row in spawn_rows(world, "doodad_spawns.json") {
            let unit = row["UnitId"].as_u64().unwrap();
            let m = model(unit);
            let m = m.trim().to_ascii_lowercase();
            assert!(
                m.is_empty()
                    || ["cgf://", "cga://", "cdf://", "chr://", "prefab://"]
                        .iter()
                        .any(|scheme| m.starts_with(scheme)),
                "{world}: doodad {unit} ({}) has model {m:?}",
                row["Title"]
            );
        }
    }
}

fn load_greater(db: &str) -> (Arc<GameServer>, Arc<WorldInstance>) {
    let (server, world) = real_encounter_server(db, GREATER, ZONE);
    let data = &server.game_data.systems.npcs;
    let no = |_: u32| false;
    let exists = TemplateExists {
        npc: &|id| data.npc.exist(id),
        doodad: &|id| data.doodad.exist(id),
        transfer: &no,
        gimmick: &no,
        slave: &no,
    };
    let folder = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("app/Data/Worlds")
        .join(GREATER);
    server
        .systems
        .npcs
        .spawns
        .get_or_create(&world)
        .load_spawn_files(&server, &folder, &exists)
        .unwrap();
    (server, world)
}

/// Spawning every Greater Glutton placement gives one Glutton per placement and one in the
/// pack north of the Wailing Ranch.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs AAEMU_COMPACT_DB"]
async fn real_howling_greater_gluttons_spawn_once_per_recorded_npc() {
    let Ok(db) = std::env::var("AAEMU_COMPACT_DB") else {
        return;
    };
    let (server, world) = load_greater(&db);
    let m = server.systems.npcs.spawns.get(world.id).unwrap();
    let mut placements = 0;
    for spawners in m.get_all_spawners().into_values() {
        if spawners.iter().any(|s| s.unit_id == GREATER_GLUTTON) {
            placements += 1;
            for s in &spawners {
                s.do_spawn(&server);
            }
        }
    }
    let gluttons: Vec<_> = world
        .all_npcs()
        .into_iter()
        .filter(|n| n.data().unit.template_id == GREATER_GLUTTON)
        .map(|n| {
            let t = n.data().unit.transform;
            (t.x, t.y)
        })
        .collect();
    assert_eq!(gluttons.len(), placements);
    let north_pack = gluttons
        .iter()
        .filter(|(x, y)| (565.0..610.0).contains(x) && (525.0..555.0).contains(y))
        .count();
    assert_eq!(north_pack, 1, "{gluttons:?}");
}

/// The r208022 client files and a server whose collision loads them.
pub(super) fn pak_server() -> Option<Arc<GameServer>> {
    use crate::data::client_files::ClientFileManager;
    use crate::data::world_templates::WorldTemplates;
    use crate::systems::npcs::heightmap::{HeightmapConfig, HeightmapWorlds};
    let pak = std::env::var("AAEMU_GAME_PAK").ok()?;
    let files = Arc::new(ClientFileManager::from_sources(&[pak], &app_path()));
    let worlds = WorldTemplates::load(&files, &app_path()).expect("world templates");
    let hm = Arc::new(HeightmapWorlds::new(
        files.clone(),
        &worlds,
        HeightmapConfig {
            heightmaps_enable: true,
            geo_data_mode: true,
            pre_load_terrain: false,
            placement_strict_surface: false,
        },
    ));
    let mut config = crate::config::AppConfig {
        id: 1,
        ..Default::default()
    };
    config.connections.mysql_provider.host = "127.0.0.1".into();
    config.connections.mysql_provider.port = 1;
    config.world.geo_data_mode = true;
    let db = sqlx::mysql::MySqlPoolOptions::new()
        .acquire_timeout(std::time::Duration::from_millis(200))
        .connect_lazy_with(config.connections.mysql_provider.connect_options());
    let mut data = crate::data::GameData::empty();
    data.worlds = worlds;
    let server = GameServer::new(config, db, data);
    server.systems.npcs.heightmaps.install(hm);
    Some(Arc::new(server))
}

/// Each Greater gate's width axis spans its doorway: the static walls are close on both sides
/// along the width axis and the passage is open through it. The facing comes from the spawn
/// file. The width axis is the model's local X for the battle doors and local Y for the
/// `ezna_city_irongate_default` gates.
#[tokio::test]
#[ignore = "needs AAEMU_GAME_PAK"]
async fn real_howling_greater_gates_span_their_doorways() {
    use crate::systems::ai::collision::{self, query};
    let Some(server) = pak_server() else {
        return;
    };
    let template = server
        .game_data
        .worlds
        .get_world_template_by_name(GREATER)
        .unwrap()
        .clone();
    let instance = 100;
    let _world = server
        .world
        .create_world_instance(Arc::new(template), instance);
    // (spawn Id, width along local Y)
    let gates: &[(u64, bool)] = &[
        (135, false), // Stone Gate, Weeping Charnel House
        (136, false),
        (137, false),
        (138, false),
        (163, true),  // Iron Gate, vine room
        (165, true),  // Iron Gate
        (195, true),  // Door
        (197, true),  // Iron Gate
        (199, true),  // Howling Abyss Gate, Weeping Charnel House
        (202, true),  // Iron Gate
        (207, false), // Stone Gate (boss04)
    ];
    let rows = spawn_rows(GREATER, "doodad_spawns.json");
    let distance = |from: [f32; 3], dir: (f32, f32)| {
        let to = [from[0] + dir.0 * 20.0, from[1] + dir.1 * 20.0, from[2]];
        collision::raycast(
            &server,
            instance,
            from,
            to,
            query::mask::STATIC_TERRAIN,
            query::ray_flags::DEFAULT,
        )
        .flatten()
        .map_or(f32::INFINITY, |h| {
            (h.pos.x - from[0]).hypot(h.pos.y - from[1])
        })
    };
    for &(id, width_along_y) in gates {
        let row = rows
            .iter()
            .find(|r| r["Id"].as_u64() == Some(id))
            .expect("gate row");
        let [x, y, z, yaw] = pos(row);
        let yaw = (yaw as f32).to_radians();
        let width = if width_along_y {
            yaw + std::f32::consts::FRAC_PI_2
        } else {
            yaw
        };
        let (wx, wy) = (width.cos(), width.sin());
        let at = [x as f32, y as f32, z as f32 + 1.5];
        let sides = [distance(at, (wx, wy)), distance(at, (-wx, -wy))];
        let through = [distance(at, (-wy, wx)), distance(at, (wy, -wx))];
        assert!(
            sides.iter().all(|d| *d < 3.5),
            "gate {id} ({}): width axis reaches {sides:?}",
            row["Title"]
        );
        assert!(
            through.iter().any(|d| *d > 5.0),
            "gate {id} ({}): passage blocked {through:?}",
            row["Title"]
        );
    }
}

/// The fallback proxies are the client models' `proxy` cylinders in model space (the proxy
/// node's rotation applied), and the server reads the same ones from the client files.
/// `barrel_grape_e.cgf` (the Bomber keg): the raw primitive's axis is its node's Z, but the node
/// is turned so the cylinder lies along model X, centred on the origin: the model already lies
/// on its side. `barrel_oak_b.cgf` (Sorvell's barrel 39): upright along model Z with its base on
/// the origin, so the server must lift the origin off the floor whenever the barrel tilts.
#[tokio::test]
#[ignore = "needs AAEMU_GAME_PAK"]
async fn real_barrel_proxies_match_the_client_models() {
    use super::gimmick::manager::{cylinder_proxy, KEG_PROXY_CYLINDER, OAK_BARREL_PROXY_CYLINDER};
    use super::gimmick::GimmickTemplate;
    use crate::systems::ai::collision::{self, cells, models};
    use aaemu_physics::geometry::primitives::Primitive;
    let Some(server) = pak_server() else {
        return;
    };
    let files = collision::files(&server).expect("client files");
    for (model_path, fallback) in [
        // Trailing space as in the `gimmicks` row.
        (
            "objects/env/01_nuia/001_ndeco/old/barrel_grape_e.cgf ",
            KEG_PROXY_CYLINDER,
        ),
        (
            r"Objects\Env\01_nuia\001_ndeco\old\barrel_oak_b.cgf",
            OAK_BARREL_PROXY_CYLINDER,
        ),
    ] {
        let path = cells::normalize_model_path(model_path);
        let bytes = files.read(&path).expect("barrel model");
        let model = models::load_model(&path, &bytes)
            .unwrap()
            .expect("barrel physics");
        let part = model
            .parts
            .iter()
            .find(|p| p.slot == models::phys_slot::DEFAULT)
            .expect("proxy");
        let Some(Primitive::Cylinder(c)) = part.geom.geom.primitive(0) else {
            panic!("{path}: proxy is not a cylinder");
        };
        let turn = |v| part.frame.map_or(v, |f| f.q.rotate(v));
        let (center, axis) = (turn(c.center), turn(c.axis));
        // Within 5 mm: the keg proxy sits 3 mm off its origin.
        let near = |a: f32, b: f32| (a - b).abs() < 5e-3;
        assert!(
            near(c.r, fallback.r) && near(c.hh, fallback.hh),
            "{path}: {c:?}"
        );
        // The axis sign is free (a cylinder is symmetric along it).
        let dot = axis.x * fallback.axis[0] + axis.y * fallback.axis[1] + axis.z * fallback.axis[2];
        assert!(dot.abs() > 0.999, "{path}: axis {axis:?}");
        assert!(
            near(center.x, fallback.center[0])
                && near(center.y, fallback.center[1])
                && near(center.z, fallback.center[2]),
            "{path}: centre {center:?}"
        );
        let template = GimmickTemplate {
            model_path: model_path.into(),
            ..Default::default()
        };
        let read = cylinder_proxy(&server, &template, 1.0).expect("server proxy");
        assert!(
            near(read.r, fallback.r) && near(read.hh, fallback.hh),
            "{read:?}"
        );
        assert!(near(read.center[2], fallback.center[2]), "{read:?}");
    }
}

/// Greater carried two Normal mobs in the pack at (502, 506): Blackscale Corps Archer 11261
/// (level 44) and Combatant 11754 (level 41). The C# spawn file recorded them at Normal's
/// placements of the same pack (Normal has 11261 at the same point and 11938 where Greater
/// had 11754). Both come from Normal's group spawners (`울부짖는 구렁텅이_상위 그룹` 13197 and
/// `_하위 그룹` 13195). Greater's own groups (`영던_...` 14442 and 14453) list the Greater
/// template of every member in the same order: 11261 -> 12768 and 11754 -> 12773.
///
/// Every hostile Greater spawn is a Greater template: level 45 or more (Greater's mobs are
/// 45-50, Normal's 40-44) and no template Normal places. Normal's bosses are level 45, so the
/// level alone would not tell them apart.
#[test]
#[ignore = "needs AAEMU_COMPACT_DB"]
fn real_howling_greater_hostile_spawns_are_greater_templates() {
    let Ok(db) = std::env::var("AAEMU_COMPACT_DB") else {
        return;
    };
    let conn =
        rusqlite::Connection::open_with_flags(&db, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .unwrap();
    let template = |id: u64| -> (i64, i64) {
        conn.query_row(
            "SELECT level, faction_id FROM npcs WHERE id = ?1",
            [id as i64],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap_or_else(|_| panic!("npc template {id}"))
    };
    let normal: std::collections::HashSet<u64> = spawn_rows(NORMAL, "npc_spawns.json")
        .iter()
        .map(|r| r["UnitId"].as_u64().unwrap())
        .collect();
    let mut hostile = 0;
    for row in spawn_rows(GREATER, "npc_spawns.json") {
        let unit = row["UnitId"].as_u64().unwrap();
        let (level, faction) = template(unit);
        // Faction 1 is the friendly faction of the event NPCs (Godfrey's staging actor, the
        // captives, the cut-scene helpers).
        if faction == 1 {
            continue;
        }
        hostile += 1;
        assert!(
            level >= 45,
            "Greater {} {unit} at {:?} is level {level}",
            row["Title"],
            pos(&row)
        );
        assert!(
            !normal.contains(&unit),
            "Greater {} {unit} at {:?} is a Normal template",
            row["Title"],
            pos(&row)
        );
    }
    assert!(hostile > 150, "{hostile} hostile rows");
    let members = |spawner: i64| -> Vec<i64> {
        let mut s = conn
            .prepare("SELECT member_id FROM npc_spawner_npcs WHERE npc_spawner_id = ?1 ORDER BY member_id")
            .unwrap();
        s.query_map([spawner], |r| r.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    };
    for (normal_group, greater_group, normal_unit, greater_unit, at) in [
        (13197, 14442, 11261, 12768, [502.514, 507.952]),
        (13195, 14453, 11754, 12773, [500.986, 510.412]),
    ] {
        let n = members(normal_group);
        let g = members(greater_group);
        let i = n.iter().position(|m| *m == normal_unit).unwrap();
        assert_eq!(g[i], greater_unit, "group {greater_group} member {i}");
        let name = |id: i64| -> String {
            conn.query_row("SELECT name FROM npcs WHERE id = ?1", [id], |r| r.get(0))
                .unwrap()
        };
        assert_eq!(name(normal_unit), name(greater_unit), "the same mob");
        let row = spawn_rows(GREATER, "npc_spawns.json")
            .into_iter()
            .find(|r| {
                let p = pos(r);
                (p[0] - at[0]).abs() < 0.01 && (p[1] - at[1]).abs() < 0.01
            })
            .expect("the pack row");
        assert_eq!(row["UnitId"].as_u64(), Some(greater_unit as u64));
    }
}

/// #28: Greater backflow water levers 6365/6366 and water controller 6367 carry their authored
/// logic families (30117/30118/30119), lever 6366 starts in group 16844 (not invalid 36576),
/// and the server tracks the rising backflow water volume through both stages.
#[test]
fn howling_backflow_chamber_and_greater_wiring() {
    use crate::systems::ai::physics::water::WaterBodies;
    use crate::systems::skills::controllers::Vec3;

    let rows = spawn_rows(GREATER, "doodad_spawns.json");
    let find = |id: u64| {
        rows.iter()
            .find(|r| r["Id"].as_u64() == Some(id))
            .unwrap_or_else(|| panic!("Greater doodad Id {id}"))
    };
    let lever1 = find(204);
    let lever2 = find(205);
    let backflow = find(206);
    assert_eq!(lever1["UnitId"].as_u64(), Some(6365));
    assert_eq!(lever1["FamilyId"].as_u64(), Some(30117));
    assert_eq!(lever1["funcGroupId"].as_u64(), Some(16841));
    assert_eq!(lever2["UnitId"].as_u64(), Some(6366));
    assert_eq!(lever2["FamilyId"].as_u64(), Some(30118));
    assert_eq!(lever2["funcGroupId"].as_u64(), Some(16844));
    assert_eq!(backflow["UnitId"].as_u64(), Some(6367));
    assert_eq!(backflow["FamilyId"].as_u64(), Some(30119));
    assert_eq!(backflow["funcGroupId"].as_u64(), Some(16847));

    let anchor = Vec3::new(479.236, 615.02, 152.8904);
    let yaw = (-2.000_479_2_f32).to_radians();
    let water = WaterBodies::new(100.0);
    // Stage 1: +13.8 m rise puts the lower chamber around Lever 1 (Z 154.6) underwater.
    water.set_backflow_level(anchor, yaw, 13.8, 0.0);
    let lower = Vec3::new(469.2, 585.8, 156.0);
    assert!(
        water.is_water(lower).is_some(),
        "stage 1 covers the lower backflow chamber"
    );
    let stage1_surface = water.get_water_surface(lower).0;
    assert!(
        (stage1_surface - 164.66).abs() < 0.2,
        "stage 1 surface {stage1_surface}"
    );
    // Stage 2: additional +3.9 m brings the surface up near Lever 2 (Z 169.3).
    water.set_backflow_level(anchor, yaw, 13.851 + 3.9, 0.0);
    let upper = Vec3::new(484.9, 576.1, 168.0);
    assert!(
        water.is_water(upper).is_some(),
        "stage 2 reaches the upper backflow chamber"
    );
    let stage2_surface = water.get_water_surface(upper).0;
    assert!(
        (stage2_surface - 168.61).abs() < 0.2,
        "stage 2 surface {stage2_surface}"
    );
}

/// #26 and #31: both Howling Abyss worlds place six elevated Blackscale Corps Cannons and assign
/// the authored `AIPath_265_goliard87_*` patrol loops to their roaming Gluttons.
#[test]
fn howling_cannons_and_glutton_patrol_routes() {
    for (world, cannon_id) in [(NORMAL, 87_u64), (GREATER, 111_u64)] {
        let cannons = spawn_rows(world, "slave_spawns.json");
        assert_eq!(cannons.len(), 6, "{world} places six cannons");
        for row in &cannons {
            assert_eq!(row["UnitId"].as_u64(), Some(cannon_id));
            let z = pos(row)[2];
            assert!(
                z > 178.0,
                "{world} cannon {} stays on elevated ledge (Z {z})",
                row["Id"]
            );
        }
    }

    let check_paths = |world: &str, expected: &[(u64, &str)]| {
        let rows = spawn_rows(world, "npc_spawns.json");
        for &(id, path) in expected {
            let matching: Vec<_> = rows
                .iter()
                .filter(|r| r["Id"].as_u64() == Some(id))
                .collect();
            assert!(!matching.is_empty(), "{world}: missing Glutton Id {id}");
            for row in matching {
                assert_eq!(
                    row["FollowPath"].as_str(),
                    Some(path),
                    "{world}: Glutton Id {id} FollowPath"
                );
            }
        }
    };
    check_paths(
        NORMAL,
        &[
            (28240, "AIPath_265_goliard87_10"),
            (38889, "AIPath_265_goliard87_22"),
            (65104, "AIPath_265_goliard87_30"),
            (42626, "AIPath_265_goliard87_31"),
            (38483, "AIPath_265_goliard87_63"),
        ],
    );
    check_paths(
        GREATER,
        &[
            (118436, "AIPath_265_goliard87_10"),
            (90275, "AIPath_265_goliard87_22"),
            (63555, "AIPath_265_goliard87_30"),
            (125190, "AIPath_265_goliard87_31"),
            (20117, "AIPath_265_goliard87_46"),
            (76802, "AIPath_265_goliard87_48"),
            (85036, "AIPath_265_goliard87_63"),
        ],
    );
}

/// #31: every Glutton `FollowPath` in Normal and Greater exists as a closed designer loop in
/// r208022's `areasmission0.bai` and passes near the Glutton's spawn point on the same floor.
#[test]
#[ignore = "needs AAEMU_GAME_PAK"]
fn real_client_howling_glutton_patrols_match_bai_routes() {
    use crate::data::client_files::ClientFileManager;
    use crate::systems::ai::framework::DESIGNER_PATH_OPEN_GAP;
    use crate::systems::ai::geodata::bai::AreasMission;
    use crate::systems::skills::controllers::Vec3;

    let Ok(pak) = std::env::var("AAEMU_GAME_PAK") else {
        return;
    };
    let files = ClientFileManager::from_sources(&[pak], &app_path());
    for (world, zone) in [(NORMAL, 265_u32), (GREATER, 280_u32)] {
        let data = files
            .read_file(&format!(
                "game/worlds/{world}/zone/{zone}/areasmission0.bai"
            ))
            .expect("areasmission0.bai");
        let areas = AreasMission::read(&data, zone, Vec3::new(0.0, 0.0, 0.0), &Default::default())
            .expect("areas parse");
        let mut checked = 0;
        for row in spawn_rows(world, "npc_spawns.json") {
            let Some(name) = row["FollowPath"].as_str().filter(|s| !s.is_empty()) else {
                continue;
            };
            let path = areas
                .designer_paths
                .iter()
                .find(|p| p.name == name)
                .unwrap_or_else(|| panic!("{world}: missing {name} in zone {zone} areasmission0"));
            assert!(path.points.len() >= 4, "{world}: {name} points");
            let first = path.points[0];
            let last = *path.points.last().unwrap();
            assert!(
                (first.x - last.x).hypot(first.y - last.y) <= DESIGNER_PATH_OPEN_GAP,
                "{world}: {name} is a closed patrol loop"
            );
            let p = pos(&row);
            let min_xy = path
                .points
                .iter()
                .map(|pt| (pt.x - p[0] as f32).hypot(pt.y - p[1] as f32))
                .fold(f32::INFINITY, f32::min);
            let min_z = path
                .points
                .iter()
                .map(|pt| (pt.z - p[2] as f32).abs())
                .fold(f32::INFINITY, f32::min);
            assert!(
                min_xy < 8.0 && min_z < 2.0,
                "{world}: Id {} ({name}) too far from route: xy={min_xy:.2}m z={min_z:.2}m",
                row["Id"]
            );
            checked += 1;
        }
        assert!(checked >= 5, "{world}: checked {checked} patrol routes");
    }
}

/// #26: spawning Howling Abyss level cannons (Normal 87, Greater 111) keeps their authored ledge
/// heights instead of snapping them down to the dungeon's terrain heightfield (~116.7 m).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs AAEMU_COMPACT_DB and AAEMU_GAME_PAK"]
async fn real_howling_cannons_keep_authored_z_on_spawn() {
    use crate::data::client_files::ClientFileManager;
    use crate::data::world_templates::WorldTemplate;
    use crate::data::GameData;
    use crate::systems::npcs::heightmap::{HeightmapConfig, HeightmapWorlds};
    use crate::systems::DataLoadCtx;
    use crate::test_support::test_server_with_world;

    let (Ok(db), Ok(pak)) = (
        std::env::var("AAEMU_COMPACT_DB"),
        std::env::var("AAEMU_GAME_PAK"),
    ) else {
        return;
    };
    let conn =
        rusqlite::Connection::open_with_flags(&db, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .expect("compact db");
    let app = app_path();
    let files = Arc::new(ClientFileManager::from_sources(&[pak], &app));
    let ctx = DataLoadCtx {
        conn: &conn,
        app_path: &app,
        files: &files,
        language: "en_us",
    };
    for (world_name, zone, cannon_id) in [(NORMAL, 265_u32, 87_u32), (GREATER, 280_u32, 111_u32)] {
        let mut data = GameData::empty();
        data.systems.vehicles = crate::systems::vehicles::Data::load(&ctx).expect("vehicles data");
        let template = WorldTemplate::synthetic(0, world_name, 32, 32, zone);
        let server = Arc::new(test_server_with_world(data, template));
        server.set_self();
        let world_tpl = server
            .game_data
            .worlds
            .get_world_template_by_name(world_name)
            .expect("world template")
            .clone();
        let world = server.world.create_world_instance(Arc::new(world_tpl), 2);
        let hm = Arc::new(HeightmapWorlds::new(
            files.clone(),
            &server.game_data.worlds,
            HeightmapConfig {
                heightmaps_enable: true,
                geo_data_mode: false,
                pre_load_terrain: false,
                placement_strict_surface: false,
            },
        ));
        server.systems.npcs.heightmaps.install(hm);
        let no = |_: u32| false;
        let exists = TemplateExists {
            npc: &no,
            doodad: &no,
            transfer: &no,
            gimmick: &no,
            slave: &|id| {
                server
                    .game_data
                    .systems
                    .vehicles
                    .slave_templates
                    .contains_key(&id)
            },
        };
        let folder = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("app/Data/Worlds")
            .join(world_name);
        let spawners = server.systems.npcs.spawns.get_or_create(&world);
        spawners
            .load_spawn_files(&server, &folder, &exists)
            .unwrap();
        spawners.spawn_other_spawners(&server);
        let cannons: Vec<_> = world
            .all_slaves()
            .into_iter()
            .filter(|s| s.data().unit.template_id == cannon_id)
            .collect();
        assert_eq!(cannons.len(), 6, "{world_name} spawned all six cannons");
        for cannon in cannons {
            let t = cannon.data().unit.transform;
            assert!(
                t.z > 178.0,
                "{world_name} cannon {} snapped below its ledge: ({}, {}, {})",
                cannon.obj_id,
                t.x,
                t.y,
                t.z
            );
        }
    }
}
