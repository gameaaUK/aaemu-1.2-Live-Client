//! Hadir Farm: Velarre, the poison puddles and tombstones, and the Rotten Flesh Golem.

// ---- keys

/// Hadir Farm's world template.
pub const WORLD: &str = "instance_hadir_farm";
/// Hadir Farm's zone.
pub const ZONE: u32 = 241;

// ---- tables

/// The Hadir command sets that play an encounter intro (65, 79..=81, 126).
pub(super) fn is_encounter_intro(cmd_set_id: u32) -> bool {
    matches!(cmd_set_id, 65 | 79..=81 | 126)
}

/// The Hadir scene routes authored at walk speed (`Rec._Speed="0.4"` in 10.x `editor/npc.xml`):
/// Belar (`58`, `65`), Hadir (`80`, `81`), and Armbros's walk (`321`). Walk at the actor's own
/// pace instead of the 1 m/s C# default.
pub(super) fn walks_scene_routes(cmd_set_id: u32) -> bool {
    matches!(cmd_set_id, 58 | 65 | 80 | 81 | 321)
}

/// The Hadir scene routes authored at run speed (`Rec._Speed="1"` in 10.x `editor/npc.xml`):
/// Golem intro zombies (`hadir_boss1_path1`, `hadir_boss1_path2`), the cauldron blood mage and
/// fleeing farmer (`hadir_bloodmage1`, `hadir_farmer1`), and Armbros's escape runs
/// (`AIPath_armbros_run1`, `AIPath_armbros_run2`).
pub(super) fn route_runs_with_flags(route: &str) -> Option<u8> {
    matches!(
        route,
        "hadir_boss1_path1"
            | "hadir_boss1_path2"
            | "hadir_bloodmage1"
            | "hadir_farmer1"
            | "AIPath_armbros_run1"
            | "AIPath_armbros_run2"
    )
    .then_some(4)
}

/// Keep incidental assistance near the pull.
pub(super) fn helps_only_near_the_pull(world: &str) -> bool {
    world == WORLD
}

/// The poison puddles and tombstones are anchored at the encounter's
/// summoned doodad. Timed phases can arrive without an explicit caster.
pub(super) fn is_hazard_clout(template_id: u32) -> bool {
    matches!(template_id, 3874 | 3956)
}

/// Rotten Flesh Golem's Slam buff (2659, client `FloatingSkillController` 5595): when the
/// buff ends on a player, land close-range victims clear of the boss's 4 m collision capsule.
pub(super) fn lands_slam_victim_clear_of_caster(buff_id: u32) -> bool {
    buff_id == 2659
}

/// The tombstone marks its victim, but Lady Velarre casts the follow-up
/// skill that owns the hostile souls.
pub(super) fn velarre_tombstone(buff_id: u32, caster_npc: impl FnOnce() -> Option<u32>) -> bool {
    buff_id == 2586 && caster_npc().is_some_and(|id| id == 9792)
}

/// Lady Velarre's tombstone soul summon (16442, fired by buff 2586 timeout via
/// `SpecialEffect::SkillUse`): runs concurrently without cancelling Velarre's active cast,
/// channel, or ongoing buffs, and still triggers while Velarre is stunned/CC'd.
pub(super) fn is_velarre_tombstone_summon(skill_id: u32) -> bool {
    skill_id == 16442
}

// ---- hooks

/// Hadir Farm's encounter hooks.
pub struct HadirFarm;

impl super::hooks::Encounter for HadirFarm {}
