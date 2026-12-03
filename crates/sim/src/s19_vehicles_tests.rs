//! S19 Build B tests (docs/slices/S19-ai-tunables.md 6, 7): the vehicle,
//! core and mortar keys (`[ai.armour]`, `[ai.recon]`, `[ai.guns]`,
//! `[ai.transport]`, `[ai.truck]`, `[ai.mortar]`). Each test names its
//! control: the default, which keeps the old behaviour.

use super::s6_tests::{flat_world_with, members, spawn, steps};
use super::s11a2_ai_tests::{Sent, plans};
use super::*;
use crate::ai::{AiGun, AiTrench, GunPhase};
use frontline_content::DigProfile;

const MORTAR: &str = "ww2:ger_mortar_team";
const ENG: &str = "ww2:usa_engineer_squad";
const GUN: &str = "ww2:usa_57mm_m1_squad";

fn c(x: i32, y: i32) -> FxVec2 {
    FxVec2::from_int(x, y)
}

/// Strips a squad's rounds and bombs.
fn unarm(w: &mut World, q: SquadId) {
    for m in members(w, q) {
        w.edit_soldier(m, |k, c| {
            k.rounds = [0; frontline_content::setup::MAX_FEEDS];
            c.mag = 0;
        });
    }
}

/// The scene of `s11a2_ai_tests::mortar_scene` (its helpers are private
/// there): player 0 (Germany) is an AI with no manpower and no start men,
/// its mortar team at (100, 500) holds `bombs` bombs (one man's pouch), an
/// unarmed US rifle squad stands at (350, 500), and an unarmed own squad
/// at (350, 600) sees it (the mortar team alone does not). Returns the
/// world and the mortar squad.
fn mortar_scene(
    bombs: u16,
    edit: impl FnOnce(&mut frontline_content::MatchSetup),
) -> (World, SquadId) {
    let mut w = flat_world_with(1, |s| {
        s.players[0].is_ai = true;
        let fm = s.rules.fire_mission.as_mut().unwrap();
        fm.counter_battery = 0;
        let a = &mut s.rules.ai.arty;
        (a.counter_fire, a.buy, a.fo, a.prep) = (0, 0, 0, 0);
        s.rules.income_per_min = 0;
        edit(s);
    });
    w.state.game.as_mut().unwrap().players[0].manpower = 0;
    let start: Vec<SimId> = w
        .game()
        .unwrap()
        .squads
        .values()
        .flat_map(|q| q.members.clone())
        .collect();
    for m in start {
        w.kill_soldier(m);
    }
    let mortar = spawn(&mut w, 0, MORTAR, 100, 500);
    let enemy = spawn(&mut w, 1, "ww2:usa_rifle_squad", 350, 500);
    unarm(&mut w, enemy);
    let own = spawn(&mut w, 0, "ww2:ger_vb_trupp", 350, 600);
    unarm(&mut w, own);
    unarm(&mut w, mortar);
    let slot = {
        let s = w.match_setup().unwrap();
        let ty = &s.squad_types[w.game().unwrap().squads[&mortar].type_idx as usize];
        ty.feed_slot(&s.weapons[ty.weapon as usize]).unwrap()
    };
    let man = members(&w, mortar)[0];
    w.edit_soldier(man, |k, _| k.rounds[slot] = bombs);
    steps(&mut w, 2);
    let held = {
        let g = w.game().unwrap();
        crate::supply::mortar_bombs(g.setup(), &w.state.entities, &g.squads[&mortar]).0
    };
    assert_eq!(held, bombs as u32, "the squad holds {bombs} bombs");
    (w, mortar)
}

/// `ai.mortar.min_bombs` 2 -> 5: a mortar squad holding 3 bombs orders no
/// mission at a seen enemy over four plans (each plan counts a reserve
/// hold). Control: the default 2 orders one.
#[test]
fn min_bombs_keeps_a_mortar_with_three_bombs_quiet() {
    let run = |min: Option<u32>| {
        let (mut w, mortar) = mortar_scene(3, |s| {
            if let Some(n) = min {
                s.rules.ai.mortar.min_bombs = n;
            }
        });
        let mut sent = Sent::default();
        plans(&mut w, 4, &mut sent);
        let holds = w.game().unwrap().ai[0]
            .as_ref()
            .unwrap()
            .counters
            .mortar_reserve_holds;
        (sent.missions_near(mortar, c(350, 500), 30), holds)
    };
    let (fm, holds) = run(Some(5));
    assert_eq!(fm, 0, "min_bombs 5: no mission with 3 bombs");
    assert!(holds >= 1, "min_bombs 5: reserve holds {holds}");
    let (fm, _) = run(None);
    assert!(fm >= 1, "control min_bombs 2: a mission with 3 bombs");
}

/// AI player 1 (USA, no start squads, no buys) holds the map's only point
/// with a finished AI trench (the scene of `s10a_ai_tests::held`; its
/// helpers are private there), every AI work off. Returns the world and
/// the point.
fn held(edit: impl FnOnce(&mut frontline_content::MatchSetup)) -> (World, FxVec2) {
    let mut w = flat_world_with(1, |s| {
        s.players[1].is_ai = true;
        s.map.points.truncate(1);
        let f = s.players[1].faction as usize;
        s.factions[f].start_squads.clear();
        s.squad_types.iter_mut().for_each(|t| t.ai_weight = 0);
        super::s10a_ai_tests::s10b_ai_off(s);
        let f = &mut s.rules.ai.fort;
        (f.wire, f.works_per_point, f.sandbags) = (0, 0, 0);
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
    let depth = Fx::from(w.match_setup().unwrap().rules.dig.depth) + Fx::from_milli(300);
    let tick = w.state.tick;
    let mid = (line[0] + line[1]).div_int(2);
    w.state
        .terrain
        .crater_cut(mid, Fx::from_int(3), depth, tick);
    (w, pos)
}

/// The length of the gun-pit line the AI's gun job orders an engineer
/// squad 15 m off its held gun to dig (the gun scene of
/// `s10a_ai_tests::ai_sandbags_an_emplaced_gun`, no pit and no cover yet).
fn pit_line(half_m: Option<u32>) -> Fx {
    let (mut w, pos) = held(|s| {
        if let Some(h) = half_m {
            s.rules.ai.guns.pit_half_m = h;
        }
    });
    let gsq = spawn(&mut w, 1, GUN, pos.x.floor_int() + 20, pos.y.floor_int());
    let gun = members(&w, gsq)[0];
    let gpos = w.state.entities.transform[gun.index()].pos.xy();
    let tick = w.state.tick;
    w.state.game.as_mut().unwrap().ai[1]
        .as_mut()
        .unwrap()
        .guns
        .insert(
            gsq,
            AiGun {
                phase: GunPhase::Hold,
                site: gpos,
                facing: gpos + c(0, 100),
                moved_to: gpos,
                moved_at: tick,
                quiet_at: tick,
                ..Default::default()
            },
        );
    let eng = spawn(&mut w, 1, ENG, gpos.x.floor_int() - 15, gpos.y.floor_int());
    for _ in 0..30 * 60 {
        let dig = w.game().unwrap().ai[1]
            .as_ref()
            .unwrap()
            .pending
            .iter()
            .find_map(|c| match &c.kind {
                CommandKind::Dig {
                    squad,
                    line,
                    profile: DigProfile::GunPit,
                } if *squad == eng => Some(line.clone()),
                _ => None,
            });
        if let Some(line) = dig {
            assert_eq!(line.len(), 2);
            // Across the gun, centred on it.
            let mid = (line[0] + line[1]).div_int(2);
            assert!((mid - gpos).length() < Fx::from_int(1), "{mid:?} {gpos:?}");
            return (line[1] - line[0]).length();
        }
        steps(&mut w, 1);
    }
    panic!("no gun pit ordered in 60 s");
}

/// `ai.guns.pit_half_m` 2 -> 4: the gun job's pit line is 8 m, twice the
/// default's. Control: the default 2 orders a 4 m line.
#[test]
fn pit_half_m_doubles_the_gun_pit_line() {
    let near = |a: Fx, m: i32| (a - Fx::from_int(m)).abs() < Fx::from_milli(50);
    let def = pit_line(None);
    assert!(near(def, 4), "control: 4 m, got {def:?}");
    let wide = pit_line(Some(4));
    assert!(near(wide, 8), "pit_half_m 4: 8 m, got {wide:?}");
}

/// `ai.mortar.still_ms` in ticks (`still_ms * hz / 1000`, 90 at 30 Hz): a
/// seen enemy man still for 90 ticks counts as still with the default
/// 3000 ms and not with 3100 ms (93 ticks); still for 93 ticks he counts
/// with 3100 ms too. A tick rate of 20 Hz makes 3000 ms 60 ticks.
#[test]
fn still_ms_converts_to_ticks_at_the_tick_rate() {
    let still = |ms: Option<u32>, hz: Option<u32>, ticks: u16| {
        let mut w = flat_world_with(1, |s| {
            s.players[0].is_ai = true;
            if let Some(v) = ms {
                s.rules.ai.mortar.still_ms = v;
            }
            if let Some(h) = hz {
                s.tick_hz = h;
            }
        });
        let enemy = spawn(&mut w, 1, "ww2:usa_rifle_squad", 350, 500);
        steps(&mut w, 2);
        let man = members(&w, enemy)[0];
        w.edit_soldier(man, |_, c| {
            c.seen_by = 1;
            c.still = ticks;
        });
        let g = w.game().unwrap();
        let mut a = g.ai[0].clone().unwrap();
        let known = g.test_known_still(
            &mut a,
            PlayerId(0),
            &w.state.entities,
            &w.state.terrain,
            w.tick(),
        );
        known.iter().find(|k| k.0 == man).expect("seen").1
    };
    assert!(still(None, None, 90), "default: 90 ticks is still");
    assert!(!still(None, None, 89), "default: 89 ticks is not");
    assert!(!still(Some(3100), None, 90), "3100 ms: 90 ticks is not");
    assert!(still(Some(3100), None, 93), "3100 ms: 93 ticks is");
    assert!(still(None, Some(20), 60), "20 Hz: 60 ticks is still");
    assert!(!still(None, Some(20), 59), "20 Hz: 59 ticks is not");
}
