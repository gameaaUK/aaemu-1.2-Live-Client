//! Timer-based war boss for Halcyona (zone group 22), replacing the conflict-state hook:
//! spawn npc 14959 (Bandit Lulu, client-known template) at Selmo's position every 335 min —
//! the full war cycle length — and despawn it 20 min after each spawn. Peace, Tension and
//! Conflict are skipped entirely: the timer ignores zone state.

use std::sync::{Arc, Weak};
use std::time::Duration;

use tokio::time;

use crate::server::GameServer;

/// The spawned npc (`npcs` row: Bandit Lulu, faction 115 hostile to both nations).
pub const BOSS: u32 = 14959;
/// Selmo's position (char 8), height snapped at spawn.
pub const X: f32 = 9597.08;
pub const Y: f32 = 10349.7;
/// One spawn every 335 min (`conflict_min 15 + war_min 80 + peace_min 240` for group 22).
pub const CYCLE: Duration = Duration::from_secs(335 * 60);
/// Each spawn lives 20 min.
pub const DESPAWN_AFTER: Duration = Duration::from_secs(20 * 60);

pub fn start(server: &Arc<GameServer>) {
    tracing::info!("WarBossTimerTask: Started");
    run_loop(Arc::downgrade(server), CYCLE, DESPAWN_AFTER);
}

fn run_loop(weak: Weak<GameServer>, cycle: Duration, despawn_after: Duration) {
    tokio::spawn(async move {
        loop {
            let Some(server) = weak.upgrade() else { break };
            let Some(obj) = spawn_once(&server) else {
                time::sleep(cycle).await;
                continue;
            };
            time::sleep(despawn_after).await;
            let Some(server) = weak.upgrade() else { break };
            despawn_once(&server, obj);
            time::sleep(cycle - despawn_after).await;
        }
    });
}

fn spawn_once(server: &GameServer) -> Option<u32> {
    let world = server.world.world(0)?;
    let npc = crate::systems::npcs::npc::manager::create(server, 0, BOSS)?;
    {
        let mut n = npc.data();
        n.unit.transform.instance_id = 0;
        n.unit.transform
            .set_xyz(X, Y, crate::systems::npcs::heightmap::get_height(server, world.zone_id_at(X, Y), X, Y, 100.0));
    }
    let changes = world.spawn(&npc, &server.view_ctx());
    crate::world::session::handle_zone_changes(server, changes);
    tracing::info!("war boss timer: npc {BOSS} obj {} spawned at ({X}, {Y})", npc.obj_id);
    Some(npc.obj_id)
}

fn despawn_once(server: &GameServer, obj: u32) -> bool {
    let Some(world) = server.world.world(0) else {
        return false;
    };
    if let Some(npc) = world.npc(obj) {
        crate::systems::npcs::npc::manager::delete(server, &world, &npc);
        tracing::info!("war boss timer: object {obj} despawned after {DESPAWN_AFTER:?}");
        return true;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::GameData;
    use crate::systems::npcs::npc::data::NpcTemplate;
    use crate::systems::services::commands::scripts::harness;

    fn data() -> GameData {
        let mut d = GameData::empty();
        d.systems.npcs.npc.templates.insert(
            BOSS,
            NpcTemplate {
                id: BOSS,
                name: "Bandit Lulu".into(),
                level: 50,
                model_id: 1,
                scale: 1.0,
                ..NpcTemplate::default()
            },
        );
        d
    }

    #[tokio::test]
    async fn cycle_and_despawn_windows_match_the_war_cycle() {
        assert_eq!(CYCLE, Duration::from_secs(335 * 60));
        assert_eq!(DESPAWN_AFTER, Duration::from_secs(20 * 60));
    }

    #[tokio::test]
    async fn timer_cycle_spawns_then_despawns() {
        let server = harness::server_with(data());
        let world = server.world.world(0).expect("instance 0");
        let obj = spawn_once(&server).expect("the boss spawns");
        assert!(world.npc(obj).is_some(), "the boss is in the world");
        assert!(despawn_once(&server, obj), "the boss despawns after the window");
        assert!(world.npc(obj).is_none());
    }
}
