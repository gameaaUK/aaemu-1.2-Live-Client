//! War bosses: NPCs spawned when a land zone group enters WAR, despawned when it leaves.
//!
//! Hooked at every `SendSwitchZoneState` (`zone_conflict`): on a transition *into* WAR the
//! configured boss is created and put into world 0 (height snapped like the spawn command
//! does), and on the transition *out* of WAR (Peace, or the war-without-peace fallback that
//! returns to Conflict) the same object is deleted. Land zone groups only: sea groups are not
//! in the table. Spawn point = the zone group anchor from `zone_groups`.
//!
//! The boss is spawned without a spawner, so a death already removes it; the despawn path then
//! finds nothing and only clears the bookkeeping.

use std::collections::HashMap;
use std::sync::Mutex;

use crate::data::world_data::conflict_type;
use crate::server::GameServer;
use crate::systems::social::zone_conflict::SwitchZoneState;

/// `(zone group id, npc template id, spawn x, y)`. Bandit Lulu (npc 14959, level 50, scale 7,
/// faction 115 — hostile to both nations in `system_faction_relations`) spawns when Halcyona
/// (land group 22) enters war and despawns at peace. Spawn point: Selmo's position.
pub const BOSS_ZONES: &[(u16, u32, f32, f32)] = &[(22, 14959, 9597.08, 10349.7)];

/// Instance scale applied to the spawned boss; 7.0 keeps Bandit Lulu's authored size.
pub const BOSS_SCALE: f32 = 7.0;

/// Runtime bookkeeping: zone group -> the live boss's object id.
#[derive(Debug)]
pub struct WarBosses {
    boss_of: std::sync::Mutex<HashMap<u16, u32>>,
    pub(crate) zones: &'static [(u16, u32, f32, f32)],
}

/// The runtime instance reads the `BOSS_ZONES` table — `#[derive(Default)]` would bind an
/// empty slice, which silently disabled the hook in the server while tests (using
/// `with_zones`) still passed.
impl Default for WarBosses {
    fn default() -> Self {
        Self {
            boss_of: std::sync::Mutex::new(HashMap::new()),
            zones: BOSS_ZONES,
        }
    }
}

impl WarBosses {
    pub fn with_zones(zones: &'static [(u16, u32, f32, f32)]) -> Self {
        Self { boss_of: std::sync::Mutex::new(HashMap::new()), zones }
    }

    /// One state switch (called after the broadcast, outside the conflict lock).
    pub fn on_switch(&self, server: &GameServer, s: &SwitchZoneState) {
        let Some(&(group, npc_id, x, y)) = self.zones.iter().find(|(g, _, _, _)| *g == s.zone_group_id)
        else {
            return;
        };
        let mut boss_of = self.boss_of.lock().expect("war bosses poisoned");
        if s.state == conflict_type::WAR && s.prev_state != conflict_type::WAR {
            if boss_of.contains_key(&group) {
                return;
            }
            if self.spawn(server, group, npc_id, x, y, &mut boss_of) {
                let obj = boss_of.get(&group).copied().unwrap_or(0);
                tracing::info!(
                    "war boss: npc {npc_id} obj {obj} spawned at ({x}, {y}) for zone group {group} (entered war)"
                );
            }
        } else if s.prev_state == conflict_type::WAR && s.state != conflict_type::WAR {
            if let Some(obj) = boss_of.remove(&group) {
                let Some(world) = server.world.world(0) else {
                    return;
                };
                if let Some(npc) = world.npc(obj) {
                    crate::systems::npcs::npc::manager::delete(server, &world, &npc);
                    tracing::info!("war boss: object {obj} despawned (zone group {group} left war)");
                }
            }
        }
    }

    /// A zone that was already at WAR at load (`start`): spawn it then.
    pub fn on_load(&self, server: &GameServer, s: &SwitchZoneState) {
        if s.state == conflict_type::WAR {
            self.on_switch(
                server,
                &SwitchZoneState {
                    zone_group_id: s.zone_group_id,
                    prev_state: conflict_type::TENSION,
                    state: s.state,
                    next_state_time: s.next_state_time,
                    timer_ms: s.timer_ms,
                },
            );
        }
    }

    fn spawn(
        &self,
        server: &GameServer,
        group: u16,
        npc_id: u32,
        x: f32,
        y: f32,
        boss_of: &mut HashMap<u16, u32>,
    ) -> bool {
        let Some(world) = server.world.world(0) else {
            tracing::warn!("war boss: no world 0 for zone group {group}");
            return false;
        };
        let Some(npc) = crate::systems::npcs::npc::manager::create(server, 0, npc_id) else {
            tracing::warn!("war boss: npc template {npc_id} does not exist");
            return false;
        };
        {
            let mut n = npc.data();
            n.unit.transform.instance_id = 0;
            n.unit.transform
                .set_xyz(x, y, crate::systems::npcs::heightmap::get_height(server, world.zone_id_at(x, y), x, y, 100.0));
        }
        let changes = world.spawn(&npc, &server.view_ctx());
        crate::world::session::handle_zone_changes(server, changes);
        boss_of.insert(group, npc.obj_id);
        true
    }

    /// The live boss of a zone group, if any (`GetConflicts`-style read for tests and tools).
    pub fn boss_of(&self, zone_group_id: u16) -> Option<u32> {
        self.boss_of.lock().expect("war bosses poisoned").get(&zone_group_id).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::GameData;
    use crate::systems::npcs::npc::data::NpcTemplate;
    use crate::systems::services::commands::scripts::harness;

    const BOSS: u32 = 14959;

    fn data() -> GameData {
        let mut d = GameData::empty();
        d.systems.npcs.npc.templates.insert(
            BOSS,
            NpcTemplate {
                id: BOSS,
                name: "Arkanis the Destroyer".into(),
                level: 50,
                model_id: 1,
                scale: 1.0,
                ..NpcTemplate::default()
            },
        );
        d
    }

    fn switch(group: u16, prev: u8, now: u8) -> SwitchZoneState {
        SwitchZoneState {
            zone_group_id: group,
            state: now,
            prev_state: prev,
            next_state_time: 0,
            timer_ms: None,
        }
    }

    #[tokio::test]
    async fn entering_war_spawns_the_boss_and_peace_removes_it() {
        let server = harness::server_with(data());
        let wb = WarBosses::with_zones(&[(22, BOSS, 0.0, 0.0)]);
        wb.on_switch(&server, &switch(22, conflict_type::CONFLICT, conflict_type::WAR));
        let obj = wb.boss_of(22).expect("the boss is recorded for the war zone");
        let world = server.world.world(0).expect("instance 0");
        assert!(world.npc(obj).is_some(), "the boss is in the world");
        wb.on_switch(&server, &switch(22, conflict_type::WAR, conflict_type::PEACE));
        assert!(wb.boss_of(22).is_none());
        assert!(world.npc(obj).is_none(), "the boss is gone with the war");
    }

    #[tokio::test]
    async fn the_war_without_peace_fallback_also_removes_the_boss() {
        let server = harness::server_with(data());
        let wb = WarBosses::with_zones(&[(22, BOSS, 0.0, 0.0)]);
        wb.on_switch(&server, &switch(22, conflict_type::CONFLICT, conflict_type::WAR));
        let obj = wb.boss_of(22).expect("boss recorded");
        let world = server.world.world(0).expect("instance 0");
        wb.on_switch(&server, &switch(22, conflict_type::WAR, conflict_type::CONFLICT));
        assert!(wb.boss_of(22).is_none());
        assert!(world.npc(obj).is_none());
    }

    #[tokio::test]
    async fn sea_groups_and_groups_without_a_rule_are_left_alone() {
        let server = harness::server_with(data());
        let wb = WarBosses::with_zones(&[(22, BOSS, 0.0, 0.0)]);
        wb.on_switch(&server, &switch(39, conflict_type::TENSION, conflict_type::WAR));
        assert!(wb.boss_of(39).is_none(), "the Halcyona Gulf is a sea group");
        wb.on_switch(&server, &switch(22, conflict_type::CRISIS, conflict_type::CONFLICT));
        assert!(wb.boss_of(22).is_none(), "conflict alone does not spawn");
    }

    #[tokio::test]
    async fn a_zone_already_at_war_at_load_spawns_its_boss() {
        let server = harness::server_with(data());
        let wb = WarBosses::with_zones(&[(22, BOSS, 0.0, 0.0)]);
        wb.on_load(&server, &switch(22, conflict_type::WAR, conflict_type::WAR));
        assert!(wb.boss_of(22).is_some());
    }
}
