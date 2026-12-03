//! Howling Abyss, Normal and Greater: the Medusa rooms under the walkways, Viboros, Calleil and
//! the floor spears.

// ---- keys

/// Howling Abyss (Normal)'s world template.
pub const WORLD: &str = "instance_howling_abyss";
/// Greater Howling Abyss' world template.
pub const GREATER_WORLD: &str = "instance_howling_abyss_2";
/// Howling Abyss (Normal)'s zone.
pub const ZONE: u32 = 265;
/// Greater Howling Abyss' zone.
pub const GREATER_ZONE: u32 = 280;

// ---- tables

use super::registry::PlotGround;

/// Howling Abyss NPCs whose rooms sit under a raised walkway: the Medusa packs, their
/// Guardians and the Knights on the ledges above them (Normal 265 and Greater 280). They only
/// notice, or answer a help call against, a unit on their own floor.
pub(super) fn howling_floor_bound(zone_id: u32, template_id: u32) -> bool {
    matches!(zone_id, 265 | 280)
        && matches!(
            template_id,
            11258 | 11264 | 11757 | 11759 | 12765 | 12784 | 12785
        )
}

/// The height difference (m) at which [`howling_floor_bound`] NPCs treat a unit as being on
/// another floor.
pub const HOWLING_FLOOR_GAP: f32 = 3.0;

/// The raised passages have another walkable floor only a few meters underneath.
pub(super) fn raised_floor_drop(zone_id: u32) -> Option<f32> {
    matches!(zone_id, 265 | 280).then_some(2.5)
}

/// Howling Abyss casts its final-room cue (cinemas 53 `id_265_01` and 133 `id_280_01`) on an
/// NPC. Play it for characters in the same room on this instance.
pub(super) fn broadcasts_room_cinema(cinema_id: u32) -> bool {
    matches!(cinema_id, 53 | 133)
}

/// The Howling Abyss hazard doodads: their clouts take a casting NPC as the trigger caster.
pub(super) fn is_hazard_clout(template_id: u32) -> bool {
    matches!(template_id, 5170 | 5383 | 5706 | 5708 | 6261 | 6273)
}

/// The floor spear windows. Their injuries last beyond the contact that applies them, and a
/// unit inside a spear window keeps its buff.
pub(super) fn clout_reapplies_contact(clout_id: u32) -> bool {
    matches!(clout_id, 1295 | 1334 | 1336)
}

/// The thrown traps: the Bomber keg (49) and the Triste family's secret weapons (64, 66). They
/// fly ballistically, and their offset turns with the thrower.
pub(super) fn is_thrown_trap(template_id: u32) -> bool {
    matches!(template_id, 49 | 64 | 66)
}

/// Godfrey's timed dialogue continuation would multiply across his audience, and the
/// final-room cinematic timer belongs to the invisible cue actor: these cues run once from the
/// caster.
pub(super) fn applies_to_source(skill_id: u32, effect_id: u32) -> bool {
    matches!(
        (skill_id, effect_id),
        (19342, 23729)
            | (19343, 23746)
            | (19372, 23742)
            | (19373, 23751)
            | (19377, 23825)
            | (21422, 29282)
            | (21423, 29284)
            | (21426, 29291)
            | (21428, 29294)
            | (21430, 29299)
            | (19442, 23953)
            | (21477, 29402)
    )
}

/// The floor spear's Injured trigger is authored with the victim as its
/// source. Use the trap that applied it so self-attack rules do not stop
/// the environmental damage. Kroloal Cradle's gate traps reuse spear 5516.
pub(super) fn floor_spear(buff_id: u32, caster_doodad: impl FnOnce() -> Option<u32>) -> bool {
    buff_id == 3999 && caster_doodad().is_some_and(|id| matches!(id, 5516 | 5706 | 5708))
}

/// These boss charge rows use value1 as travel time and no fixed displacement.
/// The selected victim supplies the endpoint for that data shape.
pub(super) fn dashes_to_victim(controller_id: u32) -> bool {
    matches!(controller_id, 6640 | 6683 | 7130 | 7149)
}

/// The zones whose ground probes stay within the walker drop, so a raised floor is not left
/// for the floor underneath.
pub(super) fn probes_raised_floors(zone_id: u32) -> bool {
    matches!(zone_id, 265 | 280)
}

/// Calleil's fireball (18976, 21131): the falling fireball's marker events (4023, 5919) and
/// its impact events.
pub(super) fn plot_ground(skill_id: u32, event_id: u32) -> Option<PlotGround> {
    if matches!(event_id, 4023 | 5919) && matches!(skill_id, 18976 | 21131) {
        Some(PlotGround::CalleilFireball)
    } else if matches!((skill_id, event_id), (18976, 4024) | (21131, 5920)) {
        Some(PlotGround::CalleilImpact)
    } else {
        None
    }
}

/// A hatchling inherits the encounter target before it reaches its idle
/// self-despawn skill. The egg vanishes immediately after this effect.
/// Calleil's lightning elementals (21116-21118, 20106-20108) have the same idle
/// KillNpcWithoutCorpse skill (21114, 20111). Their summon is cast by the boss itself.
///
/// The boss (Viboros, Calleil) whose aggro target a summoned template takes.
pub(super) fn summon_boss(sub_type: u32) -> Option<u32> {
    match sub_type {
        11273 => Some(11265),
        12959 => Some(12762),
        12384 => Some(11201),
        12912 => Some(12759),
        _ => None,
    }
}

/// Calleil's listed adds must join his fight even on rows with inheritance disabled.
pub(super) fn forces_spawner_aggro(caster_template: u32, spawner_id: u32) -> bool {
    match caster_template {
        11201 => matches!(spawner_id, 102334 | 102337 | 102340..=102342),
        12759 => matches!(spawner_id, 110540..=110541 | 110544..=110545 | 110548),
        _ => false,
    }
}

/// Both Howling Abyss worlds keep their water per instance: Calleil's chamber level changes
/// in one run only.
pub(super) fn instance_scoped_water(world: &str) -> bool {
    matches!(world, "instance_howling_abyss" | "instance_howling_abyss_2")
}

/// The Howling Abyss pools are small river sectors beside dry passages.
pub(super) fn has_river_sectors(template_name: &str) -> bool {
    matches!(
        template_name,
        "instance_howling_abyss" | "instance_howling_abyss_2"
    )
}

// ---- hooks

use crate::server::GameServer;
use crate::systems::ai::physics::water::{WaterBodyArea, WaterBodyAreaType};
use crate::systems::npcs::doodad::runtime::DoodadCtx;
use crate::systems::npcs::doodad::templates::DoodadFuncWaterVolume;
use crate::systems::skills::controllers::Vec3;

/// Calleil's water doodads (5336, 6288) and the pre-Musperosa backflow water doodads
/// (5132, 6367) raise or lower their chambers' water levels.
pub(super) fn water_volume(
    server: &GameServer,
    ctx: &DoodadCtx<'_>,
    f: &DoodadFuncWaterVolume,
) -> bool {
    let template_id = ctx.doodad.data().template_id;
    if matches!(template_id, 5336 | 6288) && matches!(f.id, 20 | 21 | 24 | 25) {
        let pos = ctx.world.world_pos_rot(&ctx.obj());
        let water = crate::systems::ai::physics::world_water(server, &ctx.world);
        water.set_calleil_level(
            crate::systems::skills::controllers::Vec3::new(pos.x, pos.y, pos.z),
            pos.rot_z,
            f.level_change.max(0.0),
            f.duration,
        );
        return true;
    }
    if matches!(template_id, 5132 | 6367) && matches!(f.id, 22 | 23 | 26 | 27) {
        let pos = ctx.world.world_pos_rot(&ctx.obj());
        let water = crate::systems::ai::physics::world_water(server, &ctx.world);
        // Stage 1 (watervolume_00, ids 22/26) rises +13.8 m from Z - 2.0269 to Z + 11.773;
        // stage 2 (watervolume_01, ids 23/27) rises another +3.9 m from Z + 11.824 to Z + 15.724.
        let target_offset = if matches!(f.id, 22 | 26) {
            f.level_change.max(0.0)
        } else {
            13.851 + f.level_change.max(0.0)
        };
        water.set_backflow_level(
            crate::systems::skills::controllers::Vec3::new(pos.x, pos.y, pos.z),
            pos.rot_z,
            target_offset,
            f.duration,
        );
        return true;
    }
    false
}

/// Calleil's water chamber around the water doodad at `anchor`, turned by its `yaw`.
pub(crate) fn calleil_chamber(anchor: Vec3, yaw: f32) -> WaterBodyArea {
    // r208022 boss02_watervolume_01 is relative to the doodad, not in the cell octree.
    let (sin, cos) = (yaw + std::f32::consts::PI).sin_cos();
    let mut area = WaterBodyArea::new("Calleil's water chamber", WaterBodyAreaType::Polygon);
    area.depth = 13.0;
    area.points = [
        (0.0, 0.0, 0.0),
        (-13.796, 38.706, 0.244),
        (-50.568, 22.119, 0.152),
        (-36.012, -14.010, 0.030),
        (0.0, 0.0, 0.0),
    ]
    .map(|(x, y, z)| {
        Vec3::new(
            anchor.x + x * cos - y * sin,
            anchor.y + x * sin + y * cos,
            anchor.z + z - 0.9564,
        )
    })
    .to_vec();
    area.update_bounds();
    area
}

/// Pre-Musperosa backflow water chamber (`common_dungeon.watervolume_00`, `interaction_e.xml`)
/// around doodad 5132/6367 at `anchor`, turned by its `yaw`.
pub(crate) fn backflow_chamber(anchor: Vec3, yaw: f32) -> WaterBodyArea {
    // `WaterVolume_240_sopp_13` has prefab offset (-29.70401, 8.2716064, -2.0268707) in the
    // doodad's local frame and Rotate=(0, 0, 0, 1) (180 degrees around Z) on its contour points.
    let (sin_d, cos_d) = yaw.sin_cos();
    let (ox, oy, oz) = (-29.70401_f32, 8.271_606_f32, -2.0268707_f32);
    let origin_x = anchor.x + ox * cos_d - oy * sin_d;
    let origin_y = anchor.y + ox * sin_d + oy * cos_d;
    let origin_z = anchor.z + oz;
    let (sin_p, cos_p) = (yaw + std::f32::consts::PI).sin_cos();
    let mut area = WaterBodyArea::new("Howling Abyss backflow chamber", WaterBodyAreaType::Polygon);
    area.depth = 13.0;
    area.points = [
        (0.0, 0.0, 0.0),
        (7.274811, 24.90918, -0.009583),
        (-6.542969, 44.403_99, 0.006287),
        (-25.612915, 59.059_45, -0.004227),
        (-53.281_16, 39.809143, 0.035172),
        (-38.61026, -1.655701, 0.021027),
        (0.0, 0.0, 0.0),
    ]
    .map(|(x, y, z)| {
        Vec3::new(
            origin_x + x * cos_p - y * sin_p,
            origin_y + x * sin_p + y * cos_p,
            origin_z + z,
        )
    })
    .to_vec();
    area.update_bounds();
    area
}

/// Musperosa's Witness variants per difficulty. The shipped rows share no `cooldown_tag_id`
/// across HP bands and Greater uses a 30 s cooldown (while Vigilance lasts 7 s), so without a
/// shared cooldown Musperosa can cast Witness back-to-back across phase thresholds or every 30 s.
const MUSPEROSA_WITNESS_NORMAL: [u32; 3] = [19005, 20102, 20103];
const MUSPEROSA_WITNESS_GREATER: [u32; 3] = [21056, 21057, 21058];
/// Shared cooldown applied across all three HP-band Witness variants when any one fires.
const MUSPEROSA_WITNESS_SHARED_COOLDOWN_MS: u32 = 60_000;

/// Musperosa's Petrifying Orbs (Unknown Power) and Lasso are prioritized so she consistently
/// applies Unknown Power stacks and pulls targets instead of getting crowded out by filler skills.
pub(super) fn is_priority_combat_skill(skill_type: u32) -> bool {
    matches!(
        skill_type,
        19030 | 19105 | 19118 | 19119 | 21054 | 21055 | 21066
    )
}

/// Musperosa's Witness variants: deprioritized behind other combat skills so she prefers
/// Petrifying Orbs, Lasso and regular attacks before entering the Vigilance gaze phase.
pub(super) fn is_musperosa_witness_skill(skill_type: u32) -> bool {
    MUSPEROSA_WITNESS_NORMAL.contains(&skill_type)
        || MUSPEROSA_WITNESS_GREATER.contains(&skill_type)
}

/// Howling Abyss's encounter hooks.
pub struct HowlingAbyss;

impl super::hooks::Encounter for HowlingAbyss {
    fn water_volume(
        &self,
        server: &GameServer,
        ctx: &DoodadCtx<'_>,
        f: &DoodadFuncWaterVolume,
    ) -> bool {
        water_volume(server, ctx, f)
    }

    fn on_skill_fired(
        &self,
        _server: &GameServer,
        skill: &crate::systems::skills::state::SkillRef,
        caster: &crate::world::WorldObject,
    ) {
        let group: &[u32] = if MUSPEROSA_WITNESS_NORMAL.contains(&skill.id) {
            &MUSPEROSA_WITNESS_NORMAL
        } else if MUSPEROSA_WITNESS_GREATER.contains(&skill.id) {
            &MUSPEROSA_WITNESS_GREATER
        } else {
            return;
        };
        let end =
            crate::world::now_ms().saturating_add(i64::from(MUSPEROSA_WITNESS_SHARED_COOLDOWN_MS));
        caster.with_unit(|u| {
            let cd = &mut u.unit_mut().cooldowns.cooldowns;
            for &id in group {
                cd.entry(id)
                    .and_modify(|old| {
                        if *old < end {
                            *old = end;
                        }
                    })
                    .or_insert(end);
            }
        });
    }
}
