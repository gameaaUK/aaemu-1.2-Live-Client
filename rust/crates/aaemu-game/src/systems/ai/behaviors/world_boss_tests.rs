//! Regression tests for world-boss combat and damage paths:
//! - `Idle` -> combat transition on aggro (e.g. Farkrag 8123 after ReturnState or Alert),
//! - directional `SelfTarget` cone facing (Farkrag 14669/14564 Tremor, Grathax, Hanure, etc.),
//! - `PosTarget` target-selected world-position aiming (Morpheus, Glenn, Hound of Kyrios, Kraken),
//! - `min_range > 0` chase stop buffer (Kraken 7607 `min_range = 10` deadlock),
//! - `AlmightyNpc` `dice = 0` (`timeRange`) uniform rotation + `base_skill_id` fallback (Stena 14169),
//! - `phase_dragon_fly_path` staying in combat when no flight path is loaded (Red Dragon 12411).

use std::collections::BTreeSet;
use std::sync::Arc;

use crate::data::world_data::{FactionRelation, SystemFaction};
use crate::data::GameData;
use crate::models::movement::GameStanceType;
use crate::models::npc::Npc;
use crate::systems::ai::data::{ActorModel, GameStance};
use crate::systems::ai::framework::{AiCtx, AiKind, BehaviorKind, NpcAi};
use crate::systems::ai::params::{AiParamType, AiParams, AiSkill, AiSkillList, SkillList};
use crate::systems::npcs::npc::data::NpcTemplate;
use crate::systems::skills::data::{EffectKind, EffectTemplate, SkillEffect, SkillTemplate};
use crate::systems::skills::state::SkillRun;
use crate::systems::skills::types::{
    skill_result, DamageType, RelationState, SkillTargetRelation, SkillTargetSelection,
    SkillTargetType,
};
use crate::test_support::{spawn_player, test_character, test_server_with, TestClient};
use crate::world::{now_ms, Entity, WorldObject};

use super::chase::check_pipe_name;
use super::skill_use::refresh_skill_queue;
use super::*;

fn hostile_factions(data: &mut GameData) {
    for id in [101, 115] {
        data.factions.add(SystemFaction {
            id,
            ..Default::default()
        });
    }
    data.factions.relations.push(FactionRelation {
        id: 101,
        id2: 115,
        state: RelationState::Hostile as u8,
        exp_time: 0,
    });
}

fn fixed_skill_effect(effect_id: u32, actual_id: u32) -> SkillEffect {
    SkillEffect {
        effect_id,
        template: Some((EffectKind::DamageEffect, actual_id)),
        weight: 0,
        start_level: 0,
        end_level: 255,
        friendly: false,
        non_friendly: true,
        target_buff_tag_id: 0,
        target_no_buff_tag_id: 0,
        source_buff_tag_id: 0,
        source_no_buff_tag_id: 0,
        chance: 100,
        front: false,
        back: false,
        target_npc_tag_id: 0,
        application_method: 1, // Target
        consume_source_item: false,
        consume_item_id: 0,
        consume_item_count: 0,
        always_hit: true,
        item_set_id: 0,
        interaction_success_hit: false,
    }
}

fn runner_model(data: &mut GameData, model_id: u32, radius: f32, run_speed: f32) {
    let mk_stance = |stance_id: GameStanceType| GameStance {
        id: u32::from(stance_id.0) + 1,
        stance_id,
        actor_model_id: model_id,
        ai_move_speed_run: run_speed,
        ai_move_speed_slow: run_speed,
        ai_move_speed_sprint: run_speed,
        ai_move_speed_walk: run_speed,
        height_collider: 0.0,
        height_pivot: 0.0,
        normal_speed: run_speed,
        max_speed: run_speed,
        size: [0.0; 3],
        model_offset: [0.0; 3],
        view_offset: [0.0; 3],
        use_capsule: true,
    };
    data.systems.ai.ai.actor_models.insert(
        model_id,
        Arc::new(ActorModel {
            id: model_id,
            radius,
            height: 2.0,
            movement_id: 0,
            underwater_creature: false,
            stances: vec![
                (GameStanceType::COMBAT, mk_stance(GameStanceType::COMBAT)),
                (GameStanceType::RELAXED, mk_stance(GameStanceType::RELAXED)),
            ],
        }),
    );
    data.systems.skills.model_radii.insert(model_id, radius);
}

/// Regression: a non-aggressive `BigMonsterRoaming` boss (e.g. Farkrag 8123) that settles into
/// `Idle` after `ReturnState` must still transition directly into `BigMonsterAttack` when it
/// takes damage (`on_aggro_target_changed`) or already holds engaged aggro on `idle_tick`.
#[tokio::test]
async fn idle_aggro_transitions_big_monster_to_combat_after_return() {
    let mut data = GameData::empty();
    hostile_factions(&mut data);
    data.systems.npcs.npc.templates.insert(
        8123,
        NpcTemplate {
            id: 8123,
            npc_grade_id: 4,
            ai_file_id: 20,
            aggression: false,
            base_skill_id: 2,
            faction_id: 115,
            scale: 2.0,
            return_distance: 50.0,
            absolute_return_distance: 100.0,
            ..Default::default()
        },
    );
    let server = Arc::new(test_server_with(data));
    server.set_self();
    crate::systems::skills::bind(&server);
    crate::systems::npcs::install_hooks(&server);
    crate::systems::ai::hooks::install(&server);

    let mut boss_npc = Npc::new(8123);
    boss_npc.unit.hp = 50_000;
    boss_npc.unit.max_hp = 50_000;
    boss_npc.unit.faction_id = 115;
    boss_npc.unit.transform.set_xyz(100.0, 100.0, 100.0);
    let boss = Entity::new(0x6001, boss_npc);
    let world = server.world.world(0).unwrap();
    world.spawn(&boss, &server.view_ctx());

    let client = TestClient::new(&server, 1, 1);
    let mut ch = test_character(1, "FarkragPuller", 108.0, 100.0);
    ch.unit.faction_id = 101;
    ch.unit.max_hp = 5000;
    ch.unit.hp = 5000;
    ch.unit.transform.set_xyz(108.0, 100.0, 100.0);
    let player = spawn_player(&server, &client, ch, 0x6002);

    let boss_obj = WorldObject::from(&boss);
    let player_obj = WorldObject::from(&player);

    // Part 1: damage event while in Idle transitions straight to BigMonsterAttack.
    let mut ai = NpcAi::new(AiKind::BigMonsterRoaming, &boss);
    {
        let mut c = AiCtx {
            server: &server,
            npc: boss.clone(),
            obj: boss_obj.clone(),
            ai: &mut ai,
        };
        c.go_to_idle();
        assert_eq!(c.ai.current_behavior(), Some(BehaviorKind::Idle));
        crate::systems::skills::combat::add_damage_aggro(&server, &boss_obj, &player_obj, 500, 500);
        c.on_aggro_target_changed();
        assert_eq!(
            c.ai.current_behavior(),
            Some(BehaviorKind::BigMonsterAttack)
        );
    }

    // Part 2: engaged aggro already present when Idle ticks also enters BigMonsterAttack instead
    // of falling back to passive Roaming.
    {
        let mut c = AiCtx {
            server: &server,
            npc: boss.clone(),
            obj: boss_obj.clone(),
            ai: &mut ai,
        };
        c.go_to_idle();
        c.st(BehaviorKind::Idle).last_tick = None;
        c.tick(100, true);
        assert_eq!(
            c.ai.current_behavior(),
            Some(BehaviorKind::BigMonsterAttack)
        );
    }
}

/// Regression: self-target directional cone skills (such as Farkrag's 120° Tremor 14669/14564)
/// must turn the NPC toward its target before casting so players circling behind it are hit.
#[tokio::test]
async fn directional_self_target_cone_turns_toward_target_and_hits() {
    let mut data = GameData::empty();
    hostile_factions(&mut data);
    let mut dmg = crate::systems::skills::tests::damage_effect(1565, 1000);
    dmg.damage_type = DamageType::Magic as i32;
    data.systems.skills.add_effect(
        EffectKind::DamageEffect,
        EffectTemplate::Damage(Box::new(dmg)),
        11023,
    );
    let tremor = SkillTemplate {
        id: 14669,
        target_type: SkillTargetType::SelfTarget as i32,
        target_selection: SkillTargetSelection::Source as i32,
        target_relation: SkillTargetRelation::Hostile as i32,
        target_area_radius: 13,
        target_area_angle: 120,
        target_area_count: 30,
        max_range: 10,
        target_alive: true,
        damage_type_id: DamageType::Magic as u32,
        effects: vec![fixed_skill_effect(11023, 1565)],
        ..Default::default()
    };
    data.systems.skills.add_skill(tremor.clone());

    let server = Arc::new(test_server_with(data));
    server.set_self();
    crate::systems::skills::bind(&server);

    // Boss faces +Y (rot_z = 0); player stands directly BEHIND the boss at -Y.
    let mut boss_npc = Npc::new(8123);
    boss_npc.unit.hp = 50_000;
    boss_npc.unit.max_hp = 50_000;
    boss_npc.unit.faction_id = 115;
    boss_npc.unit.transform.set_xyz(100.0, 100.0, 100.0);
    boss_npc.unit.transform.rot_z = 0.0;
    let boss = Entity::new(0x6010, boss_npc);
    let world = server.world.world(0).unwrap();
    world.spawn(&boss, &server.view_ctx());

    let client = TestClient::new(&server, 2, 2);
    let mut ch = test_character(2, "BehindBoss", 100.0, 94.0);
    ch.unit.faction_id = 101;
    ch.unit.max_hp = 5000;
    ch.unit.hp = 5000;
    ch.unit.transform.set_xyz(100.0, 94.0, 100.0);
    let player = spawn_player(&server, &client, ch, 0x6011);
    let player_obj = WorldObject::from(&player);

    let mut ai = NpcAi::new(AiKind::BigMonsterRoaming, &boss);
    let mut ctx = AiCtx {
        server: &server,
        npc: boss.clone(),
        obj: WorldObject::from(&boss),
        ai: &mut ai,
    };
    let skill = SkillRun::new(Arc::new(tremor), 1);
    assert_eq!(
        use_skill(
            &mut ctx,
            BehaviorKind::BigMonsterAttack,
            skill,
            Some(&player_obj),
            0.0,
        ),
        skill_result::SUCCESS
    );
    // Boss turned ~180 degrees to face -Y and landed the 120° cone hit on the player.
    assert!(
        boss.data().unit.transform.rot_z.abs() > 2.5,
        "boss should have turned toward the player behind it, got rot_z={}",
        boss.data().unit.transform.rot_z
    );
    assert!(
        player.data().unit.hp < 5000,
        "120-degree Tremor cone must damage the player after turning"
    );
}

/// Regression: `PosTarget` skills with `target_selection = Target` (e.g. Hound of Kyrios Hand
/// Cannon 15230, Morpheus Missile Rain 20591, Kraken 13853) must aim at the target's world
/// position instead of the boss's feet.
#[tokio::test]
async fn pos_target_skill_aims_at_target_world_position() {
    let mut data = GameData::empty();
    hostile_factions(&mut data);
    let mut dmg = crate::systems::skills::tests::damage_effect(4001, 750);
    dmg.damage_type = DamageType::Magic as i32;
    data.systems.skills.add_effect(
        EffectKind::DamageEffect,
        EffectTemplate::Damage(Box::new(dmg)),
        4001,
    );
    let cannon = SkillTemplate {
        id: 15230,
        target_type: SkillTargetType::Pos as i32,
        target_selection: SkillTargetSelection::Target as i32,
        target_relation: SkillTargetRelation::Hostile as i32,
        min_range: 5,
        max_range: 100,
        target_area_radius: 4,
        target_area_count: 10,
        target_alive: true,
        damage_type_id: DamageType::Magic as u32,
        effects: vec![fixed_skill_effect(4001, 4001)],
        ..Default::default()
    };
    data.systems.skills.add_skill(cannon.clone());

    let server = Arc::new(test_server_with(data));
    server.set_self();
    crate::systems::skills::bind(&server);

    let mut boss_npc = Npc::new(8850);
    boss_npc.unit.hp = 50_000;
    boss_npc.unit.max_hp = 50_000;
    boss_npc.unit.faction_id = 115;
    boss_npc.unit.transform.set_xyz(100.0, 100.0, 100.0);
    let boss = Entity::new(0x6020, boss_npc);
    let world = server.world.world(0).unwrap();
    world.spawn(&boss, &server.view_ctx());

    let client = TestClient::new(&server, 3, 3);
    let mut ch = test_character(3, "RangedTarget", 125.0, 100.0);
    ch.unit.faction_id = 101;
    ch.unit.max_hp = 5000;
    ch.unit.hp = 5000;
    ch.unit.transform.set_xyz(125.0, 100.0, 100.0);
    let player = spawn_player(&server, &client, ch, 0x6021);
    let player_obj = WorldObject::from(&player);

    // Clear current_target so skill_use's own SkillCastTarget::Position coordinates are exercised.
    boss.data().unit.current_target = 0;

    let mut ai = NpcAi::new(AiKind::BigMonsterRoaming, &boss);
    let mut ctx = AiCtx {
        server: &server,
        npc: boss.clone(),
        obj: WorldObject::from(&boss),
        ai: &mut ai,
    };
    let skill = SkillRun::new(Arc::new(cannon), 1);
    assert_eq!(
        use_skill(
            &mut ctx,
            BehaviorKind::BigMonsterAttack,
            skill,
            Some(&player_obj),
            0.0,
        ),
        skill_result::SUCCESS
    );
    assert_eq!(
        player.data().unit.hp,
        4250,
        "PosTarget skill with min_range=5, radius=4 at 25m must hit the player at (125,100)"
    );
}

/// Regression: a boss whose base attack is a `SelfTarget` skill with `min_range > 0` (Kraken 7607:
/// `base_skill_id = 13852`, `min_range = 10`, `max_range = 60`, `attack_start_range_scale = 10`)
/// must stop outside `min_range` instead of stepping inside 10 m into permanent `TOO_CLOSE_RANGE`.
#[tokio::test]
async fn min_range_base_skill_stops_chase_outside_dead_zone() {
    let mut data = GameData::empty();
    hostile_factions(&mut data);
    runner_model(&mut data, 9001, 1.0, 7.0);
    let base_skill = SkillTemplate {
        id: 13852,
        target_type: SkillTargetType::SelfTarget as i32,
        target_selection: SkillTargetSelection::Source as i32,
        min_range: 10,
        max_range: 60,
        weapon_slot_for_range_id: -1,
        ..Default::default()
    };
    data.systems.skills.add_skill(base_skill);
    data.systems.npcs.npc.templates.insert(
        7607,
        NpcTemplate {
            id: 7607,
            npc_grade_id: 3,
            ai_file_id: 20,
            base_skill_id: 13852,
            attack_start_range_scale: 10.0,
            use_range_mod: true,
            faction_id: 115,
            model_id: 9001,
            scale: 1.0,
            return_distance: 800.0,
            absolute_return_distance: 800.0,
            ..Default::default()
        },
    );

    let server = Arc::new(test_server_with(data));
    server.set_self();
    crate::systems::skills::bind(&server);
    crate::systems::npcs::install_hooks(&server);

    let mut boss_npc = Npc::new(7607);
    boss_npc.unit.hp = 50_000;
    boss_npc.unit.max_hp = 50_000;
    boss_npc.unit.model_id = 9001;
    boss_npc.unit.scale = 1.0;
    boss_npc.unit.faction_id = 115;
    boss_npc.unit.transform.set_xyz(100.0, 100.0, 100.0);
    let boss = Entity::new(0x6030, boss_npc);
    let world = server.world.world(0).unwrap();
    world.spawn(&boss, &server.view_ctx());

    let client = TestClient::new(&server, 4, 4);
    let mut ch = test_character(4, "KrakenTarget", 116.0, 100.0);
    ch.unit.faction_id = 101;
    ch.unit.transform.set_xyz(116.0, 100.0, 100.0);
    let player = spawn_player(&server, &client, ch, 0x6031);
    let boss_obj = WorldObject::from(&boss);
    let player_obj = WorldObject::from(&player);

    let mut ai = NpcAi::new(AiKind::BigMonsterRoaming, &boss);
    let mut ctx = AiCtx {
        server: &server,
        npc: boss.clone(),
        obj: boss_obj.clone(),
        ai: &mut ai,
    };
    ctx.go_to_combat();
    assert_eq!(
        ctx.st(BehaviorKind::BigMonsterAttack).min_weapon_range,
        10.0
    );

    for _ in 0..30 {
        move_in_range(
            &mut ctx,
            BehaviorKind::BigMonsterAttack,
            Some(&player_obj),
            100,
        );
    }
    let final_dist = super::npc::distance_to(&server, &boss_obj, &player_obj, false);
    assert!(
        (10.0..=14.0).contains(&final_dist),
        "boss must stop cleanly outside min_range=10 without overshooting into dead zone, got {final_dist:.2}"
    );
}

/// Regression: `AlmightyNpc` bosses with `dice = 0` (`timeRange`-gated) `aiSkillLists` (Stena 14169,
/// Jola 12649, Carmila 12976, etc.) must pick uniformly across ready lists instead of pinning to
/// index 0, skip lists whose skills are on cooldown, and fall back to `base_skill_id` when none
/// are ready.
#[tokio::test]
async fn almighty_zero_dice_lists_rotate_and_fall_back_to_base_skill() {
    let mut data = GameData::empty();
    for id in [24000, 24002, 24005, 24006] {
        data.systems.skills.add_skill(SkillTemplate {
            id,
            max_range: 50,
            ..Default::default()
        });
    }
    data.systems.npcs.npc.templates.insert(
        14169,
        NpcTemplate {
            id: 14169,
            ai_file_id: 27,
            base_skill_id: 24000,
            base_skill_delay: 2.0,
            ..Default::default()
        },
    );
    let server = Arc::new(test_server_with(data));
    server.set_self();
    crate::systems::skills::bind(&server);

    let mut boss_npc = Npc::new(14169);
    boss_npc.unit.hp = 50_000;
    boss_npc.unit.max_hp = 50_000;
    boss_npc.unit.transform.set_xyz(100.0, 100.0, 100.0);
    let boss = Entity::new(0x6040, boss_npc);
    let world = server.world.world(0).unwrap();
    world.spawn(&boss, &server.view_ctx());

    let client = TestClient::new(&server, 5, 5);
    let mut ch = test_character(5, "StenaTarget", 110.0, 100.0);
    ch.unit.transform.set_xyz(110.0, 100.0, 100.0);
    let player = spawn_player(&server, &client, ch, 0x6041);
    boss.data().unit.current_target = player.obj_id;

    let mk_list = |skill_id: u32, tstart: f32| AiSkillList {
        dice: 0,
        time_range_start: tstart,
        time_range_end: 0.0,
        skill_lists: vec![SkillList {
            dice: 0,
            skills: vec![AiSkill {
                skill_id,
                strafe: false,
                delay: 1.0,
            }],
            ..Default::default()
        }],
        ..Default::default()
    };
    let lists = vec![
        mk_list(24005, 5.0),
        mk_list(24002, 10.0),
        mk_list(24006, 20.0),
    ];
    let params = AiParams::empty(AiParamType::AlmightyNpc);

    let mut ai = NpcAi::new(AiKind::AlmightyNpc, &boss);
    let mut ctx = AiCtx {
        server: &server,
        npc: boss.clone(),
        obj: WorldObject::from(&boss),
        ai: &mut ai,
    };
    let k = BehaviorKind::AlmightyAttack;
    // Combat started 30 s ago so all three timeRange lists are eligible.
    ctx.st(k).combat_start_time = now_ms() - 30_000;

    // 1. All-zero dice must select across all three lists, not pin to index 0 (24005).
    let mut seen = BTreeSet::new();
    for _ in 0..40 {
        ctx.st(k).skill_queue.clear();
        assert!(refresh_skill_queue(&mut ctx, k, &lists, &params));
        seen.insert(ctx.st(k).skill_queue.pop_front().unwrap().skill_id);
    }
    assert!(
        seen.contains(&24002) && seen.contains(&24006),
        "all-zero dice lists must rotate across later entries, only saw {seen:?}"
    );

    // 2. When 24005 and 24002 are on cooldown, refresh picks 24006 instead of returning empty.
    let now = now_ms();
    {
        let mut b = boss.data();
        b.unit.cooldowns.add_cooldown(24005, 12_000, now);
        b.unit.cooldowns.add_cooldown(24002, 15_000, now);
    }
    ctx.st(k).skill_queue.clear();
    assert!(refresh_skill_queue(&mut ctx, k, &lists, &params));
    assert_eq!(ctx.st(k).skill_queue.pop_front().unwrap().skill_id, 24006);

    // 3. When all three list skills are on cooldown, refresh falls back to base_skill_id (24000).
    boss.data().unit.cooldowns.add_cooldown(24006, 18_000, now);
    ctx.st(k).skill_queue.clear();
    assert!(refresh_skill_queue(&mut ctx, k, &lists, &params));
    assert_eq!(ctx.st(k).skill_queue.pop_front().unwrap().skill_id, 24000);
}

/// Regression: `phase_dragon_fly_path` (Red Dragon 12411 phase 1) must stay in `AlmightyAttack`
/// when no flight path is loaded instead of jumping into `FollowPath` and stalling forever.
#[tokio::test]
async fn dragon_fly_path_pipe_stays_in_combat_without_loaded_path() {
    let server = Arc::new(test_server_with(GameData::empty()));
    server.set_self();
    crate::systems::skills::bind(&server);

    let mut boss_npc = Npc::new(12411);
    boss_npc.unit.hp = 50_000;
    boss_npc.unit.max_hp = 50_000;
    boss_npc.unit.transform.set_xyz(100.0, 100.0, 100.0);
    let boss = Entity::new(0x6050, boss_npc);
    let world = server.world.world(0).unwrap();
    world.spawn(&boss, &server.view_ctx());

    let mut ai = NpcAi::new(AiKind::AlmightyNpc, &boss);
    let mut ctx = AiCtx {
        server: &server,
        npc: boss.clone(),
        obj: WorldObject::from(&boss),
        ai: &mut ai,
    };
    ctx.go_to_combat();
    let k = BehaviorKind::AlmightyAttack;
    ctx.st(k).pipe_name = "phase_dragon_fly_path".into();
    check_pipe_name(&mut ctx, k);
    assert_eq!(
        ctx.ai.current_behavior(),
        Some(BehaviorKind::AlmightyAttack),
        "without a loaded flight path, phase_dragon_fly_path must remain in AlmightyAttack"
    );
}

/// Real-data regression over `compact.sqlite3` + `game_pak` verifying Farkrag (8123, post-return
/// re-aggro and circling Tremor), Kraken (7607), and Red Dragon (12411) all deal damage.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs AAEMU_APP_DIR and AAEMU_GAME_PAK"]
async fn real_data_world_bosses_deal_damage() {
    use std::path::Path;
    use std::time::Duration;

    use crate::config::{AppConfig, ServerProfile};
    use crate::systems::skills::geometry::{self, Target};
    use crate::test_support::test_server_with_world_config;

    let Ok(app_dir) = std::env::var("AAEMU_APP_DIR") else {
        return;
    };
    let Ok(pak) = std::env::var("AAEMU_GAME_PAK") else {
        return;
    };
    let app_path = Path::new(&app_dir);
    let sources = vec![pak];
    let data = GameData::load(app_path, &sources, "en_us", ServerProfile::EuAuroria)
        .expect("GameData::load");
    let main_tpl = data
        .worlds
        .get_world_template_by_name("main_world")
        .expect("main_world")
        .clone();
    let mut cfg = AppConfig::default();
    cfg.app_path = app_path.to_path_buf();
    cfg.client_data.sources = sources;
    cfg.heightmaps_enable = true;
    cfg.world.geo_data_mode = true;
    cfg.world.god_mode = false;
    cfg.physics.enable = true;
    cfg.physics.geometry = crate::systems::ai::collision::config::GeometryLevel::Full;
    cfg.physics.load_on_query = true;

    let server = Arc::new(test_server_with_world_config(data, main_tpl.clone(), cfg));
    server.set_self();
    let world = server.world.create_world_instance(Arc::new(main_tpl), 0);
    crate::systems::skills::bind(&server);
    crate::systems::npcs::install_hooks(&server);
    crate::systems::ai::hooks::install(&server);
    crate::systems::npcs::heightmap::start(&server)
        .await
        .expect("heightmap");
    crate::systems::ai::geodata::start(&server);

    let (bx, by, bz) = (9925.43f32, 14853.118f32, 254.23825f32);

    for (idx, &(tid, label, do_return, circle)) in [
        (8123u32, "Farkrag post-return", true, false),
        (8123, "Farkrag circling", false, true),
        (7607, "Kraken", false, false),
        (12411, "Red Dragon", false, false),
    ]
    .iter()
    .enumerate()
    {
        let boss = crate::systems::npcs::npc::manager::create(
            &server,
            server.ids.object.get_next_id().unwrap(),
            tid,
        )
        .expect("create boss");
        {
            let mut d = boss.data();
            d.unit.transform.set_xyz(bx, by, bz);
            d.unit.transform.zone_id = 129;
            d.spawner_z = Some(bz);
        }
        world.spawn(&boss, &server.view_ctx());
        crate::systems::ai::hooks::spawn_positioned(&server, &boss);
        let boss_obj = WorldObject::from(&boss);
        let ms = geometry::model_size(&server, &Target::Obj(boss_obj.clone()));
        let dist = if circle { 1.5 } else { 15.0 };
        let px = bx + ms + dist;
        let py = by;
        let pz = crate::systems::ai::collision::ground_height(&server, 0, px, py, bz).unwrap_or(bz);
        let pid = 100 + idx as u32;
        let client = TestClient::new(&server, pid, pid);
        let mut ch = test_character(pid, &format!("WbReg{pid}"), px, py);
        ch.unit.level = 50;
        ch.unit.faction_id = 103;
        ch.unit.transform.set_xyz(px, py, pz);
        ch.unit.transform.zone_id = 129;
        let player = spawn_player(&server, &client, ch, 0x99_0000 + pid);
        let player_obj = WorldObject::from(&player);
        {
            let mut p = player.data();
            p.unit.max_hp = 50_000;
            p.unit.hp = 50_000;
        }
        for _ in 0..5 {
            crate::systems::ai::manager::run_now(&server, boss.obj_id, |c| c.tick(100, true));
            tokio::time::sleep(Duration::from_millis(110)).await;
        }
        if do_return {
            crate::systems::skills::combat::add_damage_aggro(
                &server,
                &boss_obj,
                &player_obj,
                100,
                100,
            );
            crate::systems::ai::hooks::on_damage_received(&server, &boss);
            for _ in 0..3 {
                crate::systems::ai::manager::run_now(&server, boss.obj_id, |c| c.tick(100, true));
            }
            crate::systems::ai::manager::run_now(&server, boss.obj_id, |c| c.go_to_return());
            for _ in 0..6 {
                crate::systems::ai::manager::run_now(&server, boss.obj_id, |c| c.tick(100, true));
            }
        }
        crate::systems::skills::combat::add_damage_aggro(&server, &boss_obj, &player_obj, 500, 500);
        {
            let mut b = boss.data();
            b.unit.is_in_battle = true;
            b.unit.last_combat_activity_ms = now_ms();
        }
        crate::systems::ai::hooks::on_damage_received(&server, &boss);

        let mut total_dmg = 0i32;
        for step in 0..100usize {
            if circle {
                let bp = boss.data().unit.transform;
                let ang = (step as f32) * 0.25;
                let nx = bp.x + (ms + 1.5) * ang.cos();
                let ny = bp.y + (ms + 1.5) * ang.sin();
                let nz = crate::systems::ai::collision::ground_height(&server, 0, nx, ny, bp.z)
                    .unwrap_or(bp.z);
                player.data().unit.transform.set_xyz(nx, ny, nz);
            }
            crate::systems::ai::manager::run_now(&server, boss.obj_id, |c| c.tick(100, true));
            tokio::time::sleep(Duration::from_millis(90)).await;
            let cur = player.data().unit.hp;
            if cur < 50_000 {
                total_dmg += 50_000 - cur;
                player.data().unit.hp = 50_000;
            }
        }
        assert!(
            total_dmg > 0,
            "[{tid} {label}] expected world boss to deal damage, got 0"
        );
        for n in world.all_npcs() {
            crate::systems::npcs::npc::manager::delete(&server, &world, &n);
        }
        world.delete(&player);
    }
}
