//! `World.NoInstanceDrowning`: drowning damage is disabled in instance worlds only.
//! Drives the real `active_region_tick` -> `breath_tick` path: an under-water player with
//! zero breath takes the 10% max-hp drowning damage + `SCEnvDamagePacket` on open water
//! and in instances with the flag off (parity), and takes none in instances with the flag
//! on; the drain path (breath 1000 -> 0) keeps running either way.

use std::sync::Arc;

use crate::data::GameData;
use crate::data::world_templates::WorldTemplate;
use crate::opcodes::sc;
use crate::test_support::{spawn_player, test_character, test_server_with_world_config, TestClient};
use crate::world::PlayerRef;

const MAX_HP: i32 = 1000;
const PLAYER_OBJ: u32 = 0x100;

/// The breath state of a spawned, fully healed player.
fn diver(server: &Arc<crate::server::GameServer>, client: &TestClient) -> PlayerRef {
    let mut c = test_character(1, "Diver", 500.0, 500.0);
    c.unit.hp = MAX_HP;
    c.unit.max_hp = MAX_HP;
    c.unit.mp = c.unit.max_mp;
    spawn_player(server, client, c, PLAYER_OBJ)
}

fn instance_template() -> WorldTemplate {
    // template id 0 so `spawn_player`'s `world(0)` lookup finds it; the instance flag is
    // what the fix keys on, not the id.
    let mut t = WorldTemplate::synthetic(0, "instance_test_dungeon", 2, 2, crate::test_support::TEST_ZONE);
    t.xml_world.is_instance = 1;
    t
}

fn main_template() -> WorldTemplate {
    WorldTemplate::synthetic(0, "main_world", 2, 2, crate::test_support::TEST_ZONE)
}

fn server_for(world: WorldTemplate, no_instance_drowning: bool) -> Arc<crate::server::GameServer> {
    let config = crate::config::AppConfig {
        world: crate::config::WorldConfig {
            no_instance_drowning,
            ..Default::default()
        },
        ..Default::default()
    };
    let server = Arc::new(test_server_with_world_config(
        GameData::empty(),
        world.clone(),
        config,
    ));
    server.set_self();
    crate::systems::skills::bind(&server);
    // Instance worlds are created on demand in production; create the fixture's world 0 the
    // same way so `spawn_player` finds it.
    if world.xml_world.is_instance > 0 && server.world.world(0).is_none() {
        server.world.create_world_instance(std::sync::Arc::new(world), 0);
    }
    server
}

/// Under water with zero breath: `breath_tick` lands the drowning hit.
#[tokio::test]
async fn open_water_zero_breath_drowns_regardless_of_the_flag() {
    for flag in [false, true] {
        let server = server_for(main_template(), flag);
        let mut client = TestClient::new(&server, 1, 1001);
        let player = diver(&server, &client);
        {
            let mut c = player.data();
            c.unit.is_under_water = true;
            c.breath = 0;
        }
        crate::systems::skills::regen::active_region_tick(&server);
        let ops = client.drain_ops();
        assert!(
            ops.contains(&sc::SCEnvDamagePacket),
            "flag {flag}: open water must keep the drowning damage"
        );
        assert!(player.data().unit.hp < MAX_HP, "flag {flag}");
    }
}

/// Flag off (parity default): instances drown exactly like C#.
#[tokio::test]
async fn instance_zero_breath_drowns_with_the_flag_off() {
    let server = server_for(instance_template(), false);
    let mut client = TestClient::new(&server, 1, 1001);
    let player = diver(&server, &client);
    {
        let mut c = player.data();
        c.unit.is_under_water = true;
        c.breath = 0;
    }
    crate::systems::skills::regen::active_region_tick(&server);
    let ops = client.drain_ops();
    assert!(
        ops.contains(&sc::SCEnvDamagePacket),
        "flag off keeps the shipped behavior: {ops:x?}"
    );
    assert!(player.data().unit.hp < MAX_HP);
}

/// Flag on: the wading player survives at zero breath — no damage, no packet, breath pinned.
#[tokio::test]
async fn instance_zero_breath_survives_with_the_flag_on() {
    let server = server_for(instance_template(), true);
    let mut client = TestClient::new(&server, 1, 1001);
    let player = diver(&server, &client);
    {
        let mut c = player.data();
        c.unit.is_under_water = true;
        c.breath = 0;
    }
    crate::systems::skills::regen::active_region_tick(&server);
    let ops = client.drain_ops();
    assert!(
        !ops.contains(&sc::SCEnvDamagePacket),
        "NoInstanceDrowning must remove the drowning damage in instances: {ops:x?}"
    );
    assert_eq!(player.data().unit.hp, MAX_HP, "no HP was lost");
    assert_eq!(player.data().breath, 0, "the meter stays pinned at 0");
}

/// Flag on: the meter keeps draining to 0 (the pressure is still there), the gauge packet
/// is still sent.
#[tokio::test]
async fn instance_breath_still_drains_to_zero_with_the_flag_on() {
    let server = server_for(instance_template(), true);
    let mut client = TestClient::new(&server, 1, 1001);
    let player = diver(&server, &client);
    {
        let mut c = player.data();
        c.unit.is_under_water = true;
        c.breath = 1000;
    }
    crate::systems::skills::regen::active_region_tick(&server);
    let ops = client.drain_ops();
    assert!(ops.contains(&sc::SCSetBreathPacket), "gauge packet still sent");
    assert_eq!(player.data().breath, 0);
    assert_eq!(player.data().unit.hp, MAX_HP, "survives at 0");
    // a second tick at 0 stays harmless
    crate::systems::skills::regen::active_region_tick(&server);
    assert_eq!(player.data().unit.hp, MAX_HP);
}
