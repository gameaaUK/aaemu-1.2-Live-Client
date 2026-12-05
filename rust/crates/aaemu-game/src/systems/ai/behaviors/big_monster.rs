use rand::Rng;

use crate::models::movement::{GameStanceType, MoveTypeAlertness};
use crate::systems::instances::encounters::registry as encounters;
use crate::systems::skills::types::skill_result;

use super::super::combat::set_in_battle;
use super::super::framework::{AiCtx, BehaviorKind};
use super::super::params::{AiParamType, AiParams, AiParamsKind};
use super::super::skills::{self as ai_skills, SkillUseConditionKind};

use super::chase::move_in_range;
use super::npc;
use super::return_state::should_return;
use super::skill_use::{
    can_strafe, can_use_skill, health_ratio, is_using_skill, pick_skill_and_use_it,
    set_weapon_range, use_skill, MELEE_ATTACK_RANGE,
};
use super::support::{broadcast_posture, template_ai_params, template_scalars};
use super::targeting::{current_target, update_target};

// ===========================================================================================
// BigMonster
// ===========================================================================================

pub(super) fn big_monster_attack_enter(c: &mut AiCtx<'_>, k: BehaviorKind) {
    ai_skills::interrupt_skills(c);
    npc::set_game_stance(&c.npc, GameStanceType::COMBAT);
    npc::set_alertness(&c.npc, MoveTypeAlertness::COMBAT);
    broadcast_posture(c, false);
    set_in_battle(c.server, &c.obj, true);
    super::npc_events::on_combat_started(c);
    c.ai.param = template_ai_params(c);
    // A big monster's chase range is that of its base attack when the attack reaches beyond
    // melee. The combat-skill picks never set it, and the fallback pick keeps the range it
    // found (see `big_monster_attack_tick`), so a ranged monster otherwise closed to
    // `attack_start_range_scale` metres: Element Fanatic Blangar's bow (10431, 15 m) and the
    // Maddened Shaman's Flame Cluster (19981, 20 m) were used from melee range in Kroloal
    // Cradle, like Sharpwind's Sniper, Fortuneteller, Illusionist and Colossus before them.
    // Dungeon bosses keep closing in: Calleil (21084, 15 m) follows his victim through the
    // north gate, Musperosa round her room, and Stonebrother Colossus (11363, grade 2, 18374 5 m
    // with a 5 m radius) into fist reach instead of parking 10.5 m away.
    let boss = npc::template(c.server, &c.npc)
        .is_some_and(|t| t.npc_grade_id == BOSS_GRADE || encounters::closes_to_melee(t.id));
    let scale = template_scalars(c).attack_start_range_scale;
    // High-scale melee BigMonsters (e.g. Winters's Fire Elemental 8951 with scale 5.0, Bloody Hand
    // Soldier 10534 with scale 3.0) otherwise keep `max_weapon_range = 0` and park at `scale`
    // metres outside Fist (skill 2) reach. Bosses whose base attack has a minimum range (e.g.
    // Kraken 7607, base skill 13852 with min_range 10) also need `set_weapon_range` so
    // `move_in_range` stops outside the dead zone instead of walking inside `min_range`.
    if let Some(skill) =
        ai_skills::new_skill(c, template_scalars(c).base_skill_id as u32).filter(|skill| {
            (!boss && ranged_base_attack(&skill.template))
                || (skill.id == 2 && scale > 2.0)
                || skill.template.min_range > 0
        })
    {
        set_weapon_range(c, k, &skill);
    }
    c.st(k).enter = true;
}

/// If another live, visible, attackable unit still holds aggro on this NPC (for example the
/// remaining Bloody Hand Soldiers 10534 charging Hieronimus 8962 right as the first soldier
/// self-destructs), adopt the nearest one instead of immediately entering `ReturnState` (which
/// applies `BUFF_NPC_RETURN` and clears the boss out of every charging attacker's aggro table).
fn adopt_active_attacker(c: &mut AiCtx<'_>) -> bool {
    let holders: Vec<u32> = c
        .server
        .systems
        .skills
        .aggro_watch
        .lock()
        .expect("aggro watch poisoned")
        .get(&c.obj.obj_id())
        .map(|s| s.iter().copied().collect())
        .unwrap_or_default();
    if holders.is_empty() {
        return false;
    }
    let t = template_scalars(c);
    let max_dist = if t.return_distance > 0.0 {
        t.return_distance
    } else {
        50.0
    };
    let mut best: Option<(f32, crate::world::WorldObject)> = None;
    for id in holders {
        let Some(unit) = c.server.world.object(id) else {
            continue;
        };
        if !unit.is_unit()
            || npc::is_dead(&unit)
            || !npc::unit_is_visible(c.server, &c.obj, &unit)
            || !super::super::combat::can_attack(c.server, &c.obj, &unit)
        {
            continue;
        }
        let dist = npc::distance_to(c.server, &c.obj, &unit, true);
        if dist <= max_dist && best.as_ref().is_none_or(|(d, _)| dist < *d) {
            best = Some((dist, unit));
        }
    }
    let Some((_, attacker)) = best else {
        return false;
    };
    super::super::combat::add_unit_aggro(
        c.server,
        &c.obj,
        crate::systems::skills::state::AggroKind::Damage,
        &attacker,
        1,
    );
    update_target(c)
}

/// `npcs.npc_grade_id` of the dungeon bosses (Hieronimus, Sorvell, Velarre, Calleil,
/// Musperosa, Viboros).
const BOSS_GRADE: u8 = 5;

/// A base attack whose range does not come from a weapon and reaches beyond melee range.
pub(super) fn ranged_base_attack(t: &crate::systems::skills::data::SkillTemplate) -> bool {
    t.id != 2 && t.weapon_slot_for_range_id <= 0 && t.max_range as f32 > MELEE_ATTACK_RANGE
}

pub(super) fn big_monster_attack_tick(c: &mut AiCtx<'_>, k: BehaviorKind, delta_ms: i64) {
    if !c.st(k).enter {
        return;
    }
    if c.ai.param.is_none() {
        c.ai.param = Some(AiParams::empty(AiParamType::BigMonsterRoaming));
    }
    let Some(params) = c.ai.param.clone() else {
        return;
    };
    let AiParamsKind::BigMonster { combat_skills } = &params.kind else {
        return;
    };
    if (!update_target(c) && !adopt_active_attacker(c)) || should_return(c) {
        c.on_no_aggro_target();
        return;
    }
    if can_strafe(c, k) && !is_using_skill(c) {
        let t = current_target(c);
        move_in_range(c, k, t.as_ref(), delta_ms);
    }
    if !can_use_skill(c, k) {
        return;
    }
    let target = current_target(c);
    let target_dist = target
        .as_ref()
        .map_or(0.0, |t| npc::distance_to(c.server, &c.obj, t, false));
    // RequestAvailableSkills
    let hr = health_ratio(c);
    let stunned = npc::is_stunned(c.server, &c.obj);
    let available: Vec<super::params::BigMonsterCombatSkill> = combat_skills
        .iter()
        .filter(|s| s.health_range_min <= hr && hr <= s.health_range_max)
        .filter(|s| !ai_skills::on_cooldown(c, s.skill_type))
        .filter(|s| {
            c.server
                .game_data
                .systems
                .skills
                .skill(s.skill_type)
                .is_some_and(|tpl| {
                    let max_range = encounters::combat_skill_max_range(s.skill_type)
                        .map_or(tpl.max_range as f32, |cap| (tpl.max_range as f32).min(cap));
                    !tpl.source_dead
                        && (!stunned || tpl.source_stun)
                        && ((target_dist >= tpl.min_range as f32 && target_dist <= max_range)
                            || (ai_skills::is_self_target(tpl) && tpl.max_range == 0))
                })
        })
        .cloned()
        .collect();
    // PickSkill
    let t = template_scalars(c);
    // Priority skills (Illusionist split, Musperosa's Petrifying Orbs and Lasso) fire ahead of
    // ordinary skills once off cooldown; deprioritized skills (Musperosa's Witness) wait until no
    // higher-priority combat skill is ready.
    let priority: Vec<_> = available
        .iter()
        .filter(|skill| encounters::is_priority_combat_skill(skill.skill_type))
        .collect();
    let normal: Vec<_> = available
        .iter()
        .filter(|skill| !encounters::is_deprioritized_combat_skill(skill.skill_type))
        .collect();
    let base_ok = !ai_skills::on_cooldown(c, t.base_skill_id as u32)
        && (!stunned
            || c.server
                .game_data
                .systems
                .skills
                .skill(t.base_skill_id as u32)
                .is_some_and(|tpl| tpl.source_stun));
    let selected = if !priority.is_empty() {
        Some(priority[rand::thread_rng().gen_range(0..priority.len())].clone())
    } else if !normal.is_empty() {
        Some(normal[rand::thread_rng().gen_range(0..normal.len())].clone())
    } else if !available.is_empty() {
        Some(available[rand::thread_rng().gen_range(0..available.len())].clone())
    } else if base_ok {
        Some(super::params::BigMonsterCombatSkill {
            skill_type: t.base_skill_id as u32,
            skill_delay: t.base_skill_delay,
            strafe_during_delay: t.base_skill_strafe,
            ..Default::default()
        })
    } else {
        None
    };
    let Some(selected) = selected else {
        if skill_trace_due(c, k) {
            let reasons = combat_skills
                .iter()
                .map(|s| {
                    let band = s.health_range_min <= hr && hr <= s.health_range_max;
                    let why = match c.server.game_data.systems.skills.skill(s.skill_type) {
                        None => "no-template".to_string(),
                        Some(tpl) if tpl.source_dead => "source-dead".to_string(),
                        Some(tpl) if target_dist < tpl.min_range as f32 => {
                            format!("too-close (< {})", tpl.min_range)
                        }
                        Some(tpl) if target_dist > tpl.max_range as f32 => {
                            format!("too-far (> {})", tpl.max_range)
                        }
                        Some(_) if !band => {
                            format!("band {}-{}", s.health_range_min, s.health_range_max)
                        }
                        Some(_) if ai_skills::on_cooldown(c, s.skill_type) => "cooldown".to_string(),
                        Some(_) => "in-band/off-cooldown".to_string(),
                    };
                    format!("{}:{why}", s.skill_type)
                })
                .collect::<Vec<String>>()
                .join(", ");
            tracing::info!(
                "BigMonster filter empty: npc {} template {} dist {:.1} hr {:.2} [{}]",
                c.npc.obj_id,
                c.npc.data().unit.template_id,
                target_dist,
                hr,
                reasons
            );
        }
        // Only fall back to template InCombat skills when the BigMonster param has no
        // authored combat_skills list. Otherwise all eligible skills and base_skill_id are
        // simply on cooldown; falling back to pick_skill_and_use_it would bypass healthRange
        // (e.g. casting Marmas's Illusion 16680 above 30% HP or Golem's Poisonous Explosion
        // 16204) and clear strafe_during_delay on skipped ticks.
        if combat_skills.is_empty() {
            if let Some(target) = target {
                // The fallback pick sets the weapon range from whatever template skill it chose.
                // A big monster's chase range must not follow it: Viboros kept the 30 m of a
                // ranged pick and stood 15 m from the party for the rest of the fight.
                let (min_range, max_range) = {
                    let s = c.st(k);
                    (s.min_weapon_range, s.max_weapon_range)
                };
                c.st(k).strafe_during_delay = false;
                pick_skill_and_use_it(c, k, SkillUseConditionKind::InCombat, &target, target_dist);
                let s = c.st(k);
                s.min_weapon_range = min_range;
                s.max_weapon_range = max_range;
            }
        }
        return;
    };
    let Some(skill) = ai_skills::new_skill(c, selected.skill_type) else {
        if skill_trace_due(c, k) {
            tracing::info!(
                "BigMonster new_skill {} returned None: npc {} template {}",
                selected.skill_type,
                c.npc.obj_id,
                c.npc.data().unit.template_id
            );
        }
        return;
    };
    // Local deviation (live-verified 2026-11-29, npc 1098080/1091286 template 14820):
    // when the pick filter empties and the base skill is selected, refresh
    // set_weapon_range BEFORE use_skill. A prior ranged pick (15958, max_range 12) left
    // the chase stop at scale * 12 = 8.5 m; `use_skill` alone never updates it, the 2 m
    // melee skills stay 'too-far' at 8.5 m, and validation rejects base skill 2 too —
    // the monster parks forever. The C# PickSkillAndUseIt refreshed this range on every
    // fallback; upstream #7's non-empty-skip dropped the refresh without replacing it.
    if available.is_empty() {
        set_weapon_range(c, k, &skill);
    }
    let res = use_skill(c, k, skill, target.as_ref(), selected.skill_delay);
    if res == skill_result::SUCCESS {
        c.st(k).strafe_during_delay = selected.strafe_during_delay;
    } else if skill_trace_due(c, k) {
        tracing::info!(
            "BigMonster skill {} rejected with {res:#04x}: npc {} template {} dist {:.1}",
            selected.skill_type,
            c.npc.obj_id,
            c.npc.data().unit.template_id,
            target_dist
        );
    }
}

/// One diagnostic line per 15 s per behavior slot, so a dungeon report can name
/// the pick pipeline's rejection (Sharpwind Mine round 2: bomber 18104 / Vera
/// 18422 never cast while Nerta's bomb drop does — the rejection is invisible
/// without a trace).
fn skill_trace_due(c: &mut AiCtx<'_>, k: BehaviorKind) -> bool {
    let now = crate::world::now_ms();
    let due = {
        let s = c.st(k);
        if now >= s.skill_trace_ms {
            s.skill_trace_ms = now + 15_000;
            true
        } else {
            false
        }
    };
    due
}
