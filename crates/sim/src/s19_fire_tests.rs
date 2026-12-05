//! S19 Build C tests (docs/slices/S19-ai-tunables.md 6, 7): the fire and
//! men keys (`[ai.arty]`, `[ai.flame]`, `[ai.medic]`, `[ai.riders]`,
//! `[ai.supply]`). Each test names its control: the default, which keeps
//! the old behaviour.

use super::s6_tests::{flat_world_with, members, run, spawn, steps};
use super::s12_ai_tests::{atk, detached, downk, med_world, pos};
use super::*;
use crate::unit::UnitOrder;

const RIFLES: &str = "ww2:ger_grenadiergruppe";
const MEDICS: &str = "ww2:ger_sanitaetstrupp";
const LEIG: &str = "ww2:ger_leig18_squad";
const VB: &str = "ww2:ger_vb_trupp";

/// `ai.medic.stall_s` 120 -> 60: a team man walking to a downed man with
/// no new phase for 60 s is regrouped (the job dropped). Control: the
/// default 120 keeps the same 60 s walk (the scene of
/// `s12_ai_tests::l_stalled_job_is_dropped_after_120_s`).
#[test]
fn medic_stall_s_drops_a_stalled_walk_at_60_s() {
    let dropped = |stall_s: Option<u32>| {
        let mut w = med_world(|s| {
            let m = &mut s.rules.ai.medic;
            m.buy = 0;
            m.field = 0;
            if let Some(v) = stall_s {
                m.stall_s = v;
            }
        });
        // No manpower: no post is built (its Dig would regroup the team).
        w.state.game.as_mut().unwrap().players[0].manpower = 0;
        let sq = atk(&mut w, 0, RIFLES, 200);
        let mt = atk(&mut w, 0, MEDICS, 100);
        steps(&mut w, 2);
        let d = downk(&mut w, sq, 3, 200, 175);
        let m = members(&w, mt)[0];
        let target = pos(&w, d);
        run(
            &mut w,
            0,
            9000,
            CommandKind::Tend {
                units: vec![m],
                target: d,
            },
        );
        steps(&mut w, 2);
        assert_eq!(
            w.state.entities.unit[m.index()].order,
            UnitOrder::Move { target }
        );
        // 60 s on this walk with no new phase, kept stalled (no path served).
        let u = &mut w.state.entities.unit[m.index()];
        u.nav.phase_ticks = 60 * 30;
        u.nav.phase = crate::game::NavPhase::PathPending;
        steps(&mut w, 30 * 5);
        !detached(&w, m)
    };
    assert!(dropped(Some(60)), "stall_s 60: the walk is dropped at 60 s");
    assert!(!dropped(None), "control stall_s 120: the walk goes on");
}

/// A flat match whose player 0 (Germany) is an AI with `[ai.arty] fo` on
/// and no gun buys, the VB-Trupp card unlocked at once and 5,000 MP (the
/// world of `s11a1_ai_tests::ai_world`; its helpers are private there);
/// `edit` changes the setup last.
fn fo_world(edit: impl FnOnce(&mut frontline_content::MatchSetup)) -> World {
    let mut w = flat_world_with(1, |s| {
        s.players[0].is_ai = true;
        let a = &mut s.rules.ai.arty;
        (a.buy, a.fo, a.after_s, a.max_guns) = (1, 1, 0, 0);
        for t in s.squad_types.iter_mut() {
            if t.id == LEIG || t.id == VB {
                t.initial_cooldown_ticks = 0;
            }
        }
        edit(s);
    });
    w.state.game.as_mut().unwrap().players[0].manpower = 5000;
    w
}

fn ai(w: &World) -> &crate::ai::AiState {
    w.game().unwrap().ai[0].as_ref().unwrap()
}

/// Own squads of player 0 whose card is `card`.
fn own_of(w: &World, card: &str) -> Vec<SquadId> {
    let s = w.match_setup().unwrap();
    w.game()
        .unwrap()
        .squads
        .iter()
        .filter(|(_, q)| q.owner == PlayerId(0) && s.squad_types[q.type_idx as usize].id == card)
        .map(|(&id, _)| id)
        .collect()
}

/// The posts the observer team takes over 20 s after an enemy squad is
/// set 50 m from its post, the team and the enemy held in place (the
/// scene of `s11a1_ai_tests::observer_post_reset_waits_a_repath`).
fn fo_posts_with_enemy_at_50_m(fo_clear_m: Option<u32>) -> u32 {
    let mut w = fo_world(|s| {
        if let Some(v) = fo_clear_m {
            s.rules.ai.arty.fo_clear_m = v;
        }
    });
    steps(&mut w, 2);
    spawn(&mut w, 0, LEIG, 120, 500);
    steps(&mut w, 30 * 30);
    let fo = own_of(&w, VB)[0];
    let end = w.tick() + 30 * 120;
    while !ai(&w).fo[&fo].arrived {
        assert!(w.tick() < end, "never at the post");
        w.step(&[]);
    }
    let post = ai(&w).fo[&fo].post.unwrap();
    let mut men = w.game().unwrap().squads[&fo].members.clone();
    let (x, y) = (post.x.round_int() + 50, post.y.round_int());
    let e = spawn(&mut w, 1, "ww2:usa_rifle_squad", x, y);
    men.extend(w.game().unwrap().squads[&e].members.clone());
    let held: Vec<_> = men
        .iter()
        .map(|m| w.entities().transform[m.index()])
        .collect();
    let start = ai(&w).counters.fo_posts;
    for _ in 0..30 * 20 {
        for (m, t) in men.iter().zip(&held) {
            w.state.entities.transform[m.index()] = *t;
            w.state.entities.combat[m.index()].hp = 100;
        }
        w.step(&[]);
    }
    ai(&w).counters.fo_posts - start
}

/// `ai.arty.fo_clear_m` 80 -> 0: an observer team keeps its post with a
/// known enemy 50 m off. Control: the default 80 clears the post.
#[test]
fn fo_clear_m_0_keeps_a_post_with_an_enemy_at_50_m() {
    assert_eq!(
        fo_posts_with_enemy_at_50_m(Some(0)),
        0,
        "fo_clear_m 0: the post stays"
    );
    assert!(
        fo_posts_with_enemy_at_50_m(None) >= 1,
        "control fo_clear_m 80: the enemy at 50 m clears the post"
    );
}
