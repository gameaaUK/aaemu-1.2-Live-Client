//! Kroloal Cradle scripted events: the Metamoze (Arkanis) cut scene and the scripted squads.
//!
//! A child module of `cradle_dungeon_tests`, so it shares that file's real-data fixture.

use super::*;

/// [`place_player`] that keeps the player's client, so a test can read what was sent to it.
fn place_viewer(
    server: &Arc<GameServer>,
    world: &Arc<WorldInstance>,
    pid: u32,
    x: f32,
    y: f32,
    z: f32,
) -> (TestClient, PlayerRef) {
    let client = TestClient::new(server, pid, pid);
    let mut ch = test_character(pid, &format!("P{pid}"), x, y);
    ch.unit.hp = 10_000;
    ch.unit.max_hp = 10_000;
    ch.is_online = true;
    ch.unit.transform.instance_id = world.id;
    ch.unit.transform.zone_id = ZONE;
    ch.unit.transform.set_xyz(x, y, z);
    ch.obj_id = server.ids.object.get_next_id().unwrap();
    let p = Player::new(ch, client.conn.handle());
    server.world.try_add_character(&p);
    world.spawn(&p, &server.view_ctx());
    (client, p)
}

fn sequences(client: &mut TestClient) -> Vec<Vec<u8>> {
    client
        .drain()
        .into_iter()
        .filter(|(op, _)| *op == crate::opcodes::sc::SCPlaySequencePacket)
        .map(|(_, body)| body)
        .collect()
}

/// Metamoze's room: sphere 1969 (enter, `trigger_condition_id` 3 / 3000 ms) casts 19565, whose
/// `NpcControlEffect` (tag 830) runs command set 207 on the invisible NPC 12157: skill 19566
/// gives it the 0.5 s buff 4526, whose Timeout trigger casts 19562; its `CinemaEffect` 13 is
/// cinema 52 `id_264_01`. Then 19567 removes the invisible NPC.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs AAEMU_COMPACT_DB"]
async fn real_data_cradle_metamoze_sphere_plays_the_boss_room_cinema() {
    let Ok(db) = std::env::var("AAEMU_COMPACT_DB") else {
        return;
    };
    let (server, world) = real_server(&db);
    // The live server installs every subsystem; the cinema effect is the quest bridge.
    crate::systems::quests::bridges::install(&server);
    let _ = load_cradle(&server, &conn_of(&db));
    let areas: Vec<crate::systems::quests::spheres::SphereArea> =
        crate::systems::quests::spheres::load_sphere_areas(&app_root(), |id| id == 1969)
            .into_iter()
            .filter(|a| a.world == WORLD)
            .collect();
    assert_eq!(areas.len(), 1, "the shipped sphere 1969 fill row");
    server.systems.quests.spheres.set_areas(areas);

    // One player steps into the sphere, a party member waits at the room's entrance, a third
    // is in the Sprigg room on the other side of the dungeon.
    let (mut inside, _p1) = place_viewer(&server, &world, 1, 650.331, 435.433, 113.433);
    let (mut entrance, _p2) = place_viewer(&server, &world, 2, 650.9, 460.0, 113.4);
    let (mut away, _p3) = place_viewer(&server, &world, 3, 176.1, 723.5, 182.4);
    for _ in 0..8 {
        crate::systems::npcs::spawn_manager::active_region_tick(&server);
    }
    let trigger = npcs_of(&world, 12157);
    assert_eq!(trigger.len(), 1, "the plain trigger row places 12157");
    for client in [&mut inside, &mut entrance, &mut away] {
        client.drain();
    }

    server.systems.quests.spheres.tick_at(&server, 0);
    server.systems.quests.spheres.tick_at(&server, 3_000);
    let expected = b"\x09\x00id_264_01\x00\x00\x00".to_vec();
    let mut seen_inside = Vec::new();
    let mut seen_entrance = Vec::new();
    for _ in 0..60 {
        tick_ai(&server, 1);
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        seen_inside.extend(sequences(&mut inside));
        seen_entrance.extend(sequences(&mut entrance));
        if !seen_inside.is_empty() && npcs_of(&world, 12157).is_empty() {
            break;
        }
    }
    assert_eq!(seen_inside, vec![expected.clone()], "the sphere's player");
    assert_eq!(seen_entrance, vec![expected], "a party member in the room");
    assert!(sequences(&mut away).is_empty(), "a player in another room");
    assert!(
        npcs_of(&world, 12157).is_empty(),
        "19567 removes the invisible cut-scene NPC"
    );
}

/// The `SCOneUnitMovementPacket` steps sent to `client`: object, position, move flags, actor
/// flags and forward delta.
fn unit_steps(client: &mut TestClient) -> Vec<(u32, f32, f32, u8, u8, i8)> {
    use crate::models::movement::{MoveKind, MoveType};
    use aaemu_commons::PacketStream;
    client
        .drain()
        .into_iter()
        .filter(|(op, _)| *op == crate::opcodes::sc::SCOneUnitMovementPacket)
        .filter_map(|(_, bytes)| {
            let mut stream = PacketStream::from_bytes(bytes);
            let obj_id = stream.read_bc().ok()?;
            let kind = stream.read_u8().ok()?;
            let mt = MoveType::read(kind, &mut stream).ok()?;
            match mt.kind {
                MoveKind::Unit(step) => Some((
                    obj_id,
                    step.x,
                    step.y,
                    mt.flags.0,
                    step.actor_flags.0,
                    step.delta_movement[1],
                )),
                _ => None,
            }
        })
        .collect()
}

/// Metamoze's room after the kill: Arkanis's death skill 19236 spawns Kuwon (12185) and two
/// Royal Stormers (12186/12187), whose `OnSpawn` skills run command sets 234-236. Their 10.x
/// `editor/npc.xml` paths are all authored at run speed (`Rec._Speed` 1 / 1.4), so they run at
/// the human run pace (model 18: 5.4 m/s, run flags 4, forward delta 127), emit a `STOPPING`
/// movement packet upon returning to `RunCommandSet` (preventing stuck run-in-place animations),
/// and hold for Kuwon's authored 10 + 2 + 12.5 s of lines before `metamoze_commander_move2`.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs AAEMU_COMPACT_DB"]
async fn real_data_cradle_metamoze_squad_runs_its_scene_and_stops_cleanly() {
    use crate::models::movement::MoveTypeFlags;
    use crate::systems::skills::types::skill_result;
    let Ok(db) = std::env::var("AAEMU_COMPACT_DB") else {
        return;
    };
    let (server, world) = real_server(&db);
    crate::systems::quests::bridges::install(&server);
    server
        .systems
        .ai
        .set_paths_folder(app_root().join("Data").join("Path"));
    let _ = load_cradle(&server, &conn_of(&db));
    server
        .systems
        .npcs
        .spawns
        .get(INSTANCE_ID)
        .unwrap()
        .spawn_doodads(&server);
    let (mut viewer, player) = place_viewer(&server, &world, 1, 650.9, 393.2, 113.4);
    for _ in 0..8 {
        crate::systems::npcs::spawn_manager::active_region_tick(&server);
    }
    let arkanis = npcs_of(&world, 11171);
    assert!(!arkanis.is_empty());
    player.data().unit.transform.set_xyz(650.9, 420.0, 113.4);
    let arkanis = WorldObject::from(&arkanis[0]);
    arkanis.with_unit(|u| u.unit_mut().hp = 0);
    assert_eq!(
        crate::systems::skills::skill::unit_use_skill(&server, &arkanis, 19236, &arkanis),
        skill_result::SUCCESS
    );
    viewer.drain();
    tick_ai(&server, 1);
    let squad: Vec<u32> = [12185, 12186, 12187]
        .into_iter()
        .map(|unit| {
            let npcs = npcs_of(&world, unit);
            assert_eq!(npcs.len(), 1, "Royal Stormer {unit}");
            npcs[0].obj_id
        })
        .collect();
    let commander = npcs_of(&world, 12185).remove(0);

    // `metamoze_commander_move1` is 34.8 m: about 6.4 s (64 ticks) at 5.4 m/s (vs 193 at walk).
    let end = (649.776_f32, 357.056_f32);
    let mut steps = Vec::new();
    let mut arrived_tick = None;
    for tick in 0..120 {
        tick_ai(&server, 1);
        tokio::task::yield_now().await;
        steps.extend(unit_steps(&mut viewer));
        let t = commander.data().unit.transform;
        if (t.x - end.0).hypot(t.y - end.1) <= 1.0 {
            arrived_tick = Some(tick);
            // Tick two more times so `ReturnToCommandSet` runs `npc::stop_movement`.
            for _ in 0..2 {
                tick_ai(&server, 1);
                tokio::task::yield_now().await;
                steps.extend(unit_steps(&mut viewer));
            }
            break;
        }
    }
    let arrived_tick = arrived_tick.expect("Kuwon reaches the end of his first route");
    assert!(
        (55..=80).contains(&arrived_tick),
        "34.8 m at the 5.4 m/s run takes about 64 ticks, took {arrived_tick}"
    );
    for obj_id in &squad {
        // Moving steps have non-zero actor flags; STOPPING packets carry flags == STOPPING.
        let mine: Vec<_> = steps
            .iter()
            .filter(|s| s.0 == *obj_id && s.4 != 0)
            .collect();
        assert!(
            mine.len() >= 40,
            "{obj_id} runs its route: {} steps",
            mine.len()
        );
        assert!(
            mine.iter().all(|s| s.4 == 4 && s.5 == 127),
            "{obj_id} uses the client run flags (4) and forward delta (127)"
        );
        let longest = mine
            .windows(2)
            .map(|w| (w[1].1 - w[0].1).hypot(w[1].2 - w[0].2))
            .fold(0.0_f32, f32::max);
        assert!(
            (0.52..=0.56).contains(&longest),
            "{obj_id} steps 0.54 m per 100 ms tick, longest {longest}"
        );
        let stopped = steps.iter().rev().find(|s| s.0 == *obj_id);
        assert!(
            stopped.is_some_and(|s| (s.3 & MoveTypeFlags::STOPPING.0) != 0 && s.5 == 0),
            "{obj_id} sends MoveTypeFlags::STOPPING with zero delta on ReturnToCommandSet: {stopped:?}"
        );
    }

    // The authored pauses are seconds: Kuwon stays for his lines (10 + 2 + 12.5 s).
    let held = commander.data().unit.transform;
    for _ in 0..200 {
        tick_ai(&server, 1);
        tokio::task::yield_now().await;
    }
    let t = commander.data().unit.transform;
    assert!(
        (t.x - held.x).hypot(t.y - held.y) < 0.5,
        "Kuwon holds his place for his lines: ({}, {}) -> ({}, {})",
        held.x,
        held.y,
        t.x,
        t.y
    );
}

/// Sprigg's room after the kill: 18670 spawns Kuwon (12165) and his OnSpawn set 222 calls the
/// two Royal Stormers (12166 / 12170, sets 223 / 224). All 8 routes are authored at run speed
/// (`Rec._Speed` 1 / 1.4 in 10.x `editor/npc.xml`). Before the last leg (`soldier_move_
/// sprigun_3` / `_4`, `commander_move_sprigun_4`) each casts 19652 "Hidden Suicide Team":
/// buff 4566 Stealth (20 s, MoveSpeedMul -300). The leg is the 5.4 m/s run slowed once by 30 %,
/// 0.378 m per 100 ms tick (vs 0.265 when applied twice).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs AAEMU_COMPACT_DB"]
async fn real_data_cradle_sprigg_squad_stealth_leg_is_the_run_slowed_once() {
    use crate::systems::skills::types::skill_result;
    let Ok(db) = std::env::var("AAEMU_COMPACT_DB") else {
        return;
    };
    let (server, world) = real_server(&db);
    crate::systems::quests::bridges::install(&server);
    server
        .systems
        .ai
        .set_paths_folder(app_root().join("Data").join("Path"));
    let _ = load_cradle(&server, &conn_of(&db));
    server
        .systems
        .npcs
        .spawns
        .get(INSTANCE_ID)
        .unwrap()
        .spawn_doodads(&server);
    let _player = place_player(&server, &world, 1, 176.1, 723.5, 182.4);
    for _ in 0..8 {
        crate::systems::npcs::spawn_manager::active_region_tick(&server);
    }
    let sprigg = npcs_of(&world, 11169);
    assert_eq!(sprigg.len(), 1);
    let sprigg = WorldObject::from(&sprigg[0]);
    sprigg.with_unit(|u| u.unit_mut().hp = 0);
    assert_eq!(
        crate::systems::skills::skill::unit_use_skill(&server, &sprigg, 18670, &sprigg),
        skill_result::SUCCESS
    );
    let stealthed =
        |npc: &NpcRef| WorldObject::from(npc).with_base_unit(|b| b.buffs().check_buff(4566));
    // Soldier 1's set 223: line 19656, `soldier_move_sprigun_1` (17.9 m), 19652 (1 s cast),
    // `soldier_move_sprigun_3` (5.5 m south). The casts run on the clock: tick in real time.
    let mut soldier = None;
    let mut run_steps = Vec::new();
    let mut stealth_steps = Vec::new();
    for _ in 0..300 {
        let before = soldier.as_ref().map(|s: &NpcRef| s.data().unit.transform);
        tick_ai(&server, 1);
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        if soldier.is_none() {
            soldier = npcs_of(&world, 12166).pop();
            continue;
        }
        let s = soldier.as_ref().unwrap();
        let (Some(a), b) = (before, s.data().unit.transform) else {
            continue;
        };
        let step = (b.x - a.x).hypot(b.y - a.y);
        if step < 0.01 {
            if !stealth_steps.is_empty() && stealth_steps.len() >= 10 {
                break;
            }
            continue;
        }
        if stealthed(s) {
            stealth_steps.push(step);
        } else {
            run_steps.push(step);
        }
    }
    let longest = |v: &[f32]| v.iter().copied().fold(0.0_f32, f32::max);
    assert!(
        run_steps.len() >= 25,
        "the first leg: {} steps",
        run_steps.len()
    );
    assert!(
        (0.52..=0.56).contains(&longest(&run_steps)),
        "the first leg is the 5.4 m/s run: {}",
        longest(&run_steps)
    );
    assert!(
        stealth_steps.len() >= 10,
        "the stealth leg: {} steps",
        stealth_steps.len()
    );
    let stealth = longest(&stealth_steps);
    assert!(
        (0.36..=0.39).contains(&stealth),
        "Stealth slows the run once (0.378 m per tick, 0.265 when applied twice): {stealth}"
    );
}
