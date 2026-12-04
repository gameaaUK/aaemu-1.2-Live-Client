//! Palace Cellar scripts against the read-only 1.2 compact database.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use crate::server::GameServer;
use crate::systems::ai;
use crate::systems::quests::spheres::load_sphere_areas;
use crate::systems::skills::{
    combat, skill,
    types::{skill_result, KillReason},
};
use crate::test_support::{spawn_player, test_character, TestClient};
use crate::world::{DoodadRef, NpcRef, PlayerRef, WorldInstance, WorldObject};

use super::doodad::manager as doodad;
use super::spawn_manager::TemplateExists;

const WORLD: &str = "instance_sal_temple";
const ZONE: u32 = 240;

fn setup() -> Option<(Arc<GameServer>, Arc<WorldInstance>)> {
    let db = std::env::var("AAEMU_COMPACT_DB").ok()?;
    let (server, world) = super::burntcastle_dungeon_tests::real_encounter_server(&db, WORLD, ZONE);
    let app = Path::new(env!("CARGO_MANIFEST_DIR")).join("app");
    let gd = &server.game_data.systems.npcs;
    let exists = TemplateExists {
        npc: &|id| gd.npc.exist(id),
        doodad: &|id| gd.doodad.exist(id),
        transfer: &|id| gd.npc_spawners.transfer_template_ids.contains(&id),
        gimmick: &|id| gd.gimmick.exist(id),
        slave: &|id| gd.npc_spawners.slave_template_ids.contains(&id),
    };
    let spawns = server.systems.npcs.spawns.get_or_create(&world);
    let stats = spawns
        .load_spawn_files(&server, &app.join("Data/Worlds").join(WORLD), &exists)
        .unwrap();
    assert_eq!(stats.doodad_missing_templates, 0);
    spawns.spawn_doodads(&server);
    Some((server, world))
}

fn spawn_npc(server: &GameServer, template: u32) -> NpcRef {
    server
        .systems
        .npcs
        .spawns
        .get(0)
        .unwrap()
        .get_all_spawners()
        .into_values()
        .flatten()
        .find(|s| s.unit_id == template && s.is_placement())
        .unwrap_or_else(|| panic!("missing Palace Cellar spawn {template}"))
        .force_spawn(server, 0)
        .unwrap()
}

fn doodad_of(world: &WorldInstance, template: u32, north: Option<bool>) -> DoodadRef {
    world
        .all_doodads()
        .into_iter()
        .find(|d| {
            let d = d.data();
            d.template_id == template && north.is_none_or(|north| (d.transform.y > 300.0) == north)
        })
        .unwrap_or_else(|| panic!("missing Palace Cellar doodad {template}/{north:?}"))
}

fn place_player(
    server: &Arc<GameServer>,
    id: u32,
    x: f32,
    y: f32,
    z: f32,
) -> (TestClient, PlayerRef) {
    let client = TestClient::new(server, id, id);
    let mut ch = test_character(id, &format!("P{id}"), x, y);
    ch.unit.level = 30;
    ch.unit.hp = 10_000;
    ch.unit.max_hp = 10_000;
    ch.unit.transform.set_xyz(x, y, z);
    ch.unit.transform.zone_id = ZONE;
    let p = spawn_player(server, &client, ch, 0x10_0000 + id);
    (client, p)
}

#[tokio::test(start_paused = true)]
#[ignore = "needs AAEMU_COMPACT_DB"]
async fn real_palace_cellar_barrier_and_both_ways_to_extinguish_the_door_fire() {
    let Some((server, world)) = setup() else {
        return;
    };
    let actor = WorldObject::from(spawn_npc(&server, 10073));
    let barrier = doodad_of(&world, 4580, None);
    assert_eq!(barrier.data().func_group_id, 11230);
    assert_eq!(
        skill::unit_use_skill(&server, &actor, 16594, &actor),
        skill_result::SUCCESS
    );
    assert_eq!(barrier.data().func_group_id, 11231);
    assert_eq!(
        skill::unit_use_skill(&server, &actor, 16600, &actor),
        skill_result::SUCCESS
    );
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert!(
        world.doodad(barrier.obj_id).is_none(),
        "the actor's exit removes the barrier"
    );

    let flame = doodad_of(&world, 4741, None);
    let lever = doodad_of(&world, 4740, None);
    let (_client, player) = place_player(&server, 1, 541.52, 250.008, 144.033);
    let user = WorldObject::from(&player);
    server.systems.npcs.area_triggers.tick(&server);
    assert!(
        player.data().unit.buffs.check_buff(2783),
        "active flame burns"
    );

    doodad::use_doodad(&server, &world, &lever, Some(&user), 16220, 0);
    tokio::time::sleep(Duration::from_millis(2_800)).await;
    assert_eq!(
        flame.data().func_group_id,
        11716,
        "the underwater lever puts out the flame"
    );
    assert!(!player.data().unit.buffs.check_buff(2783));

    doodad::do_change_phase(&server, &world, &flame, None, 11715);
    for expected in [12709, 12710, 12711] {
        doodad::on_skill_hit(&server, &world, &flame, Some(&user), 18107);
        assert_eq!(flame.data().func_group_id, expected);
        server.systems.npcs.area_triggers.tick(&server);
        assert_eq!(
            server
                .systems
                .npcs
                .area_triggers
                .attached_to(flame.obj_id)
                .len(),
            usize::from(expected != 12711),
        );
    }
    assert!(!player.data().unit.buffs.check_buff(2783));
    assert!(server
        .systems
        .npcs
        .area_triggers
        .attached_to(flame.obj_id)
        .is_empty());
}

#[tokio::test(start_paused = true)]
#[ignore = "needs AAEMU_COMPACT_DB"]
async fn real_palace_cellar_flame_947_releases_its_inside_buff_on_phase_change() {
    let Ok(db) = std::env::var("AAEMU_COMPACT_DB") else {
        return;
    };
    let (server, world) = super::burntcastle_dungeon_tests::real_encounter_server(&db, WORLD, ZONE);
    let (_client, player) = place_player(&server, 1, 541.52, 250.008, 144.033);
    let (_other_client, outside) = place_player(&server, 2, 555.52, 250.008, 144.033);
    let flame = doodad::create(&server, &world, 0, 4109, None, true).unwrap();
    flame.data().transform = WorldObject::from(&player).transform();
    doodad::spawn(&server, &world, &flame);

    doodad::do_change_phase(&server, &world, &flame, None, 9972);
    let triggers = &server.systems.npcs.area_triggers;
    let attached = triggers.attached_to(flame.obj_id);
    assert_eq!(attached.len(), 1);
    assert_eq!(attached[0].inside_buff_id, Some(2783));
    triggers.tick(&server);
    assert!(player.data().unit.buffs.check_buff(2783));
    assert!(!outside.data().unit.buffs.check_buff(2783));

    doodad::do_change_phase(&server, &world, &flame, None, 10390);
    assert!(attached[0].is_removed());
    assert!(triggers.attached_to(flame.obj_id).is_empty());
    assert!(!player.data().unit.buffs.check_buff(2783));
}

#[tokio::test(start_paused = true)]
#[ignore = "needs AAEMU_COMPACT_DB"]
async fn real_palace_cellar_boss_deaths_open_their_own_gates_and_drop_keys() {
    use crate::models::item_task::task_type;
    use crate::net::registry::ClientPacket;
    use crate::systems::economy::{inventory::Inv, looting::CSLootOpenBagPacket};

    const WATER: u32 = 15694;
    let Some((server, world)) = setup() else {
        return;
    };
    let spawns = server.systems.npcs.spawns.get(0).unwrap();
    assert!(!spawns
        .get_all_spawners()
        .into_values()
        .flatten()
        .any(|s| s.unit_id == 9810 && s.is_placement()));
    let (mut client, player) = place_player(&server, 1, 577.0, 250.0, 144.0);
    let victim = WorldObject::from(&player);
    client.conn.active_char = Some(player.clone());
    let inventory = server.systems.npcs.hooks.economy.get().unwrap();
    Inv::of(&player).bag().lock().unwrap().set_container_size(1);
    for (boss_id, north, chest_id, open_skill, key_id) in [
        (9809, false, 6121, 20613, 20045),
        (9796, true, 6125, 20616, 20046),
    ] {
        let npc = spawn_npc(&server, boss_id);
        let boss = WorldObject::from(&npc);
        let gate = doodad_of(&world, 4577, Some(north));
        let restriction = doodad_of(&world, 5947, Some(north));
        let other = doodad_of(&world, 4577, Some(!north));
        let other_group = other.data().func_group_id;
        assert_eq!(
            skill::unit_use_skill(&server, &boss, 17421, &boss),
            skill_result::SUCCESS
        );
        assert_eq!(gate.data().func_group_id, 11223);
        assert_eq!(restriction.data().func_group_id, 15321);
        if boss_id == 9809 {
            ai::npc::set_current_aggro_target(&npc, Some(&victim));
            assert_eq!(
                skill::unit_use_skill(&server, &boss, 16219, &victim),
                skill_result::SUCCESS
            );
            tokio::time::sleep(Duration::from_secs(2)).await;
            assert_eq!(
                world
                    .all_npcs()
                    .iter()
                    .filter(|n| n.data().unit.template_id == 9810)
                    .count(),
                1
            );
        }
        // The boss dies below its standing height. The gate and the chest are owned by the
        // encounter, including when the kill is just beyond the gate skill's 45 m radius.
        let p = boss.transform();
        boss.with_transform(|t| t.set_xyz(p.x + 12.0, p.y + 8.0, p.z - 3.0));
        npc.data().unit.hp = 0;
        combat::do_die(&server, &boss, Some(&victim), KillReason::Damage);
        for _ in 0..3 {
            ai::manager::tick_all(&server, 100);
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert_eq!(
            gate.data().func_group_id,
            11228,
            "boss {boss_id} opens its gate on death"
        );
        assert_eq!(other.data().func_group_id, other_group);
        assert_eq!(restriction.data().func_group_id, 15322);
        let chest = doodad_of(&world, chest_id, None);
        assert_eq!(chest.data().transform.x, p.x + 12.0);
        victim.with_transform(|t| t.set_xyz(p.x + 12.0, p.y + 8.0, p.z - 3.0));
        ai::npc::check_moved_position(&server, &victim);
        assert!(inventory.acquire_item(&server, &player, task_type::LOOT, WATER, 1, -1));
        doodad::use_doodad(&server, &world, &chest, Some(&victim), open_skill, 0);
        tokio::time::sleep(Duration::from_secs(2)).await;
        assert_eq!(inventory.item_count(&server, &player, key_id), 0);
        assert!(chest.data().has_loot_item());
        assert!(chest.data().phase.pending_loot.is_some());
        assert_eq!(
            inventory.bag_consume_item(&server, &player, task_type::LOOT, WATER, 1),
            1
        );
        CSLootOpenBagPacket {
            obj_id: chest.obj_id,
            obj2_id: 0,
            loot_all: true,
        }
        .handle(&server, &mut client.conn)
        .await
        .unwrap();
        assert_eq!(inventory.item_count(&server, &player, key_id), 1);
        assert_eq!(
            inventory.bag_consume_item(&server, &player, task_type::LOOT, key_id, 1),
            1
        );
    }
}

#[tokio::test]
#[ignore = "needs AAEMU_COMPACT_DB"]
async fn real_palace_cellar_akmits_fire_goes_out_in_shallow_water() {
    use crate::systems::ai::physics::water::{WaterBodyArea, WaterBodyAreaType};
    use crate::systems::skills::{buffs, controllers::Vec3, water};

    let Some((server, world)) = setup() else {
        return;
    };
    let mut pool = WaterBodyArea::new("Akmit's pool", WaterBodyAreaType::Polygon);
    pool.depth = 13.0;
    pool.points = vec![
        Vec3::new(632.0, 450.0, 147.72),
        Vec3::new(635.0, 450.0, 147.72),
        Vec3::new(635.0, 453.0, 147.72),
        Vec3::new(632.0, 453.0, 147.72),
        Vec3::new(632.0, 450.0, 147.72),
    ];
    pool.update_bounds();
    ai::physics::world_water(&server, &world).add(pool);
    let (_client, player) = place_player(&server, 1, 631.0, 451.0, 147.62);
    let victim = WorldObject::from(&player);
    let akmit = WorldObject::from(spawn_npc(&server, 12189));
    buffs::add_buff_by_id(&server, &victim, 2574, &akmit, 0);
    water::update_character_under_water(&server, &player);
    assert!(
        player.data().unit.buffs.check_buff(2574),
        "dry ground keeps the debuff"
    );
    victim.with_transform(|t| t.set_xyz(633.23, 451.13, 147.62));
    water::update_character_under_water(&server, &player);
    assert!(!player.data().unit.is_under_water);
    assert!(
        !player.data().unit.buffs.check_buff(2574),
        "shallow water puts out the fire"
    );
    buffs::add_buff_by_id(&server, &victim, 2574, &akmit, 0);
    assert!(
        !player.data().unit.buffs.check_buff(2574),
        "Akmit cannot ignite a player already standing in shallow water"
    );
}

#[tokio::test]
#[ignore = "needs AAEMU_COMPACT_DB"]
async fn real_palace_cellar_spheres_launch_the_boulder_and_akmit_cutscene() {
    use crate::data::client_files::ClientFileManager;
    use crate::systems::npcs::heightmap::{HeightmapConfig, HeightmapWorlds};

    let Some((server, world)) = setup() else {
        return;
    };
    let app = Path::new(env!("CARGO_MANIFEST_DIR")).join("app");
    let pak = std::env::var("AAEMU_GAME_PAK").ok();
    if let Some(pak) = &pak {
        let files = Arc::new(ClientFileManager::from_sources(
            std::slice::from_ref(pak),
            &app,
        ));
        server
            .systems
            .npcs
            .heightmaps
            .install(Arc::new(HeightmapWorlds::new(
                files,
                &server.game_data.worlds,
                HeightmapConfig {
                    heightmaps_enable: true,
                    ..Default::default()
                },
            )));
    }
    server
        .systems
        .quests
        .spheres
        .set_areas(load_sphere_areas(&app, |id| matches!(id, 1425 | 1291)));
    let summoner = spawn_npc(&server, 10035);
    spawn_npc(&server, 10087);
    let (mut client, player) = place_player(&server, 1, 589.808, 372.422, 146.999);
    server.systems.quests.spheres.tick_at(&server, 0);
    let gimmicks = server.systems.npcs.gimmicks.for_world(world.id);
    for _ in 0..30 {
        ai::manager::tick_all(&server, 100);
        if !gimmicks.active().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let active = gimmicks
        .active()
        .pop()
        .expect("the trap sphere launches a boulder");
    let start = active.gimmick.data().unit.transform;
    let launch_velocity = active.gimmick.data().vel;
    assert_eq!(active.gimmick.data().unit.template_id, 42);
    if pak.is_none() {
        ai::collision::flow_tests::enable_collision(&server, summoner.data().unit.transform.z);
    }
    for _ in 0..32 {
        super::gimmick::manager::gimmick_tick(
            &server,
            &world,
            &active,
            Duration::from_millis(50),
            crate::world::now_ms(),
        );
    }
    let moved = active.gimmick.data().unit.transform;
    let early_dist = (moved.x - start.x).hypot(moved.y - start.y);
    let min_early = if pak.is_some() { 8.0 } else { 10.0 };
    assert!(
        early_dist > min_early,
        "the boulder keeps rolling after landing: {start:?} -> {moved:?}, velocity {launch_velocity:?}"
    );
    assert_ne!(moved.rot_x, start.rot_x);
    assert!(moved.z < start.z);

    let obj = WorldObject::from(&player);
    if pak.is_some() {
        // Place the player in the lower straight section of the S-curved chute
        // (`sal_temple_brige03.cgf`) and verify the boulder navigates both bends, reaches the
        // bottom ramp without sticking in the Y=416 wall, and hits the player with skill 16547.
        obj.with_transform(|t| t.set_xyz(589.5, 386.0, 149.1));
        ai::npc::check_moved_position(&server, &obj);
        let hp_before = player.data().unit.hp;
        let mut min_y = moved.y;
        let mut max_x = moved.x;
        let mut min_z = moved.z;
        for _ in 0..160 {
            super::gimmick::manager::gimmick_tick(
                &server,
                &world,
                &active,
                Duration::from_millis(50),
                crate::world::now_ms(),
            );
            let p = active.gimmick.data().unit.transform;
            min_y = min_y.min(p.y);
            max_x = max_x.max(p.x);
            min_z = min_z.min(p.z);
        }
        let end = active.gimmick.data().unit.transform;
        assert!(
            min_y < 382.0 && max_x > 586.0 && min_z < 152.5,
            "boulder must roll through both bends to the lower ramp, got start={start:?} end={end:?} min_y={min_y:.2} max_x={max_x:.2} min_z={min_z:.2}"
        );
        assert!(
            active.state().collision_hits.contains(&player.obj_id)
                || player.data().unit.hp < hp_before,
            "boulder contact must trigger collision skill 16547 on a player in the ramp"
        );
        let mut ch = player.data();
        ch.unit.hp = ch.unit.max_hp;
    }

    // #12: Akmit's hall cutscene (`id_240_01`, cinema 9) plays once per instance; leaving and
    // re-entering the doorframe sphere 1291 after finishing the cinema must neither replay it
    // nor re-enqueue command set 72 on the staging monk (10087).
    obj.with_transform(|t| t.set_xyz(587.442, 433.952, 161.06));
    ai::npc::check_moved_position(&server, &obj);
    server.systems.quests.spheres.tick_at(&server, 500);
    for _ in 0..30 {
        ai::manager::tick_all(&server, 100);
        if player.data().quest_state.requested_cinema.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let sequence = client
        .drain()
        .into_iter()
        .filter(|(op, _)| *op == crate::opcodes::sc::SCPlaySequencePacket)
        .collect::<Vec<_>>();
    assert_eq!(
        sequence,
        vec![(
            crate::opcodes::sc::SCPlaySequencePacket,
            b"\x09\x00id_240_01\x00\x00\x00".to_vec()
        )]
    );

    crate::systems::quests::events::on_cinema_ended(&server, &player);
    obj.with_transform(|t| t.set_xyz(580.0, 433.952, 161.06));
    ai::npc::check_moved_position(&server, &obj);
    server.systems.quests.spheres.tick_at(&server, 1_000);
    obj.with_transform(|t| t.set_xyz(587.442, 433.952, 161.06));
    ai::npc::check_moved_position(&server, &obj);
    server.systems.quests.spheres.tick_at(&server, 1_500);
    for _ in 0..10 {
        ai::manager::tick_all(&server, 100);
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let replayed = client
        .drain()
        .into_iter()
        .filter(|(op, _)| *op == crate::opcodes::sc::SCPlaySequencePacket)
        .collect::<Vec<_>>();
    assert!(
        replayed.is_empty(),
        "re-entering sphere 1291 near the doorframe must not replay id_240_01: {replayed:?}"
    );
}

#[tokio::test(start_paused = true)]
#[ignore = "needs AAEMU_COMPACT_DB"]
async fn real_palace_cellar_nave_event_runs_at_authored_speed_and_kills_disciple() {
    let Some((server, world)) = setup() else {
        return;
    };
    let app = Path::new(env!("CARGO_MANIFEST_DIR")).join("app");
    server
        .systems
        .quests
        .spheres
        .set_areas(load_sphere_areas(&app, |id| id == 1289));
    let disciple = spawn_npc(&server, 10080);
    let tushan = spawn_npc(&server, 10081);
    let monk = spawn_npc(&server, 10087);
    let (_client, _player) = place_player(&server, 1, 557.702, 300.379, 149.951);

    // Sphere 1289 triggers 16626 -> command set 70 on Salphira Disciple (10080), who runs
    // `mahadevi_aipath_04`, roots himself (16645 -> buff 2897 -> buff 2900 -> DamageEffect 2859),
    // and triggers command set 71 on Combat Drillmaster Tushan (10081: runs `mahadevi_aipath_05`,
    // walks `mahadevi_aipath_06`, then vanishes via 16630).
    server.systems.quests.spheres.tick_at(&server, 0);

    let mut saw_disciple_run = false;
    let mut saw_tushan_run = false;
    let mut saw_tushan_walk = false;
    for _ in 0..220 {
        ai::manager::tick_all(&server, 100);
        tokio::time::sleep(Duration::from_millis(100)).await;

        if let Some((speed, flags, path)) = ai::manager::run_now(&server, disciple.obj_id, |c| {
            (
                c.ai.path_handler.ai_path_speed,
                c.ai.path_handler.ai_path_actor_flags,
                c.ai.path_handler.path_name.clone(),
            )
        }) {
            if path.eq_ignore_ascii_case("mahadevi_aipath_04") && speed > 4.0 && flags == Some(4) {
                saw_disciple_run = true;
            }
        }
        if let Some((speed, flags, path)) = ai::manager::run_now(&server, tushan.obj_id, |c| {
            (
                c.ai.path_handler.ai_path_speed,
                c.ai.path_handler.ai_path_actor_flags,
                c.ai.path_handler.path_name.clone(),
            )
        }) {
            if path.eq_ignore_ascii_case("mahadevi_aipath_05") && speed > 4.0 && flags == Some(4) {
                saw_tushan_run = true;
            }
            if path.eq_ignore_ascii_case("mahadevi_aipath_06")
                && (speed - 1.8).abs() < 0.2
                && flags.is_none()
            {
                saw_tushan_walk = true;
            }
        }
        if saw_disciple_run
            && saw_tushan_run
            && saw_tushan_walk
            && disciple.data().unit.is_dead()
            && world.npc(tushan.obj_id).is_none()
        {
            break;
        }
    }
    assert!(
        saw_disciple_run,
        "Salphira Disciple (10080) must run mahadevi_aipath_04 at authored run speed with flags 4"
    );
    assert!(
        saw_tushan_run,
        "Tushan (10081) must run mahadevi_aipath_05 at authored run speed with flags 4"
    );
    assert!(
        saw_tushan_walk,
        "Tushan (10081) must walk mahadevi_aipath_06 at authored walk speed (~1.8 m/s)"
    );
    assert!(
        disciple.data().unit.is_dead(),
        "Salphira Disciple (10080) must die from buff 2900 timeout damage (hp={}/{})",
        disciple.data().unit.hp,
        disciple.data().unit.max_hp
    );
    assert!(
        server
            .systems
            .npcs
            .spawns
            .get(world.id)
            .unwrap()
            .has_pending_despawn(disciple.obj_id),
        "Salphira Disciple's corpse must be scheduled to despawn"
    );
    assert!(
        world.npc(tushan.obj_id).is_none(),
        "staging Tushan (10081) must vanish after 16630"
    );

    // Staging Salphira Monk (10087) similarly burns to death on 16674 (buff 2911 -> 2914).
    let monk_obj = WorldObject::from(&monk);
    assert_eq!(
        skill::unit_use_skill(&server, &monk_obj, 16674, &monk_obj),
        skill_result::SUCCESS
    );
    for _ in 0..140 {
        tokio::time::sleep(Duration::from_millis(100)).await;
        if monk.data().unit.is_dead() {
            break;
        }
    }
    assert!(
        monk.data().unit.is_dead(),
        "Salphira Monk (10087) must die from self-burning buffs 2911/2914 (hp={}/{})",
        monk.data().unit.hp,
        monk.data().unit.max_hp
    );
}

#[tokio::test(start_paused = true)]
#[ignore = "needs AAEMU_COMPACT_DB"]
async fn real_palace_cellar_akmit_flame_strike_lands_victim_clear_of_boss() {
    use crate::data::client_files::ClientFileManager;
    use crate::systems::npcs::heightmap::{HeightmapConfig, HeightmapWorlds};
    use crate::systems::skills::{buffs, controllers};

    let Some((server, _world)) = setup() else {
        return;
    };
    let app = Path::new(env!("CARGO_MANIFEST_DIR")).join("app");
    if let Ok(pak) = std::env::var("AAEMU_GAME_PAK") {
        let files = Arc::new(ClientFileManager::from_sources(
            std::slice::from_ref(&pak),
            &app,
        ));
        server
            .systems
            .npcs
            .heightmaps
            .install(Arc::new(HeightmapWorlds::new(
                files,
                &server.game_data.worlds,
                HeightmapConfig {
                    heightmaps_enable: true,
                    ..Default::default()
                },
            )));
    }
    let akmit = spawn_npc(&server, 12189);
    let ap = akmit.data().unit.transform;
    let (mut client, player) = place_player(&server, 1, ap.x + 0.45, ap.y, ap.z);
    player.data().unit.model_id = 18;
    let victim = WorldObject::from(&player);
    let boss = WorldObject::from(&akmit);
    client.drain();

    // Akmit's Flame Strike (16230, plot 233) applies and refreshes buff 2633 (SC 5015, client-side
    // 3 m lift). Server must not run a competing controller or teleport early on refresh.
    buffs::add_buff_by_id(&server, &victim, 2633, &boss, 0);
    assert!(player.data().unit.buffs.check_buff(2633));
    assert!(
        controllers::active(&victim).is_none(),
        "server must not run a competing floating controller on players"
    );
    tokio::time::sleep(Duration::from_millis(200)).await;
    buffs::add_buff_by_id(&server, &victim, 2633, &boss, 0);
    assert!(
        !client
            .drain_ops()
            .contains(&crate::opcodes::sc::SCTeleportUnitPacket),
        "refreshing buff 2633 mid-plot must not prematurely teleport the player"
    );

    // When buff 2633 expires, the close-range tank is placed radially outside Akmit's scaled
    // capsule (`0.55 * 1.5 = 0.825 m` + player `0.55 m` + clearance) onto Akmit's hall floor
    // (~148.84), not left floating on top of the boss.
    for _ in 0..20 {
        tokio::time::sleep(Duration::from_millis(100)).await;
        if !player.data().unit.buffs.check_buff(2633) {
            break;
        }
    }
    assert!(!player.data().unit.buffs.check_buff(2633));
    let vp = victim.transform();
    let dist_xy = (vp.x - ap.x).hypot(vp.y - ap.y);
    assert!(
        dist_xy >= 2.15,
        "close-range Flame Strike victim must land radially clear of Akmit's capsule, got {dist_xy:.2} m"
    );
    assert!(
        (vp.z - ap.z).abs() < 0.3,
        "victim must land on Akmit's hall floor Z (~{:.2}), got {:.2}",
        ap.z,
        vp.z
    );
    let ops = client.drain_ops();
    assert!(
        ops.contains(&crate::opcodes::sc::SCTeleportUnitPacket),
        "Flame Strike landing syncs with SCTeleportUnitPacket, got {ops:?}"
    );
}

/// Re-entering sphere 1291 (whose area the doorframe into Akmit's room crosses) must not
/// replay the non-replayable entrance cinema `id_240_01` (`cinemas.replay = 'f'`): the
/// player report saw the cutscene several times by stepping near the doorframe.
#[tokio::test]
#[ignore = "needs AAEMU_COMPACT_DB"]
async fn real_palace_cellar_akmit_entrance_cinema_plays_once_per_stay() {
    use crate::net::registry::ClientPacket;
    use crate::systems::quests::packets::{CSCompletedCinemaPacket, CSStartedCinemaPacket};

    let Some((server, _world)) = setup() else {
        return;
    };
    let app = Path::new(env!("CARGO_MANIFEST_DIR")).join("app");
    server
        .systems
        .quests
        .spheres
        .set_areas(load_sphere_areas(&app, |id| matches!(id, 1425 | 1291)));
    spawn_npc(&server, 10035);
    spawn_npc(&server, 10087);
    let (mut client, player) = place_player(&server, 1, 587.442, 433.952, 161.06);
    client.conn.active_char = Some(player.clone());
    server.systems.quests.spheres.tick_at(&server, 500);
    for _ in 0..30 {
        ai::manager::tick_all(&server, 100);
        if player.data().quest_state.requested_cinema.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(
        client
            .drain()
            .into_iter()
            .any(|(op, _)| op == crate::opcodes::sc::SCPlaySequencePacket),
        "the first entry plays the entrance cinema"
    );
    // The real client finishes the cut scene; only then do further sphere entries reach the
    // play path again.
    CSStartedCinemaPacket
        .handle(&server, &mut client.conn)
        .await
        .unwrap();
    CSCompletedCinemaPacket
        .handle(&server, &mut client.conn)
        .await
        .unwrap();

    // Step out of the 3 m sphere and back in through the doorframe.
    let obj = WorldObject::from(&player);
    obj.with_transform(|t| t.set_xyz(597.442, 433.952, 161.06));
    ai::npc::check_moved_position(&server, &obj);
    server.systems.quests.spheres.tick_at(&server, 500);
    obj.with_transform(|t| t.set_xyz(587.442, 433.952, 161.06));
    ai::npc::check_moved_position(&server, &obj);
    server.systems.quests.spheres.tick_at(&server, 500);
    for _ in 0..15 {
        ai::manager::tick_all(&server, 100);
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(
        client
            .drain()
            .into_iter()
            .all(|(op, _)| op != crate::opcodes::sc::SCPlaySequencePacket),
        "re-entering the Akmit entrance sphere must not replay the non-replayable cinema"
    );
}
