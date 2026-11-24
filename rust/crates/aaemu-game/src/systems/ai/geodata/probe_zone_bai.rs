//! One-shot diagnostic probe for the Sharpwind Mine / Hadir Farm navmesh cell
//! resolution (`cell 0` warnings). Run with:
//!   AAEMU_GAME_PAK=/mnt/sdb/hybrid/game_pak cargo test -p aaemu-game
//!     --lib probe_instance_zone_bai -- --ignored --nocapture
//! Delete once the zone-key mismatch is understood.
#![allow(dead_code)]
use crate::data::client_files::ClientFileManager;
use crate::data::world_templates::{WorldTemplates, SECTORS_PER_CELL};
use crate::systems::ai::geodata::bai::UsedAreaNames;
use std::sync::Arc;

#[test]
#[ignore = "needs AAEMU_GAME_PAK"]
fn probe_instance_zone_bai() {
    let Ok(pak) = std::env::var("AAEMU_GAME_PAK") else {
        return;
    };
    let app = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("app");
    let files = Arc::new(ClientFileManager::from_sources(&[pak], &app));
    let worlds = WorldTemplates::load(&files, &app).expect("worlds");
    for name in [
        "instance_cuttingwind_deadmine",
        "instance_hadir_farm",
        "instance_howling_abyss",
        "instance_library",
        "main_world",
    ] {
        let Some(t) = worlds.get_world_template_by_name(name) else {
            println!("{name}: NO TEMPLATE");
            continue;
        };
        println!(
            "{name}: cell_x {} cell_y {} zone_keys {:?}",
            t.cell_x, t.cell_y, t.zone_keys
        );
        let mut cell_keys = std::collections::BTreeSet::new();
        for cx in 0..t.cell_x.max(0) {
            for cy in 0..t.cell_y.max(0) {
                let k = t.zone_key_at(cx * SECTORS_PER_CELL, cy * SECTORS_PER_CELL);
                cell_keys.insert(k);
            }
        }
        println!("  cell zone keys: {:?}", cell_keys);
        let folder = format!("game/worlds/{name}");
        let all = files.files_in_directory(&folder, "*.bai", true);
        println!("  bai files in pak: {}", all.len());
        for f in all.iter().take(12) {
            println!("    {}", f);
        }
    }
}

/// The fix check: the Sharpwind Mine's interior cell (0,0) must resolve zone 262's bai
/// through the load_cell fallback (corner sector maps to zone 0).
#[test]
#[ignore = "needs AAEMU_GAME_PAK"]
fn probe_instance_cells_resolve_their_zone_bai() {
    let Ok(pak) = std::env::var("AAEMU_GAME_PAK") else {
        return;
    };
    let app = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("app");
    let files = Arc::new(ClientFileManager::from_sources(&[pak], &app));
    let worlds = WorldTemplates::load(&files, &app).expect("worlds");
    for name in [
        "instance_cuttingwind_deadmine",
        "instance_hadir_farm",
        "instance_sal_temple",
        "instance_howling_abyss",
    ] {
        let t = worlds.get_world_template_by_name(name).expect(name);
        let bai: Arc<dyn super::bai::BaiFiles + Send + Sync> =
            Arc::new(super::ClientBaiFiles(files.clone()));
        let g = super::manager::AiGeoData::new(
            t,
            true,
            bai,
            Arc::new(UsedAreaNames::default()),
            None,
        );
        for (cx, cy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            let grid = g.cell_bai(cx, cy).expect("cell grid");
            let filled = grid.iter().all(|row| row.iter().all(|s| s.is_some()));
            println!("{name} cell ({cx},{cy}): all slots loaded = {filled}");
            assert!(filled, "{name} cell ({cx},{cy}) must load its zone bai");
        }
    }
}
