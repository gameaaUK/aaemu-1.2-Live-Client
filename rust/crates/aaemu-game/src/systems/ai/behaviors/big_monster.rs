use rand::Rng;

use crate::models::movement::{GameStanceType, MoveTypeAlertness};
use crate::systems::instances::encounters::registry as encounters;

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
    // north gate and Musperosa round her room.
    let boss = npc::template(c.server, &c.npc).is_some_and(|t| t.npc_grade_id == BOSS_GRADE);
    if let Some(skill) = ai_skills::new_skill(c, template_scalars(c).base_skill_id as u32)
        .filter(|skill| !boss && ranged_base_attack(&skill.template))
    {
        set_weapon_range(c, k, &skill);
    }
    c.st(k).enter = true;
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
    if !update_target(c) || should_return(c) {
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
    c.st(k).strafe_during_delay = false;
    let target = current_target(c);
    let target_dist = target
        .as_ref()
        .map_or(0.0, |t| npc::distance_to(c.server, &c.obj, t, false));
    // RequestAvailableSkills
    let hr = health_ratio(c);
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
                    !tpl.source_dead
                        && ((target_dist >= tpl.min_range as f32
                            && target_dist <= tpl.max_range as f32)
                            || ai_skills::is_self_target(tpl))
                })
        })
        .cloned()
        .collect();
    // PickSkill
    let t = template_scalars(c);
    // At half health the Illusionist splits once the authored cooldown permits it.
    let illusion = available
        .iter()
        .find(|skill| encounters::is_priority_combat_skill(skill.skill_type));
    let selected = if let Some(illusion) = illusion {
        Some(illusion.clone())
    } else if !available.is_empty() {
        Some(available[rand::thread_rng().gen_range(0..available.len())].clone())
    } else if !ai_skills::on_cooldown(c, t.base_skill_id as u32) {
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
                "BigMonster skill filter empty: npc {} template {} dist {:.1} hr {:.2} [{}]",
                c.npc.obj_id,
                c.npc.data().unit.template_id,
                target_dist,
                hr,
                reasons
            );
        }
        Some(super::params::BigMonsterCombatSkill {
            skill_type: t.base_skill_id as u32,
            skill_delay: t.base_skill_delay,
            strafe_during_delay: t.base_skill_strafe,
            ..Default::default()
        })
    } else {
        if skill_trace_due(c, k) {
            tracing::info!(
                "BigMonster no pick: npc {} template {} dist {:.1} hr {:.2}, base {} on cooldown and no combat skill in band",
                c.npc.obj_id,
                c.npc.data().unit.template_id,
                target_dist,
                hr,
                t.base_skill_id
            );
        }
        None
    };
    let Some(selected) = selected else {
        // If skill list is empty, get Base skill
        if let Some(target) = target {
            // The fallback pick's SetWeaponRange must STICK: the filter just emptied, so the
            // state's range is whatever a STALE pick left. npc 1098080 (template 14820,
            // 2026-11-29 01:46 UTC) picked 15958 (max_range 12) earlier in the fight, then
            // stood at scale * 12 = 8.5 m with its 2 m skill "too-far" and never cast; npc
            // 1091286 (same template, 01:50 UTC) had never picked and closed all the way to
            // 0.0 m (the raw-scale stop) and stood inside its target. The save/restore here
            // used to keep both stale values alive. Resetting to the base-skill (melee)
            // range is the planned fix (todo/howling_abyss/analysis_20261123.md, items
            // 25/26, ordering step 2: "Land the BigMonster stale-weapon-range reset").
            pick_skill_and_use_it(c, k, SkillUseConditionKind::InCombat, &target, target_dist);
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
    // The combat-skill filter just emptied (the deadlock): reset the weapon range to the
    // picked base skill so MoveInRange closes to the melee range and the short skills come
    // into reach. The C# kept the stale range of the last PickSkillAndUseIt pick (the stop
    // at attack_start_range_scale * max_weapon_range), which parked a boss at the stale
    // distance forever: npc 1098080, template 14820, 2026-11-29 01:46 UTC stood at
    // scale * 12 = 8.5 m with its 2 m skill "too-far" and never cast. Non-empty picks keep
    // the C# hold-range behavior (a ranged boss cycles at range).
    if available.is_empty() {
        set_weapon_range(c, k, &skill);
    }
    let res = use_skill(c, k, skill, target.as_ref(), selected.skill_delay);
    if res != crate::systems::skills::types::skill_result::SUCCESS && skill_trace_due(c, k) {
        tracing::info!(
            "BigMonster skill {} rejected with {res:#04x}: npc {} template {} dist {:.1}",
            selected.skill_type,
            c.npc.obj_id,
            c.npc.data().unit.template_id,
            target_dist
        );
    }
    c.st(k).strafe_during_delay = selected.strafe_during_delay;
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
