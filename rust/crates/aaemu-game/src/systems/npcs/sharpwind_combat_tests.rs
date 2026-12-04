//! Sharpwind Mines regression tests using the 1.2 compact data and shipped paths.

use std::sync::Arc;
use std::time::Duration;

use crate::models::item_task::task_type;
use crate::server::GameServer;
use crate::systems::ai::{hooks, manager as ai};
use crate::systems::skills::data::effects::NpcControlEffect;
use crate::systems::skills::geometry::Target;
use crate::systems::skills::types::skill_result;
use crate::systems::skills::{relation, skill};
use crate::test_support::{spawn_player, test_character, TestClient};
use crate::world::{ObjectKind, PlayerRef, WorldInstance, WorldObject};

const WORLD: &str = "instance_cuttingwind_deadmine";
const ZONE: u32 = 262;

fn fixture() -> (Arc<GameServer>, Arc<WorldInstance>) {
    let db =
        std::env::var("AAEMU_COMPACT_DB").expect("set AAEMU_COMPACT_DB to the 1.2 compact data");
    super::burntcastle_dungeon_tests::real_encounter_server(&db, WORLD, ZONE)
}

fn place_player(
    server: &Arc<GameServer>,
    id: u32,
    x: f32,
    y: f32,
    z: f32,
) -> (TestClient, PlayerRef) {
    let client = TestClient::new(server, id, id);
    let mut ch = test_character(id, &format!("Sharpwind {id}"), x, y);
    ch.unit.level = 40;
    ch.unit.faction_id = 101;
    ch.unit.hp = 100;
    ch.unit.max_hp = 10_000;
    ch.unit.mp = 100;
    ch.unit.max_mp = 10_000;
    ch.unit.transform.set_xyz(x, y, z);
    ch.unit.transform.zone_id = ZONE;
    let player = spawn_player(server, &client, ch, 0x10_0000 + id);
    (client, player)
}

fn place_npc(
    server: &GameServer,
    world: &WorldInstance,
    template: u32,
    x: f32,
    y: f32,
    z: f32,
) -> WorldObject {
    let npc = super::npc::manager::create(server, 0, template).expect("NPC template");
    {
        let mut data = npc.data();
        data.unit.transform.set_xyz(x, y, z);
        data.unit.transform.zone_id = ZONE;
    }
    hooks::spawn_positioned(server, &npc);
    world.spawn(&npc, &server.view_ctx());
    hooks::spawned(server, &npc, "");
    WorldObject::from(&npc)
}

fn place_doodad(
    server: &GameServer,
    world: &Arc<WorldInstance>,
    template: u32,
    x: f32,
    y: f32,
    z: f32,
) -> WorldObject {
    let doodad = super::doodad::manager::create(server, world, 0, template, None, true).unwrap();
    {
        let mut data = doodad.data();
        data.transform.set_xyz(x, y, z);
        data.transform.zone_id = ZONE;
    }
    super::doodad::phase::init_doodad(&super::doodad::runtime::DoodadCtx::new(
        server,
        world.clone(),
        doodad.clone(),
    ));
    super::doodad::manager::spawn(server, world, &doodad);
    WorldObject::from(&doodad)
}

#[tokio::test(start_paused = true)]
#[ignore = "needs AAEMU_COMPACT_DB"]
async fn real_data_sharpwind_consumed_staves_still_restore_health_and_mana() {
    let (server, world) = fixture();
    for (id, template, interaction) in [(1, 5362, 19019), (2, 5363, 19022)] {
        let x = 400.0 + id as f32 * 25.0;
        let (_client, player) = place_player(&server, id, x, 330.0, 166.0);
        let staff = place_doodad(&server, &world, template, x + 1.0, 330.0, 166.0);
        assert_eq!(
            skill::unit_use_skill(&server, &WorldObject::from(&player), interaction, &staff),
            skill_result::SUCCESS,
        );
        tokio::time::sleep(Duration::from_secs(3)).await;
        assert!(world.object(staff.obj_id()).is_none(), "staff was consumed");
        let unit = &player.data().unit;
        let restored = if template == 5362 { unit.hp } else { unit.mp };
        assert!(
            restored > 100,
            "staff {template}: restored value {restored}"
        );
    }
}

#[tokio::test(start_paused = true)]
#[ignore = "needs AAEMU_COMPACT_DB"]
async fn real_data_sharpwind_ranged_thieves_keep_their_distance_and_cast_illusion() {
    let (server, world) = fixture();
    for (id, template) in [(1, 11358), (2, 11110), (3, 11111)] {
        let x = 400.0 + id as f32 * 100.0;
        let (_client, player) = place_player(&server, id, x, 330.0, 166.0);
        let thief = place_npc(&server, &world, template, x - 12.0, 330.0, 166.0);
        let npc = thief.as_npc().unwrap();
        if template == 11111 {
            let mut data = npc.data();
            data.unit.hp = data.unit.max_hp / 2;
        }
        ai::tick_all(&server, 100);
        hooks::engage(&server, npc, &WorldObject::from(&player));
        for _ in 0..5 {
            ai::tick_all(&server, 100);
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert!(
            (thief.transform().x - (x - 12.0)).abs() < 0.25,
            "{template} closed in"
        );
        if template == 11111 {
            let clones = world
                .all_of_kind(ObjectKind::Npc)
                .into_iter()
                .filter(|object| object.as_npc().unwrap().data().unit.template_id == 11582)
                .count();
            assert_eq!(clones, 2, "Illusion spawns both clones at half health");
        }
    }
}

#[tokio::test(start_paused = true)]
#[ignore = "needs AAEMU_COMPACT_DB"]
async fn real_data_sharpwind_frozen_zone_hits_enemies_only() {
    let (server, world) = fixture();
    let (_client, victim) = place_player(&server, 1, 410.0, 330.0, 166.0);
    victim.data().unit.hp = 10_000;
    let illusionist = place_npc(&server, &world, 11111, 410.5, 330.0, 166.0);
    let ally = place_npc(&server, &world, 11110, 411.0, 330.0, 166.0);
    let friendly_hp = [&illusionist, &ally].map(|npc| npc.as_npc().unwrap().data().unit.hp);
    let tasks = &server.systems.npcs.doodads.tasks;
    tasks.set_manual(true);
    let pos = crate::systems::skills::geometry::pos_unit_from(
        &server,
        &Target::Obj(WorldObject::from(&victim)),
    );
    super::doodad::interactions::summon_doodad_at(&server, &illusionist, &pos, 5150);
    let hazard = world
        .all_doodads()
        .into_iter()
        .find(|d| d.data().template_id == 5150)
        .expect("Frozen Zone");
    tasks.advance(&server, 2_000);
    let triggers = &server.systems.npcs.area_triggers;
    let attached = triggers.attached_to(hazard.obj_id);
    assert_eq!(attached.len(), 1);
    assert_eq!(attached[0].inside_buff_id, None);
    assert!(victim.data().unit.buffs.check_buff(3903));
    assert!(victim.data().unit.hp < 10_000, "1152 applies direct damage");
    for (npc, hp) in [&illusionist, &ally].into_iter().zip(friendly_hp) {
        assert!(!npc.with_base_unit(|unit| unit.buffs().check_buff(3903)));
        assert_eq!(npc.as_npc().unwrap().data().unit.hp, hp);
    }
    tasks.advance(&server, 200);
    assert!(attached[0].is_removed());
    assert!(triggers.attached_to(hazard.obj_id).is_empty());
}

#[tokio::test(start_paused = true)]
#[ignore = "needs AAEMU_COMPACT_DB"]
async fn real_data_generic_clout_damage_uses_its_source_and_ends_with_its_phase() {
    use super::doodad::manager;

    let (server, world) = fixture();
    let tasks = &server.systems.npcs.doodads.tasks;
    tasks.set_manual(true);
    let (_source_client, player) = place_player(&server, 1, 410.0, 330.0, 166.0);
    let (_ally_client, ally) = place_player(&server, 2, 410.5, 330.0, 166.0);
    let enemy = place_npc(&server, &world, 11111, 411.0, 330.0, 166.0);
    let prop = place_doodad(&server, &world, 5362, 409.0, 330.0, 166.0);
    let prop_group = prop.as_doodad().unwrap().data().func_group_id;

    // Use the real 1650 pulse (Hostile, no inside buff, no origin lookup) with a player
    // source and with a summoning NPC whose source would otherwise resolve to the doodad.
    let player_source = WorldObject::from(&player);
    let triggers = &server.systems.npcs.area_triggers;
    for source in [&enemy, &player_source] {
        let hazard = manager::create(&server, &world, 0, 6599, Some(source), true).unwrap();
        hazard.data().transform = player_source.transform();
        manager::spawn(&server, &world, &hazard);
        let hp = enemy.as_npc().unwrap().data().unit.hp;
        manager::do_change_phase(&server, &world, &hazard, Some(source), 17461);
        let attached = triggers.attached_to(hazard.obj_id);
        assert_eq!(attached.len(), 1);
        assert_eq!(attached[0].inside_buff_id, None);
        assert!(triggers.attached_to(prop.obj_id()).is_empty());
        if source.as_player().is_some() {
            assert!(enemy.as_npc().unwrap().data().unit.hp < hp);
        } else {
            assert_eq!(
                enemy.as_npc().unwrap().data().unit.hp,
                hp,
                "the faction-less clout cannot harm its summoner"
            );
        }
        assert_eq!(player.data().unit.hp, 100);
        assert_eq!(ally.data().unit.hp, 100);

        tasks.advance(&server, 200);
        assert!(attached[0].is_removed());
        // 1650 advances to group 17740, whose clout 1695 is a non-pulsing wait.
        let next = triggers.attached_to(hazard.obj_id);
        assert_eq!(next.len(), 1);
        assert_eq!(next[0].func_group_id, 17740);
        assert_eq!(next[0].tick_rate, 0);
        manager::delete(&server, &world, &hazard);
        assert!(triggers.attached_to(hazard.obj_id).is_empty());
        assert_eq!(prop.as_doodad().unwrap().data().func_group_id, prop_group);
    }
}

#[tokio::test(start_paused = true)]
#[ignore = "needs AAEMU_COMPACT_DB"]
async fn real_data_sharpwind_nerta_is_untargetable_through_both_bomb_drop_buffs() {
    let (server, world) = fixture();
    let (_client, player) = place_player(&server, 1, 620.0, 330.0, 166.0);
    let player = Target::Obj(WorldObject::from(&player));
    let nerta = place_npc(&server, &world, 11362, 622.0, 330.0, 166.0);
    let target = Target::Obj(nerta.clone());
    assert!(relation::can_attack(&server, &player, &target));
    assert_eq!(
        skill::unit_use_skill(&server, &nerta, 18813, &nerta),
        skill_result::SUCCESS
    );
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert!(nerta.as_npc().unwrap().data().unit.invisible);
    assert!(!relation::can_attack(&server, &player, &target));
    tokio::time::sleep(Duration::from_secs(7)).await;
    assert!(!nerta.as_npc().unwrap().data().unit.invisible);
    assert!(relation::can_attack(&server, &player, &target));
}

#[tokio::test(start_paused = true)]
#[ignore = "needs AAEMU_COMPACT_DB"]
async fn real_data_sharpwind_okape_plays_the_cinema_and_tornadoes_travel() {
    let (server, world) = fixture();
    let (mut client, _player) = place_player(&server, 1, 615.0, 641.0, 139.8);
    let (mut below, _player) = place_player(&server, 2, 615.0, 641.0, 124.0);
    client.drain();
    below.drain();
    place_npc(&server, &world, 12188, 613.275, 641.428, 139.873);
    let tornado = place_npc(&server, &world, 12014, 609.908, 598.787, 135.267);
    tokio::time::sleep(Duration::from_secs(1)).await;
    let sequence = b"id_262_01";
    assert!(client
        .drain()
        .iter()
        .any(|(_, body)| body.windows(sequence.len()).any(|b| b == sequence)));
    assert!(!below
        .drain()
        .iter()
        .any(|(_, body)| body.windows(sequence.len()).any(|b| b == sequence)));
    let before = tornado.transform();
    tornado.with_base_unit(|unit| {
        assert!(unit.buffs().check_buff(4225));
    });
    tornado
        .as_npc()
        .unwrap()
        .data()
        .unit
        .buffs
        .effects
        .iter_mut()
        .find(|buff| buff.template.id == 4225)
        .unwrap()
        .start_time_ms -= 4_000;
    for _ in 0..3 {
        ai::tick_all(&server, 100);
    }
    let after = tornado.transform();
    assert!((after.x - before.x).hypot(after.y - before.y) > 0.1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs AAEMU_COMPACT_DB"]
async fn real_data_sharpwind_allistair_runs_and_opens_the_warehouse_chest() {
    let (server, world) = fixture();
    let (_client, _player) = place_player(&server, 1, 455.0, 330.0, 167.0);
    let allistair = place_npc(&server, &world, 12111, 491.038, 325.178, 165.931);
    let chest = place_doodad(&server, &world, 5600, 398.5, 325.1, 168.537);
    let npc = allistair.as_npc().unwrap();
    let run_speed = crate::systems::ai::npc::running_move_speed(&server, npc);
    let run_step = run_speed * crate::systems::ai::npc::move_speed_mul(&allistair) * 0.1;
    assert!(run_step > 0.2, "the authored run speed is {run_speed} m/s");
    hooks::npc_control_effect(
        &server,
        &NpcControlEffect {
            id: 0,
            category_id: 5,
            param_int: 199,
            param_string: String::new(),
        },
        npc,
    );
    let mut peak_step = 0.0f32;
    let mut ticks = tokio::time::interval(Duration::from_millis(100));
    ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    for _ in 0..900 {
        ticks.tick().await;
        let before = allistair.transform();
        ai::tick_all(&server, 100);
        let after = allistair.transform();
        peak_step = peak_step.max((after.x - before.x).hypot(after.y - before.y));
        if chest.as_doodad().unwrap().data().func_group_id != 14412 {
            break;
        }
    }
    assert!(
        (run_step - peak_step).abs() < 0.02,
        "observed step {peak_step:.3} m, expected run step {run_step:.3} m"
    );
    let pos = allistair.transform();
    assert!((pos.x - 399.282).hypot(pos.y - 325.742) < 1.5);
    assert_ne!(
        chest.as_doodad().unwrap().data().func_group_id,
        14412,
        "the command set must walk the route and open the chest"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs AAEMU_COMPACT_DB"]
async fn real_data_sharpwind_powder_keg_consumes_the_pack_then_breaks_the_wall() {
    let (server, world) = fixture();
    // The keg's fuse (Timer 6543, 5000 ms) and its Final (2918, after 1000 ms) end exactly
    // 6 s after it is placed. A real 6 s sleep raced that, so the doodad tasks run on the
    // virtual clock here.
    let doodad_tasks = &server.systems.npcs.doodads.tasks;
    doodad_tasks.set_manual(true);
    let (_client, player) = place_player(&server, 1, 519.932, 362.755, 169.029);
    let rock = place_doodad(&server, &world, 5280, 519.932, 365.755, 169.029);
    let objects = || {
        world
            .all_of_kind(ObjectKind::Doodad)
            .into_iter()
            .filter(|obj| obj.as_doodad().unwrap().data().template_id == 5951)
            .count()
    };
    let caster = WorldObject::from(&player);
    let inventory = server.systems.npcs.hooks.economy.get().unwrap();
    assert!(inventory.try_equip_new_backpack(
        &server,
        &player,
        task_type::SKILL_REAGENTS,
        25002,
        1
    ));
    assert_eq!(
        skill::unit_use_skill(&server, &caster, 18715, &caster),
        skill_result::SUCCESS
    );
    // The cast's plot runs on real time: poll with a generous deadline.
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    while !(super::hooks::backpack_slot_empty(&player) && objects() == 1)
        && std::time::Instant::now() < deadline
    {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(super::hooks::backpack_slot_empty(&player));
    assert_eq!(objects(), 1);
    assert_ne!(
        skill::unit_use_skill(&server, &caster, 18715, &caster),
        skill_result::SUCCESS
    );
    let rock_intact = || rock.as_doodad().unwrap().data().func_group_id == 13665;
    // One millisecond before the fuse fires, the keg and the wall still stand.
    doodad_tasks.advance(&server, 4_999);
    assert_eq!(objects(), 1, "the keg waits for its five-second fuse");
    assert!(rock_intact());
    // The fuse detonates the keg; its invisible Final phase stays one more second.
    doodad_tasks.advance(&server, 1);
    assert_eq!(objects(), 1, "the detonated keg waits for its Final");
    doodad_tasks.advance(&server, 1_000);
    assert_eq!(objects(), 0);
    // The explosion skill's hit on the wall may still be in flight on real time.
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    while rock_intact() && std::time::Instant::now() < deadline {
        doodad_tasks.advance(&server, 100);
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(!rock_intact(), "the explosion breaks the wall");
}

#[tokio::test(start_paused = true)]
#[ignore = "needs AAEMU_COMPACT_DB"]
async fn real_data_sharpwind_powder_keg_blast_fires_once_with_player_in_contact() {
    use crate::systems::instances::encounters::sharpwind::{
        KEG_BLAST_SKILL, KEG_SPENT_PHASE, POWDER_KEG_DOODAD,
    };
    use crate::systems::npcs::{gimmick::manager::tick_all, hooks::SkillsBridge};

    struct TickDuringDetonation(Arc<dyn SkillsBridge>);

    impl SkillsBridge for TickDuringDetonation {
        fn use_gimmick_skill(
            &self,
            server: &GameServer,
            caster: Option<&WorldObject>,
            gimmick: &WorldObject,
            skill_id: u32,
            pos: (f32, f32, f32),
        ) -> bool {
            let fired = self
                .0
                .use_gimmick_skill(server, caster, gimmick, skill_id, pos);
            // Run the real contact scan after the fuse's cast and before it removes the
            // gimmick, reproducing the two live casts without racing the tick task.
            tick_all(server, Duration::from_millis(50));
            fired
        }

        fn use_gimmick_collision_skill(
            &self,
            server: &GameServer,
            gimmick: &WorldObject,
            unit: &WorldObject,
            skill_id: u32,
        ) -> bool {
            self.0
                .use_gimmick_collision_skill(server, gimmick, unit, skill_id)
        }
    }

    let (server, world) = fixture();
    let skills = &server.systems.npcs.hooks.skills;
    skills.install(Arc::new(TickDuringDetonation(skills.get().unwrap())));
    let tasks = &server.systems.npcs.doodads.tasks;
    tasks.set_manual(true);
    let (mut client, player) = place_player(&server, 1, 519.932, 362.755, 169.029);
    player.data().unit.hp = 10_000;
    let keg = place_doodad(
        &server,
        &world,
        POWDER_KEG_DOODAD,
        519.932,
        363.755,
        169.029,
    );
    let blast_count = |client: &mut TestClient| {
        client
            .drain()
            .iter()
            .filter(|(opcode, body)| {
                *opcode == crate::opcodes::sc::SCSkillFiredPacket
                    && body.starts_with(&KEG_BLAST_SKILL.to_le_bytes())
            })
            .count()
    };

    tasks.advance(&server, 4_999);
    assert_eq!(blast_count(&mut client), 0);
    tasks.advance(&server, 1);
    assert_eq!(
        keg.as_doodad().unwrap().data().func_group_id,
        KEG_SPENT_PHASE as u32
    );
    assert_eq!(blast_count(&mut client), 1);
    assert!(world.all_of_kind(ObjectKind::Gimmick).is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs AAEMU_COMPACT_DB"]
async fn real_data_sharpwind_colossus_smashes_hit_in_front() {
    let (server, world) = fixture();
    for (index, id) in [18374, 18401].into_iter().enumerate() {
        let x = 597.0 + index as f32 * 30.0;
        let boss = place_npc(&server, &world, 11363, x, 423.4, 153.7);
        let (_client, front) = place_player(&server, index as u32 * 2 + 1, x, 427.0, 153.7);
        let (_client, back) = place_player(&server, index as u32 * 2 + 2, x, 419.8, 153.7);
        front.data().unit.hp = 10_000;
        back.data().unit.hp = 10_000;
        crate::systems::ai::npc::look_towards(
            &server,
            boss.as_npc().unwrap(),
            crate::systems::ai::npc::world_pos(&server, &WorldObject::from(&front)),
            4,
        );
        assert_eq!(
            skill::unit_use_skill(&server, &boss, id, &boss),
            skill_result::SUCCESS
        );
        for _ in 0..50 {
            if front.data().unit.hp < 10_000 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert!(front.data().unit.hp < 10_000, "smash {id} hits in front");
        assert_eq!(
            back.data().unit.hp,
            10_000,
            "smash {id} leaves the back safe"
        );
    }
}

#[tokio::test(start_paused = true)]
#[ignore = "needs AAEMU_COMPACT_DB"]
async fn real_data_sharpwind_colossus_chases_inside_its_room() {
    let (server, world) = fixture();
    let (_client, player) = place_player(&server, 1, 617.74, 446.267, 151.099);
    let boss = place_npc(&server, &world, 11363, 614.4, 423.4, 153.7);
    let npc = boss.as_npc().unwrap();
    for _ in 0..3 {
        ai::tick_all(&server, 100);
    }
    hooks::engage(&server, npc, &WorldObject::from(&player));
    for _ in 0..5 {
        ai::tick_all(&server, 100);
    }
    assert!(
        boss.transform().y > 423.6,
        "the boss chases within the room"
    );
    assert!(npc.data().unit.is_in_battle);
    assert!(crate::systems::ai::npc::in_stonebrother_arena(
        crate::systems::ai::npc::world_pos(&server, &boss)
    ));
}

#[tokio::test(start_paused = true)]
#[ignore = "needs AAEMU_COMPACT_DB"]
async fn real_data_sharpwind_aggro_help_cannot_chain_to_the_floor_above() {
    let (server, world) = fixture();
    let (_client, player) = place_player(&server, 1, 410.0, 330.0, 164.0);
    let victim = WorldObject::from(&player);
    let leader = place_npc(&server, &world, 11358, 411.0, 330.0, 164.0);
    let ally = place_npc(&server, &world, 11110, 416.0, 330.0, 164.0);
    let upstairs = place_npc(&server, &world, 11110, 416.0, 330.0, 169.0);
    let has_aggro = |npc: &WorldObject| {
        npc.as_npc()
            .unwrap()
            .data()
            .unit
            .skill_state
            .aggro_table
            .contains_key(&victim.obj_id())
    };
    ai::run_now(&server, leader.obj_id(), |context| {
        crate::systems::ai::behaviors::update_aggro_help(context, &victim, 200.0)
    })
    .unwrap();
    assert!(has_aggro(&ally), "the nearby ally still joins");
    assert!(!has_aggro(&upstairs), "the other floor stays idle");
}

fn ground_fixture() -> Option<(Arc<GameServer>, Arc<WorldInstance>)> {
    use crate::data::client_files::ClientFileManager;
    use crate::data::world_templates::WorldTemplates;
    use crate::data::GameData;
    use crate::systems::npcs::heightmap::{HeightmapConfig, HeightmapWorlds};

    let db = std::env::var("AAEMU_COMPACT_DB").ok()?;
    let pak = std::env::var("AAEMU_GAME_PAK").ok()?;
    let conn =
        rusqlite::Connection::open_with_flags(&db, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .expect("compact db");
    let app = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("app");
    let files = Arc::new(ClientFileManager::from_sources(&[pak], &app));
    let ctx = crate::systems::DataLoadCtx {
        conn: &conn,
        app_path: &app,
        files: &files,
        language: "en_us",
    };
    let mut data = GameData::empty();
    data.skills = crate::data::SkillData::load(&conn).expect("buff and skill metadata");
    data.formulas = crate::data::formulas::FormulaManager::load(&conn).expect("formulas");
    let localization = crate::data::world_data::Localization::load(&conn, "en_us").unwrap();
    data.factions = crate::data::world_data::FactionData::load(&conn, &localization).unwrap();
    data.items = crate::data::items::ItemData::load(&conn).expect("items");
    data.systems.economy.loot =
        crate::systems::economy::loot_data::LootData::load(&conn).expect("loot packs");
    data.systems.skills = crate::systems::skills::Data::load(&ctx).expect("skills data");
    data.systems.npcs = crate::systems::npcs::Data::load(&ctx).expect("npcs data");
    data.systems.ai = crate::systems::ai::Data::load(&ctx).expect("ai data");
    data.systems.quests = crate::systems::quests::Data::load(&ctx).expect("quests data");
    data.systems.instances = crate::systems::instances::Data::load(&ctx).expect("instance data");
    let worlds = WorldTemplates::load(&files, &app).expect("world templates");
    let template = worlds
        .get_world_template_by_name(WORLD)
        .expect("Sharpwind template")
        .clone();
    let mut config = crate::config::AppConfig {
        id: 1,
        ..Default::default()
    };
    config.world.geo_data_mode = true;
    let server = Arc::new(crate::test_support::test_server_with_world_config(
        data,
        template.clone(),
        config,
    ));
    server.set_self();
    let heights = Arc::new(HeightmapWorlds::new(
        files.clone(),
        &server.game_data.worlds,
        HeightmapConfig {
            heightmaps_enable: true,
            geo_data_mode: true,
            pre_load_terrain: false,
            placement_strict_surface: false,
        },
    ));
    server.systems.npcs.heightmaps.install(heights);
    crate::systems::ai::geodata::start(&server);
    let world = server.world.create_world_instance(Arc::new(template), 0);
    crate::systems::skills::bind(&server);
    crate::systems::npcs::install_hooks(&server);
    crate::systems::ai::hooks::install(&server);
    crate::systems::quests::bridges::install(&server);
    crate::systems::economy::bridges::install(&server);
    server.systems.ai.set_paths_folder(app.join("Data/Path"));
    Some((server, world))
}

/// Packmates 2-3 m apart on the same floor must still assist on a ranged pull (15-25 m away),
/// while a mob on another floor (5 m above) stays idle.
#[tokio::test(start_paused = true)]
#[ignore = "needs AAEMU_COMPACT_DB"]
async fn real_data_sharpwind_packmates_link_on_ranged_pull_on_same_floor() {
    let (server, world) = fixture();
    let (_client, player) = place_player(&server, 1, 410.0, 330.0, 164.0);
    let victim = WorldObject::from(&player);
    // Player pulls from 20 m away; packmate stands 3 m beside the pulled mob.
    let leader = place_npc(&server, &world, 11106, 430.0, 330.0, 164.0);
    let packmate = place_npc(&server, &world, 11107, 433.0, 330.0, 164.0);
    let upstairs = place_npc(&server, &world, 11107, 433.0, 330.0, 169.0);
    let has_aggro = |npc: &WorldObject| {
        npc.as_npc()
            .unwrap()
            .data()
            .unit
            .skill_state
            .aggro_table
            .contains_key(&victim.obj_id())
    };
    ai::run_now(&server, leader.obj_id(), |context| {
        crate::systems::ai::behaviors::update_aggro_help(context, &victim, 200.0)
    })
    .unwrap();
    assert!(
        has_aggro(&packmate),
        "packmate 3 m away on same floor must join a 20 m ranged pull"
    );
    assert!(!has_aggro(&upstairs), "mob 5 m above must stay idle");
}

/// Okape's spawn cinema (51, `id_262_01`) must reach players triggering sphere 1968 even at its
/// south edge (~69 m south and two world regions away from Okape), while still excluding floors
/// more than 8 m below.
#[tokio::test(start_paused = true)]
#[ignore = "needs AAEMU_COMPACT_DB"]
async fn real_data_sharpwind_okape_cinema_reaches_sphere_1968_south_edge() {
    let (server, world) = fixture();
    let (mut south_edge, _p1) = place_player(&server, 1, 609.95, 573.5, 135.3);
    let (mut below, _p2) = place_player(&server, 2, 615.0, 641.0, 124.0);
    south_edge.drain();
    below.drain();
    place_npc(&server, &world, 12188, 613.275, 641.428, 139.873);
    tokio::time::sleep(Duration::from_secs(1)).await;
    let sequence = b"id_262_01";
    assert!(
        south_edge
            .drain()
            .iter()
            .any(|(_, body)| body.windows(sequence.len()).any(|b| b == sequence)),
        "player at sphere 1968 south edge must receive Okape's cinema"
    );
    assert!(
        !below
            .drain()
            .iter()
            .any(|(_, body)| body.windows(sequence.len()).any(|b| b == sequence)),
        "player on a floor > 8 m below stays excluded"
    );
}

/// Allistair's warehouse blast (19501) breaks the hidden rock wall (5555, family 50023) behind
/// Nerta's warehouse chest from phase 14314 -> 14315 -> 14699.
#[tokio::test(start_paused = true)]
#[ignore = "needs AAEMU_COMPACT_DB"]
async fn real_data_sharpwind_allistair_breaks_warehouse_rock_wall_5555() {
    let (server, world) = fixture();
    let tasks = &server.systems.npcs.doodads.tasks;
    tasks.set_manual(true);
    let allistair = place_npc(&server, &world, 12111, 395.0, 324.0, 167.2);
    let wall = place_doodad(&server, &world, 5555, 391.493, 323.22, 167.152);
    wall.as_doodad().unwrap().data().family_id = 50_023;
    assert_eq!(wall.as_doodad().unwrap().data().func_group_id, 14_314);
    assert_eq!(
        skill::unit_use_skill(&server, &allistair, 19501, &allistair),
        skill_result::SUCCESS
    );
    assert_eq!(
        wall.as_doodad().unwrap().data().func_group_id,
        14_315,
        "19501 transitions warehouse rock wall 5555 into its shattering phase"
    );
    tasks.advance(&server, 5_000);
    assert_eq!(
        wall.as_doodad().unwrap().data().func_group_id,
        14_699,
        "5555 settles into its broken phase 14699"
    );
}

/// Stonebrother Colossus (11363) Overwhelm (18406, plot 388) drops falling rock gimmicks (50)
/// from above the player under Colossus's faction; the rocks fall under gravity, damage the
/// player via 18252 without harming or hiding Colossus, and spawn at most one shatter doodad
/// (5080) per rock impact instead of multiplying exponentially.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs AAEMU_COMPACT_DB and AAEMU_GAME_PAK"]
async fn real_data_sharpwind_colossus_overwhelm_drops_hostile_rocks_with_single_shatter() {
    let Some((server, world)) = ground_fixture() else {
        return;
    };
    let (_client, player) = place_player(&server, 1, 614.4, 431.0, 152.9);
    {
        let mut pd = player.data();
        pd.unit.max_hp = 100_000;
        pd.unit.hp = 100_000;
    }
    let boss = place_npc(&server, &world, 11363, 614.4, 423.4, 153.7);
    let boss_faction = boss.as_npc().unwrap().data().unit.faction_id;
    let boss_hp_before = boss.as_npc().unwrap().data().unit.hp;
    for _ in 0..3 {
        ai::tick_all(&server, 100);
    }
    crate::systems::ai::npc::look_towards(
        &server,
        boss.as_npc().unwrap(),
        crate::systems::ai::npc::world_pos(&server, &WorldObject::from(&player)),
        4,
    );
    assert_eq!(
        skill::unit_use_skill(&server, &boss, 18406, &boss),
        skill_result::SUCCESS
    );
    let mut saw_elevated_rock = false;
    let mut max_shatter_doodads = 0usize;
    for _ in 0..60 {
        tokio::time::sleep(Duration::from_millis(50)).await;
        for obj in world.all_of_kind(ObjectKind::Gimmick) {
            if let Some(g) = obj.as_gimmick() {
                let gd = g.data();
                if gd.unit.template_id == 50 {
                    assert_eq!(
                        gd.unit.faction_id, boss_faction,
                        "falling rock 50 must belong to Colossus's faction, not the player's"
                    );
                    assert_eq!(gd.spawner_unit_id, boss.obj_id());
                    if gd.unit.transform.z > player.data().unit.transform.z + 2.0 {
                        saw_elevated_rock = true;
                    }
                }
            }
        }
        super::gimmick::manager::tick_all(&server, Duration::from_millis(50));
        let shatters = world
            .all_doodads()
            .into_iter()
            .filter(|d| d.data().template_id == 5080)
            .count();
        max_shatter_doodads = max_shatter_doodads.max(shatters);
    }
    assert!(
        saw_elevated_rock,
        "Overwhelm boulders must spawn overhead instead of at ground level"
    );
    assert!(
        player.data().unit.hp < 100_000,
        "Overwhelm and falling rocks must damage the player"
    );
    assert!(
        max_shatter_doodads <= 9,
        "at most one 5080 shatter doodad per falling rock (got {max_shatter_doodads})"
    );
    assert!(!boss.as_npc().unwrap().data().unit.invisible);
    assert_eq!(boss.as_npc().unwrap().data().unit.hp, boss_hp_before);
}

/// Stonebrother Colossus (11363) must keep aggro in the boss room's corners and west entry and
/// close into melee smash range (< 7.5 m centre-to-centre) instead of parking at 10.5 m.
#[tokio::test(start_paused = true)]
#[ignore = "needs AAEMU_COMPACT_DB"]
async fn real_data_sharpwind_colossus_chases_to_melee_and_keeps_aggro_in_room_corners() {
    let (server, world) = fixture();
    for (id, (px, py, pz)) in [
        (1, (576.0f32, 424.0f32, 152.9f32)),
        (2, (638.0, 446.0, 151.0)),
    ] {
        let (_client, player) = place_player(&server, id, px, py, pz);
        {
            let mut pd = player.data();
            pd.unit.max_hp = 100_000;
            pd.unit.hp = 100_000;
        }
        let boss = place_npc(&server, &world, 11363, 614.4, 423.4, 153.7);
        let npc = boss.as_npc().unwrap();
        let now = crate::world::now_ms();
        {
            let mut nd = npc.data();
            for sk in [18374, 18401, 18406, 19248, 19528] {
                nd.unit.cooldowns.add_cooldown(sk, 60_000, now);
            }
        }
        for _ in 0..3 {
            ai::tick_all(&server, 100);
        }
        hooks::engage(&server, npc, &WorldObject::from(&player));
        for _ in 0..80 {
            ai::tick_all(&server, 100);
        }
        let bpos = boss.transform();
        let center_dist = (bpos.x - px).hypot(bpos.y - py);
        assert!(
            npc.data().unit.is_in_battle,
            "Colossus must stay in battle for room corner ({px}, {py})"
        );
        assert!(
            center_dist < 7.5,
            "Colossus must close into melee reach for ({px}, {py}), stopped at {center_dist:.2} m"
        );
        super::npc::manager::delete(&server, &world, npc);
    }
}

/// Blackbeard Thieves Bomber (11109) turns toward the player and casts 18104; its gimmick 47
/// arcs ballistically under gravity onto the cave floor instead of flying into the ceiling, then
/// detonates 18577 damaging the player.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs AAEMU_COMPACT_DB and AAEMU_GAME_PAK"]
async fn real_data_sharpwind_bomber_throws_ballistic_bomb_18104() {
    let Some((server, world)) = ground_fixture() else {
        return;
    };
    let (_client, player) = place_player(&server, 1, 524.0, 329.7, 165.7);
    {
        let mut pd = player.data();
        pd.unit.max_hp = 100_000;
        pd.unit.hp = 100_000;
    }
    let bomber = place_npc(&server, &world, 11109, 518.0, 329.7, 166.0);
    // Start facing north (+Y), away from the player to the east (+X).
    bomber.with_transform(|t| t.rot_z = 0.0);
    for _ in 0..3 {
        ai::tick_all(&server, 100);
    }
    hooks::engage(
        &server,
        bomber.as_npc().unwrap(),
        &WorldObject::from(&player),
    );
    let mut bomb_spawned = false;
    let mut max_bomb_z = 0.0f32;
    let mut final_bomb_z = 0.0f32;
    for _ in 0..80 {
        ai::tick_all(&server, 100);
        super::gimmick::manager::tick_all(&server, Duration::from_millis(50));
        for obj in world.all_of_kind(ObjectKind::Gimmick) {
            if let Some(g) = obj.as_gimmick() {
                let gd = g.data();
                if gd.unit.template_id == 47 {
                    bomb_spawned = true;
                    max_bomb_z = max_bomb_z.max(gd.unit.transform.z);
                    final_bomb_z = gd.unit.transform.z;
                }
            }
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(
        bomb_spawned,
        "Bomber 11109 must throw bomb gimmick 47 via 18104"
    );
    assert!(
        max_bomb_z < 176.0 && final_bomb_z < 170.0,
        "bomb 47 must follow a ballistic arc onto the floor (max_z={max_bomb_z:.1}, final_z={final_bomb_z:.1})"
    );
    assert!(
        player.data().unit.hp < 100_000,
        "ballistic bomb 47 detonation (18577) must damage the player"
    );
}

/// Right Hand of Nerta Vera (12150) must close inside hit1's reach (<= 1.8 m edge-to-edge)
/// before casting Rapid Strike (18422) so the slashes connect instead of whiffing at 5 m.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs AAEMU_COMPACT_DB"]
async fn real_data_sharpwind_vera_closes_in_and_lands_rapid_strike_18422() {
    let (server, world) = fixture();
    let (_client, player) = place_player(&server, 1, 512.0, 327.6, 166.0);
    {
        let mut pd = player.data();
        pd.unit.max_hp = 100_000;
        pd.unit.hp = 100_000;
    }
    let vera = place_npc(&server, &world, 12150, 503.4, 327.6, 166.0);
    for _ in 0..3 {
        ai::tick_all(&server, 100);
    }
    hooks::engage(&server, vera.as_npc().unwrap(), &WorldObject::from(&player));
    let mut fired_18422_dist = None;
    for _ in 0..80 {
        ai::tick_all(&server, 100);
        tokio::time::sleep(Duration::from_millis(40)).await;
        if fired_18422_dist.is_none()
            && vera
                .as_npc()
                .unwrap()
                .data()
                .unit
                .cooldowns
                .cooldowns
                .contains_key(&18422)
        {
            fired_18422_dist = Some(crate::systems::ai::npc::distance_to(
                &server,
                &vera,
                &WorldObject::from(&player),
                false,
            ));
        }
        if fired_18422_dist.is_some() && player.data().unit.hp < 100_000 {
            break;
        }
    }
    let dist = fired_18422_dist.expect("Vera 12150 must cast Rapid Strike 18422 above 50% HP");
    assert!(
        dist <= 2.1,
        "Vera must close into hit1 reach before casting 18422 (fired at {dist:.2} m)"
    );
    assert!(
        player.data().unit.hp < 100_000,
        "Rapid Strike 18422 slashes must damage the player"
    );
}

/// Nerta (11362): intro route 197 walks at actor walk speed (finishing inside her 10 s neutral
/// spawn buff 4504), room leash lets her chase from the west end to the east entrance without
/// resetting, collision-aware waypoint routing avoids cave-wall climbs / ledge freezes, and
/// Flying Kick (18840) turns toward her target before leaping.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs AAEMU_COMPACT_DB and AAEMU_GAME_PAK"]
async fn real_data_sharpwind_nerta_intro_chase_flying_kick_and_room_leash() {
    let Some((server, world)) = ground_fixture() else {
        return;
    };
    let (_client, player) = place_player(&server, 1, 558.0, 328.0, 166.8);
    {
        let mut pd = player.data();
        pd.unit.max_hp = 10_000_000;
        pd.unit.hp = 10_000_000;
    }

    // 1. Intro path (`cmd_set 197` / `aipath_nerta_boss1`): finishes in < 10 s (100 ticks).
    let nerta = place_npc(&server, &world, 11362, 516.301, 329.663, 165.977);
    for _ in 0..95 {
        ai::tick_all(&server, 100);
    }
    let beh = ai::run_now(&server, nerta.obj_id(), |ctx| ctx.ai.current_behavior()).unwrap();
    assert_eq!(
        beh,
        Some(crate::systems::ai::framework::BehaviorKind::HoldPosition),
        "Nerta must finish aipath_nerta_boss1 within her 10 s intro buff"
    );
    crate::systems::skills::buffs::remove_buff(&server, &nerta, 4504);

    // 2. Chase from west end `(501.4, 330.1)` all the way to east entrance `(558, 328)` (56 m >
    // default 50 m return_distance) without resetting.
    let now = crate::world::now_ms();
    {
        let mut nd = nerta.as_npc().unwrap().data();
        for sk in [18813, 18788, 18840, 18872, 18889] {
            nd.unit.cooldowns.add_cooldown(sk, 60_000, now);
        }
    }
    hooks::engage(
        &server,
        nerta.as_npc().unwrap(),
        &WorldObject::from(&player),
    );
    for _ in 0..100 {
        ai::tick_all(&server, 100);
    }
    let d_east =
        crate::systems::ai::npc::distance_to(&server, &nerta, &WorldObject::from(&player), false);
    assert!(
        nerta.as_npc().unwrap().data().unit.is_in_battle && d_east < 2.5,
        "Nerta must chase to east entrance without leashing (in_battle={}, dist={d_east:.2})",
        nerta.as_npc().unwrap().data().unit.is_in_battle
    );

    // 3. Previously problematic wall-corner chase (`north (519, 355)` -> `(486, 334)`): no
    // cave-wall climb to Z=172 and no ledge freeze. Clear the previous wall-clock repath stamp
    // since step 2 ran 100 synthetic ticks in < 50 ms (< `REPATH_MIN_INTERVAL_MS`).
    nerta.with_transform(|t| t.set_xyz(519.0, 355.0, 165.5));
    player.data().unit.transform.set_xyz(486.0, 334.0, 166.2);
    crate::systems::ai::npc::check_moved_position(&server, &nerta);
    crate::systems::ai::npc::check_moved_position(&server, &WorldObject::from(&player));
    ai::run_now(&server, nerta.obj_id(), |ctx| {
        ctx.ai.chase_path = None;
        ctx.ai.path_node.found_path.clear();
        ctx.ai.path_node.end_point_pos = Default::default();
        ctx.ai.ledge_block = None;
    });
    let mut max_z = 165.5f32;
    let mut min_d = f32::MAX;
    for _ in 0..100 {
        ai::tick_all(&server, 100);
        max_z = max_z.max(nerta.transform().z);
        min_d = min_d.min(crate::systems::ai::npc::distance_to(
            &server,
            &nerta,
            &WorldObject::from(&player),
            false,
        ));
    }
    assert!(
        min_d < 2.5 && max_z < 168.5,
        "Nerta must route around NW wall without climbing or freezing (min_d={min_d:.2}, max_z={max_z:.1})"
    );

    // 4. Flying Kick (18840): turns to face player at +X instead of leaping north (+Y).
    nerta.with_transform(|t| {
        t.set_xyz(516.3, 329.7, 166.0);
        t.rot_z = 0.0;
    });
    player.data().unit.transform.set_xyz(524.0, 329.7, 165.6);
    crate::systems::ai::npc::check_moved_position(&server, &nerta);
    crate::systems::ai::npc::check_moved_position(&server, &WorldObject::from(&player));
    ai::run_now(&server, nerta.obj_id(), |ctx| {
        ctx.ai.chase_path = None;
        ctx.ai.path_node.found_path.clear();
        ctx.ai.path_node.end_point_pos = Default::default();
        ctx.ai.ledge_block = None;
    });
    {
        let mut nd = nerta.as_npc().unwrap().data();
        nd.unit.cooldowns.cooldowns.clear();
        for sk in [18813, 18788, 18872, 18889] {
            nd.unit.cooldowns.add_cooldown(sk, 60_000, now + 60_000);
        }
    }
    for _ in 0..30 {
        ai::tick_all(&server, 100);
        tokio::time::sleep(Duration::from_millis(60)).await;
        if nerta.transform().x > 520.0 {
            break;
        }
    }
    let after = nerta.transform();
    assert!(
        after.x > 520.0 && (after.y - 329.7).abs() < 2.0,
        "Flying Kick 18840 must leap east toward the player, ended at ({:.1}, {:.1})",
        after.x,
        after.y
    );
}

/// Opening Nerta's treasure chest (6130, open skill 20621) with a full bag must broadcast
/// `SCLootableStatePacket(DOODAD, id, true)`, preserve `Stone Lion's Eye` (25675), and grant it
/// when the player frees a slot and sends `CSLootOpenBagPacket`.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs AAEMU_COMPACT_DB"]
async fn real_data_sharpwind_nerta_chest_6130_preserves_stone_lions_eye_on_full_bag() {
    use crate::net::registry::ClientPacket;
    use crate::systems::economy::{
        inventory::Inv,
        loot_packets::{loot_owner_type, SCLootableStatePacket},
        looting::CSLootOpenBagPacket,
    };
    use aaemu_commons::{Marshal, PacketStream};

    const WATER: u32 = 15694;
    const NERTA_CHEST: u32 = 6130;
    const OPEN_SKILL: u32 = 20621;
    const STONE_LIONS_EYE: u32 = 25675;

    let (server, world) = fixture();
    let chest = super::doodad::manager::create(&server, &world, 0, NERTA_CHEST, None, false)
        .expect("Nerta chest 6130");
    {
        let mut d = chest.data();
        d.transform.set_xyz(516.3, 329.7, 166.0);
        d.transform.zone_id = ZONE;
    }
    super::doodad::manager::init_doodad(&server, &world, &chest);
    super::doodad::manager::spawn(&server, &world, &chest);

    let (mut client, player) = place_player(&server, 1, 516.3, 329.7, 166.0);
    client.conn.active_char = Some(player.clone());

    let inventory = server.systems.npcs.hooks.economy.get().unwrap();
    Inv::of(&player).bag().lock().unwrap().set_container_size(1);
    assert!(inventory.acquire_item(&server, &player, task_type::LOOT, WATER, 1, -1));
    client.drain();

    super::doodad::manager::use_doodad(
        &server,
        &world,
        &chest,
        Some(&WorldObject::from(&player)),
        OPEN_SKILL,
        0,
    );
    // Wait for the 1300 ms open timer AND its post-phase auto-loot attempt to finish
    // (polling avoids flaking when many real-data tests share CPU cores).
    for _ in 0..60 {
        tokio::time::sleep(Duration::from_millis(50)).await;
        if chest.data().phase.pending_loot.is_some() {
            break;
        }
    }
    let frames = client.drain();
    let mut expected_body = PacketStream::new();
    SCLootableStatePacket {
        loot_owner_type: loot_owner_type::DOODAD,
        loot_owner_obj_id: chest.obj_id,
        has_loot: true,
    }
    .write(&mut expected_body);
    assert!(
        frames.iter().any(|(op, body)| {
            *op == crate::opcodes::sc::SCLootableStatePacket && body == expected_body.as_bytes()
        }),
        "Nerta's chest 6130 must broadcast SCLootableStatePacket(DOODAD, true) on full bag"
    );
    assert_eq!(inventory.item_count(&server, &player, STONE_LIONS_EYE), 0);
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
    assert_eq!(
        inventory.item_count(&server, &player, STONE_LIONS_EYE),
        1,
        "Nerta's chest 6130 must grant Stone Lion's Eye (25675) once bag space is freed"
    );
    assert!(
        chest.data().phase.deleted,
        "Nerta's chest 6130 despawns once Stone Lion's Eye is claimed"
    );
}
