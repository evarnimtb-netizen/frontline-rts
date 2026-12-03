//! S19 Build A tests (docs/slices/S19-ai-tunables.md 6, 7): the works and
//! obstacles keys (`[ai.fort]`, `[ai.obstacles]`) and the SAVE 36 layout.
//! Each test names its control: the default, which keeps the old behaviour.

use super::s6_tests::{flat_world_with, spawn, steps};
use super::s10b_ai_sweep_tests::{attack_world, blast, squads};
use super::*;
use crate::ai::{AiHabit, AiState, AiTrench, DriveArgs, SweepPhase};

const ENG: &str = "ww2:usa_engineer_squad";

/// Seconds of play.
fn play(w: &mut World, secs: u64) {
    steps(w, secs * 30);
}

fn ai_ro(w: &World) -> &crate::ai::AiState {
    w.game().unwrap().ai[1].as_ref().unwrap()
}

/// The scene of `s10a_ai_tests::held` (its helpers are private there): AI
/// player 1 (USA, no start squads, no buys) holds the map's only point
/// with a finished AI trench across the way to player 0's base, the
/// S10b-ai habits and wire off. Returns the world, the point and the line.
fn held(edit: impl FnOnce(&mut frontline_content::MatchSetup)) -> (World, FxVec2, [FxVec2; 2]) {
    let mut w = flat_world_with(1, |s| {
        s.players[1].is_ai = true;
        s.map.points.truncate(1);
        let f = s.players[1].faction as usize;
        s.factions[f].start_squads.clear();
        s.squad_types.iter_mut().for_each(|t| t.ai_weight = 0);
        super::s10a_ai_tests::s10b_ai_off(s);
        s.rules.ai.fort.wire = 0;
        edit(s);
    });
    let (pos, line) = {
        let g = w.state.game.as_mut().unwrap();
        g.points[0].owner = Some(PlayerId(1));
        let s = &g.setup;
        let pos: FxVec2 = s.map.points[0].pos.into();
        let dir = (g.base_of(PlayerId(0)) - pos).normalize_or_zero();
        let mid = pos + dir * Fx::from(s.rules.ai.dig_offset);
        let half = dir.perp() * Fx::from(s.rules.ai.dig_length).div_int(2);
        let line = [mid - half, mid + half];
        g.ai[1]
            .as_mut()
            .unwrap()
            .trenches
            .push(AiTrench { point: 0, line });
        (pos, line)
    };
    // The trench's middle dug to depth (what `evaluate_points` reads).
    let depth = Fx::from(w.match_setup().unwrap().rules.dig.depth) + Fx::from_milli(300);
    let tick = w.state.tick;
    let mid = (line[0] + line[1]).div_int(2);
    w.state
        .terrain
        .crater_cut(mid, Fx::from_int(3), depth, tick);
    (w, pos, line)
}

/// `ai.fort.work_refused_s` 300 -> 60: a refused nest (another own nest
/// 8 m off: inside the blueprint's 10 m spacing, outside the AI's 6 m
/// `site_near_m`; the scene of `s10a_ai_tests::ai_remembers_a_refused_work`)
/// is tried again within 120 s of its refusal. Control: the default 300
/// keeps it parked over the same 120 s.
#[test]
fn work_refused_s_retries_a_refused_work_sooner() {
    let refusals = |refused_s: Option<u32>| {
        let (mut w, pos, line) = held(|s| {
            if let Some(v) = refused_s {
                s.rules.ai.fort.work_refused_s = v;
            }
        });
        let setup = w.match_setup().unwrap();
        let nest = setup
            .forts
            .iter()
            .position(|f| f.id == "ww2:mg_nest")
            .unwrap() as u16;
        let off = setup.rules.ai.fort.nest_offset_m as i32;
        let along = (line[1] - line[0]).normalize_or_zero();
        let site = line[1] + along * Fx::from_int(off);
        let enemy = ((line[0] + line[1]).div_int(2) - pos).normalize_or_zero();
        let other = site + along * Fx::from_int(8);
        assert!(w.build_now(
            nest,
            &[other, other + enemy * Fx::from_int(10)],
            PlayerId(1)
        ));
        let eng = spawn(&mut w, 1, ENG, pos.x.floor_int(), pos.y.floor_int());
        w.edit_fort(|f| {
            f.carried_g.insert(eng, 120 * 1000);
        });
        let mut first = false;
        for _ in 0..200 {
            if ai_ro(&w).counters.fort_refused >= 1 {
                first = true;
                break;
            }
            play(&mut w, 1);
        }
        assert!(first, "one refusal in 200 s");
        assert_eq!(ai_ro(&w).counters.fort_refused, 1);
        assert!(ai_ro(&w).forts.get(&eng).is_some_and(|j| j.parked()));
        play(&mut w, 120);
        ai_ro(&w).counters.fort_refused
    };
    assert!(refusals(Some(60)) >= 2, "60 s: tried again");
    assert_eq!(refusals(None), 1, "control: 300 s keeps it parked");
}

/// Drives the Sweep habit for up to `ticks` (as `s10b_ai_sweep_tests`).
fn drive(w: &mut World, ai: &mut AiState, a: &DriveArgs, ticks: u64) {
    for _ in 0..ticks {
        if w.drive_ai_habit(ai, PlayerId(1), AiHabit::Sweep, a)
            .is_some()
        {
            return;
        }
    }
}

/// `ai.obstacles.sweep_strong_pct` 60 -> 100: a sweeper that loses one of
/// its 8 men (87 %; 80 % is not reachable with 8) ends its sweep job (the
/// scene of `s10b_ai_sweep_tests::ai_sweep_ends_when_sweeper_dies`).
/// Control: the default 60 keeps the job alive.
#[test]
fn sweep_strong_pct_ends_a_sweep_of_a_weakened_squad() {
    for pct in [None, Some(100)] {
        let (mut w, mut a) = attack_world(|s| {
            if let Some(p) = pct {
                s.rules.ai.obstacles.sweep_strong_pct = p;
            }
        });
        let (rifle, eng) = squads(&mut w, &mut a);
        blast(&mut w, a.short(70), 30);
        let mut ai = AiState::new(w.state.tick);
        let args = DriveArgs {
            squad: Some(eng),
            point: 0,
            others: vec![rifle],
            at: None,
        };
        drive(&mut w, &mut ai, &args, 60);
        assert!(ai.sweeps.contains_key(&eng), "{pct:?}: the job starts");
        let men = w.game().unwrap().squads[&eng].members.clone();
        assert_eq!(men.len(), 8);
        assert!(w.kill_soldier(men[1]));
        drive(&mut w, &mut ai, &args, 300);
        let live = ai
            .sweeps
            .get(&eng)
            .is_some_and(|j| j.phase != SweepPhase::Done);
        assert_eq!(live, pct.is_none(), "{pct:?}: 7 of 8 men");
    }
}

/// SAVE 36: a match whose setup has an S19 key changed
/// (`ai.fort.work_refused_s` 60) saves, loads and keeps its hash; the key
/// is in the hashed setup; 3601 fails `validate()`. Control: the default
/// world hashes differently, and 3600 is valid.
#[test]
fn s19_key_in_the_setup_saves_and_is_checked() {
    let edit = |s: &mut frontline_content::MatchSetup| s.rules.ai.fort.work_refused_s = 60;
    let mut w = flat_world_with(1, edit);
    play(&mut w, 2);
    let bytes = w.save();
    let back = World::load(&bytes, 1).expect("the S19 setup loads");
    assert_eq!(back.match_setup().unwrap().rules.ai.fort.work_refused_s, 60);
    assert_eq!(back.full_state_hash(), w.full_state_hash());
    assert_eq!(back.save(), bytes);
    let mut d = flat_world_with(1, |_| {});
    play(&mut d, 2);
    assert_ne!(
        d.full_state_hash(),
        w.full_state_hash(),
        "work_refused_s is not hashed"
    );
    let mut s = d.game().unwrap().setup.clone();
    assert_eq!(s.rules.ai.fort.work_refused_s, 300, "the default");
    s.rules.ai.fort.work_refused_s = 3600;
    assert!(s.validate().is_empty(), "control: 3600 is valid");
    s.rules.ai.fort.work_refused_s = 3601;
    assert!(!s.validate().is_empty(), "work_refused_s 3601 is accepted");
}
