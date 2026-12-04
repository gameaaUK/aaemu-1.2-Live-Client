//! Regression tests for the verified 10.x (ArcheAge Returns r575) -> 1.2 data backfills:
//!
//! * 7 missing open-zone `district_return_points` added to `Data/Portal/respawns.json`;
//! * 112 existing 1.2 doodads patched with verified 1.2-referenced `FamilyId`s;
//! * missing 1.2-valid dungeon/instance doodads (`instance_prologue`, `instance_training_camp`,
//!   `instance_nachashgar_easy`, `instance_immortal_isle*`, `instance_library`);
//! * missing 1.2-referenced scripted event spawners (`NpcSpawnerIds`) across 6 worlds;
//! * missing 1.2-valid open-zone & instance static slaves (`slave_spawns*.json`);
//! * idempotent SQL patches for the 22 Unidentified Greatclubs (`packs 9734-9755`) and Dahuta
//!   rare boss drop rates (`packs 8192, 9612`).

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use rusqlite::Connection;

use crate::data::world_data::{parse_lenient_json, Portal};
use crate::systems::npcs::doodad::spawner::{
    parse_list, DoodadSpawnerDef, NpcSpawnerDef, SimpleSpawnerDef,
};

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(3)
        .expect("repo root")
        .to_path_buf()
}

fn app_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("app")
}

#[test]
fn backfill_10x_respawns_parse_and_include_seven_open_zone_points() {
    let text =
        std::fs::read_to_string(app_root().join("Data/Portal/respawns.json")).expect("respawns");
    let portals: Vec<Portal> = parse_lenient_json(&text).expect("respawns parse");
    let mut ids = HashSet::new();
    let mut sub_zones = HashSet::new();
    for p in &portals {
        assert!(ids.insert(p.id), "duplicate respawn Id {}", p.id);
        assert!(
            sub_zones.insert(p.sub_zone_id),
            "duplicate respawn SubZoneId {} (Id {})",
            p.sub_zone_id,
            p.id
        );
    }
    for expected_id in [202u32, 205, 211, 212, 381, 407, 678] {
        let p = portals
            .iter()
            .find(|p| p.id == expected_id)
            .unwrap_or_else(|| panic!("missing backfilled respawn Id {expected_id}"));
        assert_eq!(p.sub_zone_id, 10_000 + expected_id);
        assert!(p.x.is_finite() && p.y.is_finite() && p.z.is_finite());
        assert!(p.x > 10_000.0 && p.y > 5_000.0 && p.z > 100.0);
    }
}

#[test]
fn backfill_10x_doodad_family_ids_are_wired() {
    let checks: &[(&str, usize, &[u32])] = &[
        (
            "instance_howling_abyss",
            14,
            &[30015, 30017, 30018, 30019, 30020, 30050],
        ),
        (
            "instance_howling_abyss_2",
            13,
            &[30100, 30101, 30103, 30105, 30115, 30200],
        ),
        (
            "instance_sal_temple",
            5,
            &[30007, 30008, 30010, 30013, 30014],
        ),
        (
            "instance_nachashgar",
            6,
            &[50106, 50110, 50114, 30300, 30306, 30308],
        ),
        (
            "main_world",
            71,
            &[
                1028, 1029, 1031, 1032, 1033, 10045, 15809, 15810, 30036, 50001, 90000,
            ],
        ),
        ("instance_immortal_isle", 1, &[60000]),
        ("instance_immortal_isle_easy", 2, &[60005]),
    ];
    for &(world, min_nonzero, required_fams) in checks {
        let path = app_root()
            .join("Data/Worlds")
            .join(world)
            .join("doodad_spawns.json");
        let text = std::fs::read_to_string(&path).expect("doodad_spawns.json");
        let defs = parse_list(&text, DoodadSpawnerDef::from_json).expect("doodad parse");
        let nonzero = defs.iter().filter(|d| d.family_id > 0).count();
        assert!(
            nonzero >= min_nonzero,
            "{world}: expected at least {min_nonzero} non-zero FamilyIds, got {nonzero}"
        );
        let fams: HashSet<u32> = defs.iter().map(|d| d.family_id).collect();
        for &fam in required_fams {
            assert!(fams.contains(&fam), "{world}: missing FamilyId {fam}");
        }
    }
}

#[test]
fn backfill_10x_spawn_files_parse_cleanly() {
    let doodad_files: &[(&str, &str, usize)] = &[
        ("instance_prologue", "doodad_spawns.json", 3),
        ("instance_training_camp", "doodad_spawns.json", 14),
        ("instance_nachashgar_easy", "doodad_spawns.json", 888),
        ("instance_immortal_isle", "doodad_spawns_10x.json", 6),
        ("instance_immortal_isle_easy", "doodad_spawns_10x.json", 12),
        ("instance_library", "doodad_spawns_10x.json", 113),
    ];
    for &(world, file, expected_len) in doodad_files {
        let path = app_root().join("Data/Worlds").join(world).join(file);
        let text = std::fs::read_to_string(&path).expect("doodad file");
        let defs = parse_list(&text, DoodadSpawnerDef::from_json)
            .unwrap_or_else(|e| panic!("{world}/{file}: {e}"));
        assert_eq!(defs.len(), expected_len, "{world}/{file}");
        for d in &defs {
            let p = d.base.position;
            assert!(
                p.x.is_finite() && p.y.is_finite() && p.z.is_finite() && p.yaw.is_finite(),
                "{world}/{file}: non-finite position {p:?}"
            );
        }
    }

    let event_files: &[(&str, &str, usize)] = &[
        ("instance_immortal_isle", "npc_spawns_10x_events.json", 93),
        (
            "instance_immortal_isle_easy",
            "npc_spawns_10x_events.json",
            20,
        ),
        ("instance_nachashgar", "npc_spawns_10x_events.json", 341),
        ("instance_nachashgar_easy", "npc_spawns.json", 502),
        ("instance_library", "npc_spawns_10x_events.json", 173),
        ("main_world", "npc_spawns_10x_events.json", 175),
    ];
    for &(world, file, expected_len) in event_files {
        let path = app_root().join("Data/Worlds").join(world).join(file);
        let text = std::fs::read_to_string(&path).expect("event npc file");
        let defs = parse_list(&text, NpcSpawnerDef::from_json)
            .unwrap_or_else(|e| panic!("{world}/{file}: {e}"));
        assert_eq!(defs.len(), expected_len, "{world}/{file}");
        let mut seen = HashSet::new();
        for d in &defs {
            assert_eq!(
                d.npc_spawner_ids.len(),
                1,
                "{world}/{file}: expected single NpcSpawnerIds entry"
            );
            let sid = d.npc_spawner_ids[0];
            assert!(
                sid > 0 && seen.insert(sid),
                "{world}/{file}: dup spawner {sid}"
            );
        }
    }

    let slave_files: &[(&str, &str, usize)] = &[
        ("main_world", "slave_spawns_10x.json", 119),
        ("instance_prologue", "slave_spawns.json", 2),
        ("arche_mall_world", "slave_spawns.json", 4),
    ];
    for &(world, file, expected_len) in slave_files {
        let path = app_root().join("Data/Worlds").join(world).join(file);
        let text = std::fs::read_to_string(&path).expect("slave file");
        let defs = parse_list(&text, SimpleSpawnerDef::from_json)
            .unwrap_or_else(|e| panic!("{world}/{file}: {e}"));
        assert_eq!(defs.len(), expected_len, "{world}/{file}");
    }
}

#[test]
fn backfill_10x_sql_patches_are_valid_and_idempotent() {
    let conn = Connection::open_in_memory().expect("in-memory sqlite");
    conn.execute_batch(
        "CREATE TABLE loots (
            id INT, \"group\" INT, item_id INT, drop_rate INT,
            min_amount INT, max_amount INT, loot_pack_id INT,
            grade_id INT, always_drop TEXT
        );
        CREATE TABLE loot_groups (
            id INT, pack_id INT, group_no INT, drop_rate INT,
            item_grade_distribution_id INT
        );",
    )
    .expect("create schema");

    let patch_dir = repo_root().join("SQL/patches/compact");
    let greatclubs =
        std::fs::read_to_string(patch_dir.join("2026-12-02-unidentified-greatclub-loots.sql"))
            .expect("greatclubs sql");
    let dahuta =
        std::fs::read_to_string(patch_dir.join("2026-12-02-dahuta-missing-loot-groups.sql"))
            .expect("dahuta sql");

    // Apply both patches twice to prove idempotency.
    for _ in 0..2 {
        conn.execute_batch(&greatclubs).expect("apply greatclubs");
        conn.execute_batch(&dahuta).expect("apply dahuta");
    }

    let loot_count: i64 = conn
        .query_row("SELECT COUNT(*) FROM loots", [], |r| r.get(0))
        .unwrap();
    let lg_count: i64 = conn
        .query_row("SELECT COUNT(*) FROM loot_groups", [], |r| r.get(0))
        .unwrap();
    assert_eq!(loot_count, 22, "22 Unidentified Greatclubs");
    assert_eq!(lg_count, 24, "22 Greatclubs + 2 Dahuta loot_groups");

    let last_item: i64 = conn
        .query_row(
            "SELECT item_id FROM loots WHERE loot_pack_id = 9755",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(last_item, 35870, "East Ishvaran Greatclub");

    let dahuta_10: i64 = conn
        .query_row(
            "SELECT drop_rate FROM loot_groups WHERE pack_id = 8192 AND group_no = 1",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let dahuta_5: i64 = conn
        .query_row(
            "SELECT drop_rate FROM loot_groups WHERE pack_id = 9612 AND group_no = 1",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(dahuta_10, 125_000, "1.25% Fusciafin");
    assert_eq!(dahuta_5, 100_000, "1.00% Arcadian Seafoam");
}

#[test]
#[ignore = "needs AAEMU_COMPACT_DB"]
fn real_data_backfill_10x_all_ids_and_sql_patches_verified_against_1_2() {
    use crate::data::items::ItemData;
    use crate::systems::economy::loot::{generate_pack_v2, LootConfig, LootRng};
    use crate::systems::economy::loot_data::LootData;
    use rusqlite::OpenFlags;

    let Ok(db_path) = std::env::var("AAEMU_COMPACT_DB") else {
        return;
    };
    let conn = Connection::open_with_flags(&db_path, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();

    let load_set = |sql: &str| -> HashSet<u32> {
        let mut st = conn.prepare(sql).unwrap();
        st.query_map([], |r| r.get::<_, u32>(0))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    };

    let npcs = load_set("SELECT id FROM npcs");
    let doodads = load_set("SELECT id FROM doodad_almighties");
    let slaves = load_set("SELECT id FROM slaves");
    let eff_spawners = load_set(
        "SELECT DISTINCT spawner_id FROM npc_spawner_spawn_effects WHERE spawner_id IS NOT NULL
         UNION SELECT DISTINCT spawner_id FROM npc_spawner_despawn_effects WHERE spawner_id IS NOT NULL",
    );
    let drp_rps = load_set(
        "SELECT DISTINCT return_point_id FROM district_return_points WHERE return_point_id IS NOT NULL",
    );
    let ref_fams = load_set(
        "SELECT DISTINCT doodad_family_id FROM sphere_doodad_interacts WHERE doodad_family_id > 0
         UNION SELECT DISTINCT family_id FROM doodad_func_logic_family_providers WHERE family_id > 0
         UNION SELECT DISTINCT family_id FROM doodad_func_logic_family_subscribers WHERE family_id > 0",
    );

    // 1. All 7 backfilled respawns exist in 1.2 district_return_points.
    for rp in [202u32, 205, 211, 212, 381, 407, 678] {
        assert!(
            drp_rps.contains(&rp),
            "RP {rp} missing in 1.2 district_return_points"
        );
    }

    // 2. All backfilled doodads have valid 1.2 templates and valid 1.2 referenced FamilyIds.
    for (world, file) in [
        ("instance_prologue", "doodad_spawns.json"),
        ("instance_training_camp", "doodad_spawns.json"),
        ("instance_nachashgar_easy", "doodad_spawns.json"),
        ("instance_immortal_isle", "doodad_spawns_10x.json"),
        ("instance_immortal_isle_easy", "doodad_spawns_10x.json"),
        ("instance_library", "doodad_spawns_10x.json"),
    ] {
        let text =
            std::fs::read_to_string(app_root().join("Data/Worlds").join(world).join(file)).unwrap();
        for d in parse_list(&text, DoodadSpawnerDef::from_json).unwrap() {
            assert!(
                doodads.contains(&d.base.unit_id),
                "{world}/{file}: invalid 1.2 doodad {}",
                d.base.unit_id
            );
            if d.family_id > 0 {
                assert!(
                    ref_fams.contains(&d.family_id),
                    "{world}/{file}: unreferenced FamilyId {}",
                    d.family_id
                );
            }
        }
    }

    // 3. All backfilled event spawners have valid 1.2 NPCs & 1.2 spawn/despawn effect references.
    for (world, file) in [
        ("instance_immortal_isle", "npc_spawns_10x_events.json"),
        ("instance_immortal_isle_easy", "npc_spawns_10x_events.json"),
        ("instance_nachashgar", "npc_spawns_10x_events.json"),
        ("instance_nachashgar_easy", "npc_spawns.json"),
        ("instance_library", "npc_spawns_10x_events.json"),
        ("main_world", "npc_spawns_10x_events.json"),
    ] {
        let text =
            std::fs::read_to_string(app_root().join("Data/Worlds").join(world).join(file)).unwrap();
        for d in parse_list(&text, NpcSpawnerDef::from_json).unwrap() {
            assert!(
                npcs.contains(&d.base.unit_id),
                "{world}/{file}: invalid 1.2 NPC {}",
                d.base.unit_id
            );
            for sid in d.npc_spawner_ids {
                assert!(
                    eff_spawners.contains(&sid),
                    "{world}/{file}: spawner {sid} not in 1.2 spawn/despawn effects"
                );
            }
        }
    }

    // 4. All backfilled slaves have valid 1.2 slave templates.
    for (world, file) in [
        ("main_world", "slave_spawns_10x.json"),
        ("instance_prologue", "slave_spawns.json"),
        ("arche_mall_world", "slave_spawns.json"),
    ] {
        let text =
            std::fs::read_to_string(app_root().join("Data/Worlds").join(world).join(file)).unwrap();
        for d in parse_list(&text, SimpleSpawnerDef::from_json).unwrap() {
            assert!(
                slaves.contains(&d.base.unit_id),
                "{world}/{file}: invalid 1.2 slave {}",
                d.base.unit_id
            );
        }
    }

    // 5. Verify both SQL patches against a copy of real 1.2 loot tables + generate_pack_v2!
    let mem = Connection::open_in_memory().unwrap();
    let escaped = db_path.replace('\'', "''");
    mem.execute_batch(&format!(
        "ATTACH DATABASE '{escaped}' AS src;
         CREATE TABLE loots AS SELECT * FROM src.loots;
         CREATE TABLE loot_groups AS SELECT * FROM src.loot_groups;
         CREATE TABLE loot_actability_groups AS SELECT * FROM src.loot_actability_groups;
         CREATE TABLE loot_pack_dropping_npcs AS SELECT * FROM src.loot_pack_dropping_npcs;
         CREATE TABLE item_grade_distributions AS SELECT * FROM src.item_grade_distributions;
         DETACH DATABASE src;"
    ))
    .unwrap();

    let patch_dir = repo_root().join("SQL/patches/compact");
    for patch in [
        "2026-12-02-unidentified-greatclub-loots.sql",
        "2026-12-02-dahuta-missing-loot-groups.sql",
    ] {
        let sql = std::fs::read_to_string(patch_dir.join(patch)).unwrap();
        mem.execute_batch(&sql).unwrap();
        mem.execute_batch(&sql).unwrap(); // idempotent
    }

    let loot_data = LootData::load(&mem).unwrap();
    let mut item_data = ItemData::default();
    // Load real 1.2 grade distributions into ItemData via ItemData::load_grade_distributions?
    // Verify via direct SQL query that every greatclub's igd exists in 1.2 item_grade_distributions.
    let igds = load_set("SELECT id FROM item_grade_distributions");
    struct FixedRng(u64);
    impl LootRng for FixedRng {
        fn next_i32(&mut self, min: i32, max: i32) -> i32 {
            if min >= max {
                return min;
            }
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1);
            min + ((self.0 >> 33) % (max - min) as u64) as i32
        }
        fn next_f32(&mut self) -> f32 {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1);
            (self.0 >> 40) as f32 / (1u64 << 24) as f32
        }
    }
    let mut rng = FixedRng(0x1234_5678);
    let _ = &mut item_data;
    for pack_id in 9734u32..=9755 {
        let pack = loot_data
            .pack(pack_id)
            .unwrap_or_else(|| panic!("pack {pack_id} missing after patch"));
        let lg = pack
            .group(1)
            .unwrap_or_else(|| panic!("pack {pack_id} group 1 missing after patch"));
        assert!(
            igds.contains(&u32::from(lg.item_grade_distribution_id)),
            "pack {pack_id} igd {} missing in 1.2",
            lg.item_grade_distribution_id
        );
    }

    // Verify Dahuta 8192 (1.25%) and 9612 (1.00%) drop rarely instead of 100%.
    let mut hits_8192 = 0usize;
    let mut hits_9612 = 0usize;
    let p8192 = loot_data.pack(8192).unwrap();
    let p9612 = loot_data.pack(9612).unwrap();
    for _ in 0..20_000 {
        if generate_pack_v2(
            p8192,
            &item_data,
            LootConfig::default(),
            1.0,
            1.0,
            None,
            0,
            None,
            &mut rng,
        )
        .unwrap()
        .iter()
        .any(|g| g.item_id == 30878)
        {
            hits_8192 += 1;
        }
        if generate_pack_v2(
            p9612,
            &item_data,
            LootConfig::default(),
            1.0,
            1.0,
            None,
            0,
            None,
            &mut rng,
        )
        .unwrap()
        .iter()
        .any(|g| g.item_id == 28979)
        {
            hits_9612 += 1;
        }
    }
    assert!(
        (150..=350).contains(&hits_8192),
        "pack 8192 expected ~250/20000 (1.25%), got {hits_8192}"
    );
    assert!(
        (120..=280).contains(&hits_9612),
        "pack 9612 expected ~200/20000 (1.00%), got {hits_9612}"
    );
}
