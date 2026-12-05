//! Combat unit tests.

use super::*;
use crate::dig::stamp;
use crate::game::Ctx;
use crate::terrain::TerrainKind;
use frontline_content::MatchSetup;

fn v(x: i32, y: i32, z: i32) -> FxVec3 {
    FxVec3::new(Fx::from_milli(x), Fx::from_milli(y), Fx::from_milli(z))
}

#[test]
fn segment_distance_matches_geometry() {
    // A horizontal segment passing 0.2 m beside a vertical capsule axis.
    let (s, d) = seg_seg(
        v(-5000, 200, 1000),
        v(10_000, 0, 0),
        v(0, 0, 0),
        v(0, 0, 1750),
    );
    assert!((s - Fx::HALF).abs() <= Fx::from_milli(2), "{s:?}");
    assert!((d - Fx::from_milli(40)).abs() <= Fx::from_milli(2), "{d:?}");
    // Passing over the top: closest to the capsule's top end.
    let (_, d) = seg_seg(
        v(-5000, 0, 2750),
        v(10_000, 0, 0),
        v(0, 0, 0),
        v(0, 0, 1750),
    );
    assert!((d - Fx::ONE).abs() <= Fx::from_milli(2), "{d:?}");
    // Parallel segments.
    let (_, d) = seg_seg(v(0, 300, 0), v(0, 0, 1000), v(0, 0, 0), v(0, 0, 1000));
    assert!((d - Fx::from_milli(90)).abs() <= Fx::from_milli(2), "{d:?}");
}

#[test]
fn fractional_fire_interval_keeps_the_rate() {
    let mut w = setup().weapons[0].clone();
    // 1200 rpm at 30 Hz: 1.5 ticks, so 1, 2, 1, 2 ...
    w.interval_milli = 1500;
    let gaps: Vec<u32> = (1..=6).map(|n| interval_after(&w, n)).collect();
    assert_eq!(gaps, [1, 2, 1, 2, 1, 2]);
    // 500 rpm: 3.6 ticks; 1000 shots take exactly 3600 ticks.
    w.interval_milli = 3600;
    let total: u32 = (1..=1000).map(|n| interval_after(&w, n)).sum();
    assert_eq!(total, 3600);
    assert_eq!(interval_ceil(&w), 4);
}

#[test]
fn earliest_hit_tie_rule() {
    let h = Fx::HALF;
    assert!(box_before(Some(h), Some(h)), "box before capsule on a tie");
    assert!(box_before(Some(h), Some(h + Fx::EPSILON)));
    assert!(!box_before(Some(h + Fx::EPSILON), Some(h)));
    assert!(box_before(Some(Fx::ONE), None));
    assert!(!box_before(None, Some(h)));
    // Terrain wins a tie: the re-test includes the segment's end, so a
    // box face lying exactly on the ground surface is reached as ground.
    let t = Heightfield::generate(TerrainKind::Flat, 256, 1);
    let z = t.height_at(FxVec2::from_int(100, 100));
    let a = FxVec3::new(Fx::from_int(90), Fx::from_int(100), z + Fx::ONE);
    let b = FxVec3::new(Fx::from_int(100), Fx::from_int(100), z);
    assert_eq!(t.segment_hit_fine(a, b), Some(b));
}

#[test]
fn engage_rules_follow_the_order() {
    assert_eq!(engage(&Order::Retreat), Engage::Never);
    assert_eq!(engage(&Order::Idle), Engage::Always);
    let target = FxVec2::ZERO;
    assert_eq!(engage(&Order::Move { target }), Engage::Still);
    assert_eq!(engage(&Order::AttackMove { target }), Engage::Always);
}

fn setup() -> MatchSetup {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../mods/ww2");
    let defs = frontline_content::ModDefs::load(&root).unwrap();
    let req = frontline_content::MatchRequest::skirmish(
        1,
        "ww2:germany",
        "ww2:usa",
        frontline_content::Difficulty::Normal,
    );
    let mut s = defs.resolve(&req).unwrap();
    // S12b Build C: these tests were written before wounds (S12 off).
    s.s12_off();
    s.s13_off();
    s
}

/// Flat ground at height 0 with one US rifle squad (player 1).
struct Rig {
    game: MatchState,
    ents: Entities,
    terrain: Heightfield,
    hash: HashCache,
    spatial: SpatialHash,
    squad: SquadId,
}

/// A trench along x = 500 from y = 480 to 520, parapet to the east.
const TRENCH_X: i32 = 500;

fn rig(trench: bool) -> Rig {
    let setup = setup();
    let mut terrain = Heightfield::generate(TerrainKind::Flat, setup.map.size_m, 1);
    if trench {
        let line = [
            FxVec2::from_int(TRENCH_X, 480),
            FxVec2::from_int(TRENCH_X, 520),
        ];
        stamp(
            &mut terrain,
            &line,
            -1,
            Fx::ZERO,
            Fx::from_int(40),
            8,
            8,
            &setup.rules.dig,
            0,
        );
    }
    let ty = setup.squad_type_index("ww2:usa_rifle_squad").unwrap();
    let mut game = MatchState::new(setup);
    let mut ents = Entities::default();
    let mut hash = HashCache::default();
    let mut ctx = Ctx {
        ents: &mut ents,
        terrain: &terrain,
        hash: &mut hash,
        tick: 0,
    };
    let squad = game.spawn_squad(&mut ctx, PlayerId(1), ty);
    let spatial = SpatialHash::new(game.setup().map.size_m);
    Rig {
        game,
        ents,
        terrain,
        hash,
        spatial,
        squad,
    }
}

impl Rig {
    fn members(&self) -> Vec<SimId> {
        self.game.squad(self.squad).unwrap().members.clone()
    }

    /// Puts member `k` at `(x, y)` on the surface and runs the status
    /// stage once (stance, capsule heights).
    fn put(&mut self, k: usize, x: i32, y: i32) -> SimId {
        let id = self.members()[k];
        let xy = FxVec2::from_int(x, y);
        self.ents.transform[id.index()].pos = xy.extend(self.terrain.height_at(xy));
        self.ents.transform[id.index()].yaw = Fx::PI;
        id
    }

    fn status(&mut self) {
        let ctx = StatusCtx {
            kind: &self.ents.kind,
            transform: &self.ents.transform,
            velocity: &self.ents.velocity,
            weapon: &self.ents.weapon,
            squad: &self.ents.squad,
            unit: &self.ents.unit,
            kit: &self.ents.kit,
            game: &self.game,
            terrain: &self.terrain,
        };
        let mut gone = Vec::new();
        status(0, &ctx, &mut self.ents.combat, &mut gone);
        self.spatial.rebuild(&self.ents);
    }

    /// Flies one exactly aimed rifle round (player 0) from `from` at
    /// `aim`; returns what it struck.
    fn shoot(&self, from: FxVec3, aim: FxVec3) -> (ProjectileEnd, Vec<BallisticEvent>) {
        let setup = self.game.setup();
        let kar = setup
            .weapons
            .iter()
            .position(|w| w.id == "ww2:kar98k")
            .unwrap();
        let w = &setup.weapons[kar];
        let mut rng = RngStream::new(1, 0, SimId(0), Purpose::AIM);
        let vel = shot_velocity(from, aim, w.muzzle_speed.into(), Fx::ZERO, &mut rng);
        let mut slots = vec![Some(Projectile {
            pos: from,
            vel,
            owner: SimId(9999),
            drag: Fx::ZERO,
            ttl: round_ttl(w),
            weapon: kar as u16,
            player: 0,
            ammo: crate::projectile::NO_AMMO,
            origin: from,
            mission: 0,
        })];
        let ctx = FlightCtx {
            ents: &self.ents,
            spatial: &self.spatial,
            terrain: &self.terrain,
            weapons: &setup.weapons,
            near_miss: setup.rules.combat.near_miss.into(),
            body: &setup.rules.combat.body,
            vehicles: None,
            armour: self.game.armour(),
            ammo: &setup.ammo,
            statics: &[],
            downed: None,
            wounds: None,
            teams: Teams::default(),
        };
        let (mut ended, mut events) = (Vec::new(), Vec::new());
        for _ in 0..60 {
            fly(0, &mut slots, &ctx, 2, &mut ended, &mut events, &mut 0);
            if let Some(&(_, end)) = ended.first() {
                return (end, events);
            }
        }
        panic!("round never ended");
    }

    fn burst(&mut self, at: FxVec2) {
        let mortar = self
            .game
            .setup()
            .weapons
            .iter()
            .position(|w| w.he.is_some())
            .unwrap() as u16;
        let pos = at.extend(self.terrain.height_at(at));
        let mut stats = Stats::default();
        let mut ctx = DamageCtx {
            strikes: &[],
            ents: &mut self.ents,
            terrain: &mut self.terrain,
            spatial: &self.spatial,
            hash: &mut self.hash,
            stats: &mut stats,
            seed: 1,
            tick: 1,
            fallen: Vec::new(),
            ff_dead: Vec::new(),
            ff_hit: Vec::new(),
            wounds: None,
            downed: None,
            teams: Teams::default(),
        };
        let ev = [BallisticEvent {
            weapon: mortar,
            player: 0,
            ammo: NO_AMMO,
            slot: 0,
            shooter: SimId(0),
            blow: Blow::Burst(pos),
            mission: 0,
            origin: None,
        }];
        self.game.apply_blows(
            &mut ctx,
            &ev,
            &mut Vec::new(),
            &mut Vec::new(),
            &mut Vec::new(),
        );
    }

    fn hp(&self, id: SimId) -> u16 {
        self.ents.combat[id.index()].hp
    }
}

#[test]
fn trench_lip_stops_rounds_until_the_man_rises_to_fire() {
    let mut r = rig(true);
    let man = r.put(0, TRENCH_X, 500);
    r.status();
    let c = r.ents.combat[man.index()];
    assert!(c.in_trench && c.stance == Stance::Crouch, "{c:?}");
    let pos = r.ents.transform[man.index()].pos;
    let depth = Fx::from(r.game.setup().rules.dig.depth);
    assert_eq!(pos.z, -depth, "on the trench floor");
    // A rifleman 100 m east (the parapet side), lying on the ground.
    let muzzle = v((TRENCH_X + 100) * 1000, 500_000, 250);
    // Crouched: head below the ground (0.6 m at the 1.8 m depth). The lip takes the round.
    let (end, ev) = r.shoot(
        muzzle,
        aim_point(pos, &c, &r.game.setup().rules.combat.body.clone()),
    );
    assert_eq!(end, ProjectileEnd::GroundHit, "{ev:?}");
    assert!(!ev.iter().any(|e| matches!(e.blow, Blow::Hit(..))));
    // He rises to fire: 0.3 m above the parapet, and only that shows.
    r.ents.combat[man.index()].target = Some(SimId(9999));
    r.status();
    let c = r.ents.combat[man.index()];
    assert_eq!(c.stance, Stance::Stand);
    let top = pos.z + c.height;
    // Parapet 0.3 m, plus 0.3 m exposed.
    assert!(
        (top - Fx::from_milli(600)).abs() <= Fx::from_milli(1),
        "{top:?}"
    );
    let (end, ev) = r.shoot(
        muzzle,
        aim_point(pos, &c, &r.game.setup().rules.combat.body.clone()),
    );
    assert_eq!(end, ProjectileEnd::SoldierHit);
    assert_eq!(
        ev.last().unwrap().blow,
        Blow::Hit(man, crate::wounds::ZONE_TORSO)
    );
    // His chest is still behind the parapet.
    let chest = FxVec3::new(pos.x, pos.y, Fx::from_milli(100));
    let (end, _) = r.shoot(muzzle, chest);
    assert_eq!(end, ProjectileEnd::GroundHit);
    // The same man standing in the open is hit in the chest.
    let mut open = rig(false);
    let man = open.put(0, TRENCH_X, 500);
    open.status();
    let chest = FxVec3::new(pos.x, pos.y, Fx::from_milli(1100));
    let (end, ev) = open.shoot(muzzle, chest);
    assert_eq!(end, ProjectileEnd::SoldierHit);
    assert_eq!(
        ev.last().unwrap().blow,
        Blow::Hit(man, crate::wounds::ZONE_TORSO)
    );
}

#[test]
fn near_misses_suppress_and_misses_pass_by() {
    let mut r = rig(false);
    let man = r.put(0, 500, 500);
    r.status();
    // 1 m to his side at head height: a near miss, no hit.
    let muzzle = v(600_000, 501_000, 1500);
    let (end, ev) = r.shoot(muzzle, v(400_000, 501_000, 1500));
    assert_ne!(end, ProjectileEnd::SoldierHit);
    assert_eq!(
        ev.iter().filter(|e| e.blow == Blow::NearMiss(man)).count(),
        1,
        "{ev:?}"
    );
    // 3 m away: nothing.
    let (_, ev) = r.shoot(v(600_000, 503_000, 1500), v(400_000, 503_000, 1500));
    assert!(ev.is_empty(), "{ev:?}");
    // Own rounds never touch him (no friendly fire).
    let mut slots = vec![Some(Projectile {
        pos: v(510_000, 500_000, 1000),
        vel: v(-760_000, 0, 0),
        owner: SimId(9999),
        drag: Fx::ZERO,
        ttl: 60,
        weapon: 0,
        player: 1,
        ammo: crate::projectile::NO_AMMO,
        origin: FxVec3::ZERO,
        mission: 0,
    })];
    let ctx = FlightCtx {
        ents: &r.ents,
        spatial: &r.spatial,
        terrain: &r.terrain,
        weapons: &r.game.setup().weapons,
        near_miss: Fx::from_int(2),
        body: &r.game.setup().rules.combat.body,
        vehicles: None,
        armour: r.game.armour(),
        ammo: &r.game.setup().ammo,
        statics: &[],
        downed: None,
        wounds: None,
        teams: Teams::default(),
    };
    let (mut ended, mut events) = (Vec::new(), Vec::new());
    fly(0, &mut slots, &ctx, 2, &mut ended, &mut events, &mut 0);
    assert!(events.is_empty() && ended.is_empty());
}

#[test]
fn suppression_crouches_then_pins() {
    let mut r = rig(false);
    let man = r.put(0, 500, 500);
    let rules = r.game.setup().rules.combat.clone();
    let decay = rules.suppression_decay_milli;
    let check = |r: &mut Rig, points: u32, stance: Stance, pinned: bool| {
        r.ents.combat[man.index()].suppression = points * 1000 + decay;
        r.status();
        let c = r.ents.combat[man.index()];
        assert_eq!((c.stance, c.pinned), (stance, pinned), "at {points}");
        assert_eq!(c.suppression, points * 1000, "decays per tick");
    };
    check(&mut r, rules.crouch_suppression - 1, Stance::Stand, false);
    check(&mut r, rules.crouch_suppression, Stance::Crouch, false);
    check(&mut r, rules.pin_suppression - 1, Stance::Crouch, false);
    check(&mut r, rules.pin_suppression, Stance::Prone, true);
    let c = r.ents.combat[man.index()];
    assert_eq!(c.height, Fx::from_milli(rules.body.prone_mm as i32));
    // A retreating squad runs even under fire.
    r.game.squads.get_mut(&r.squad).unwrap().order = Order::Retreat;
    check(&mut r, rules.pin_suppression, Stance::Crouch, false);
    // Pinned soldiers do not move.
    r.game.squads.get_mut(&r.squad).unwrap().order = Order::Idle;
    check(&mut r, 100, Stance::Prone, true);
    let before = r.ents.transform[man.index()].pos;
    let planned = vec![FxVec2::from_int(2, 0); r.ents.len()];
    crate::systems::integrate_soldiers(
        &r.ents.kind,
        &mut r.ents.transform,
        &mut r.ents.velocity,
        &r.ents.combat,
        &planned,
        &r.terrain,
        30,
        crate::systems::BENCH_STEEP,
    );
    assert_eq!(r.ents.transform[man.index()].pos, before);
    // Near misses add the weapon's suppression; full decay takes
    // 100 / decay-per-second seconds.
    r.ents.combat[man.index()].suppression = 0;
    let mut stats = Stats::default();
    let mut ctx = DamageCtx {
        strikes: &[],
        ents: &mut r.ents,
        terrain: &mut r.terrain,
        spatial: &r.spatial,
        hash: &mut r.hash,
        stats: &mut stats,
        seed: 1,
        tick: 1,
        fallen: Vec::new(),
        ff_dead: Vec::new(),
        ff_hit: Vec::new(),
        wounds: None,
        downed: None,
        teams: Teams::default(),
    };
    let mg = r
        .game
        .setup()
        .weapons
        .iter()
        .position(|w| w.class == WeaponClass::Mg)
        .unwrap();
    let ev = BallisticEvent {
        weapon: mg as u16,
        player: 0,
        ammo: NO_AMMO,
        slot: 0,
        shooter: SimId(0),
        blow: Blow::NearMiss(man),
        mission: 0,
        origin: None,
    };
    r.game.apply_blows(
        &mut ctx,
        &[ev; 3],
        &mut Vec::new(),
        &mut Vec::new(),
        &mut Vec::new(),
    );
    let per = r.game.setup().weapons[mg].suppression;
    assert_eq!(r.ents.combat[man.index()].suppression, 3 * per * 1000);
    assert_eq!(stats.near_misses, 3);
}

impl Rig {
    /// Runs [`aim_and_fire`] once for the whole store; the requests.
    fn fire(&mut self, tick: u64) -> Vec<FireRequest> {
        let body = self.game.setup().rules.combat.body.clone();
        let (mut marks, mut mark_of) = (Vec::new(), Vec::new());
        build_marks(&self.ents, &mut marks, &mut mark_of, &body);
        let mut vmarks = Vec::new();
        build_vmarks(&self.ents, &mut vmarks);
        let ctx = FireCtx {
            kind: &self.ents.kind,
            owner: &self.ents.owner,
            transform: &self.ents.transform,
            velocity: &self.ents.velocity,
            squad: &self.ents.squad,
            unit: &self.ents.unit,
            marks: &marks,
            mark_of: &mark_of,
            vmarks: &vmarks,
            game: &self.game,
            terrain: &self.terrain,
            spatial: &self.spatial,
            seed: 1,
            tick,
        };
        let mut out = Vec::new();
        aim_and_fire(
            0,
            &ctx,
            &mut self.ents.combat,
            &mut self.ents.weapon,
            &mut self.ents.kit,
            &mut out,
            &mut Vec::new(),
        );
        out
    }
}

/// S3b B1: a man in a trench ducks at the duck threshold (scaled by
/// steadiness), stays down (no rising to the step, no fire, no throw)
/// until below the release threshold, and never ducks in the open.
#[test]
fn men_in_a_trench_duck_under_fire_until_it_slackens() {
    let mut r = rig(true);
    let man = r.put(0, TRENCH_X, 500);
    let rules = r.game.setup().rules.combat.clone();
    let (duck, release) = (
        rules.suppression.duck_points,
        rules.suppression.duck_release_points,
    );
    assert!(release < duck && duck < rules.pin_suppression);
    let decay = rules.suppression_decay_milli;
    let set = |r: &mut Rig, points: u32| {
        r.ents.combat[man.index()].suppression = points * 1000 + decay;
        r.status();
        r.ents.combat[man.index()]
    };
    // He has a target: below the threshold he rises to fire.
    r.ents.combat[man.index()].target = Some(SimId(9999));
    let c = set(&mut r, duck - 1);
    assert!(
        c.in_trench && !c.ducked && c.stance == Stance::Stand,
        "{c:?}"
    );
    let c = set(&mut r, duck);
    assert!(c.ducked && c.stance == Stance::Crouch, "{c:?}");
    assert_eq!(c.target, Some(SimId(9999)), "keeps his target");
    // Hysteresis: still down between the two thresholds.
    let c = set(&mut r, release);
    assert!(c.ducked && c.stance == Stance::Crouch);
    // Ducked: no round, no throw.
    r.ents.weapon[man.index()].cooldown = 0;
    assert!(r.fire(5).iter().all(|f| f.shooter != man));
    assert!(
        r.ents.weapon[man.index()].cooldown > 0,
        "coming up costs aim time"
    );
    let frag = r.game.can_throw(
        &r.ents,
        man,
        frontline_content::ItemKind::Frag,
        FxVec2::from_int(TRENCH_X + 20, 500),
    );
    assert!(frag.is_none());
    let c = set(&mut r, release - 1);
    assert!(!c.ducked && c.stance == Stance::Stand, "{c:?}");
    // Pinned supersedes ducked.
    let c = set(&mut r, rules.pin_suppression);
    assert!(c.pinned && !c.ducked);
    // Steadier men duck later.
    let ty = r.game.squad(r.squad).unwrap().type_idx as usize;
    r.game.setup.squad_types[ty].steadiness_pct = 200;
    let c = set(&mut r, 0);
    assert!(!c.ducked);
    let c = set(&mut r, duck * 2 - 1);
    assert!(!c.ducked, "steadiness 200 %: ducks at twice the points");
    let c = set(&mut r, duck * 2);
    assert!(c.ducked);
    // In the open nobody ducks.
    let mut open = rig(false);
    let man = open.put(0, TRENCH_X, 500);
    open.ents.combat[man.index()].suppression = 60_000;
    open.status();
    let c = open.ents.combat[man.index()];
    assert!(!c.in_trench && !c.ducked && c.stance == Stance::Crouch);
}

/// S3b B2: men on a Suppress order fire at the line with no spotted
/// target (there is no enemy at all here), within range and with a
/// clear line, and rise to the fire step in a trench to do it.
#[test]
fn suppressing_men_fire_at_the_line_without_a_target() {
    let mut r = rig(false);
    for k in 0..r.members().len() {
        r.put(k, 600, 490 + k as i32 * 3);
    }
    r.status();
    let line = [FxVec2::from_int(500, 490), FxVec2::from_int(500, 510)];
    r.game.squads.get_mut(&r.squad).unwrap().order = Order::Suppress { line };
    let men = r.members();
    for m in &men {
        r.ents.weapon[m.index()].cooldown = 0;
        r.ents.combat[m.index()].still = 1000;
    }
    let shots = r.fire(7);
    assert_eq!(shots.len(), men.len(), "every man fires");
    for f in &shots {
        // Toward the line (west), at about the line's distance.
        assert!(f.vel.x < Fx::ZERO, "{f:?}");
        assert_eq!(f.player, 1);
    }
    assert!(
        men.iter()
            .all(|m| r.ents.combat[m.index()].target.is_none())
    );
    // Out of range: nothing.
    let far = [FxVec2::from_int(100, 490), FxVec2::from_int(100, 510)];
    r.game.squads.get_mut(&r.squad).unwrap().order = Order::Suppress { line: far };
    for m in &men {
        r.ents.weapon[m.index()].cooldown = 0;
    }
    assert!(r.fire(8).is_empty());
    // In a trench a suppressing man stands on the fire step.
    let mut t = rig(true);
    let man = t.put(0, TRENCH_X, 500);
    t.game.squads.get_mut(&t.squad).unwrap().order = Order::Suppress {
        line: [FxVec2::from_int(600, 500), FxVec2::from_int(600, 500)],
    };
    t.ents.weapon[man.index()].cooldown = 0;
    t.status();
    assert_eq!(t.ents.combat[man.index()].stance, Stance::Stand);
}

#[test]
fn stance_orders_hold_unless_suppression_forces_lower() {
    let mut r = rig(false);
    let man = r.put(0, 500, 500);
    let rules = r.game.setup().rules.combat.clone();
    let decay = rules.suppression_decay_milli;
    let check = |r: &mut Rig, order: StanceOrder, points: u32, want: Stance| {
        r.ents.unit[man.index()].stance = order;
        r.ents.combat[man.index()].suppression = points * 1000 + decay;
        r.status();
        let c = r.ents.combat[man.index()];
        assert_eq!(c.stance, want, "{order:?} at {points}");
        let b = &rules.body;
        let h = match want {
            Stance::Stand => b.stand_mm,
            Stance::Crouch => b.crouch_mm,
            Stance::Prone => b.prone_mm,
        } as i32;
        assert_eq!(
            (c.height, c.fire_height),
            (Fx::from_milli(h), Fx::from_milli(h))
        );
    };
    let (crouch, pin) = (rules.crouch_suppression, rules.pin_suppression);
    use Stance as S;
    use StanceOrder as O;
    for (order, calm, shaken, pinned) in [
        (O::Auto, S::Stand, S::Crouch, S::Prone),
        (O::Stand, S::Stand, S::Crouch, S::Prone),
        (O::Crouch, S::Crouch, S::Crouch, S::Prone),
        (O::Prone, S::Prone, S::Prone, S::Prone),
    ] {
        check(&mut r, order, 0, calm);
        check(&mut r, order, crouch, shaken);
        check(&mut r, order, pin, pinned);
    }
    // An ordered stance beats the set-up MG's automatic prone.
    let mg = r
        .game
        .setup()
        .squad_types
        .iter()
        .position(|t| r.game.setup().weapons[t.weapon as usize].class == WeaponClass::Mg)
        .unwrap();
    r.game.squads.get_mut(&r.squad).unwrap().type_idx = mg as u16;
    // S4: the man carries the MG himself (`Kit::weapon`).
    r.ents.kit[man.index()].weapon = r.game.setup().squad_types[mg].weapon;
    r.ents.combat[man.index()].still = u16::MAX;
    check(&mut r, O::Auto, 0, S::Prone);
    check(&mut r, O::Crouch, 0, S::Crouch);
}

#[test]
fn stance_orders_in_a_trench_still_crouch_and_rise_to_fire() {
    let mut r = rig(true);
    let man = r.put(0, TRENCH_X, 500);
    for order in [
        StanceOrder::Auto,
        StanceOrder::Stand,
        StanceOrder::Crouch,
        StanceOrder::Prone,
    ] {
        r.ents.unit[man.index()].stance = order;
        r.ents.combat[man.index()].target = None;
        r.status();
        let low = r.ents.combat[man.index()];
        let want = if order == StanceOrder::Prone {
            Stance::Prone
        } else {
            Stance::Crouch
        };
        assert!(low.in_trench && low.stance == want, "{order:?}: {low:?}");
        // Below the lip: near misses count half.
        assert!(covered(&low), "{order:?}");
        // Rises to the fire step to shoot, whatever the order.
        r.ents.combat[man.index()].target = Some(SimId(9999));
        r.status();
        let up = r.ents.combat[man.index()];
        assert_eq!(up.stance, Stance::Stand, "{order:?}");
        assert_eq!(up.height, low.fire_height, "{order:?}");
        assert_eq!(up.height, up.fire_height);
    }
}

#[test]
fn trench_walls_stop_blast_damage_except_near_direct_hits() {
    // Men crouched on the floor; bursts 3 m to either side of the
    // trench line (inside the lethal radius) do no damage.
    let mut r = rig(true);
    let a = r.put(0, TRENCH_X, 495);
    let b = r.put(1, TRENCH_X, 505);
    r.status();
    assert!(r.ents.combat[a.index()].in_trench);
    r.burst(FxVec2::from_int(TRENCH_X + 3, 495));
    r.burst(FxVec2::from_int(TRENCH_X - 3, 505));
    assert_eq!((r.hp(a), r.hp(b)), (100, 100));
    // Suppressed though (halved behind earth).
    assert!(r.ents.combat[a.index()].suppression > 0);
    // A shell in the trench, 2 m along it from a: lethal.
    r.burst(FxVec2::from_int(TRENCH_X, 497));
    assert_eq!(r.ents.kind[a.index()], EntityKind::Corpse);
    assert_eq!(r.game.players[1].losses, 1);
    assert_eq!(r.game.players[0].kills, 1);
    assert!(!r.game.squad(r.squad).unwrap().members.contains(&a));
    // In the open the same 3 m burst kills.
    let mut open = rig(false);
    let a = open.put(0, TRENCH_X, 495);
    open.status();
    open.burst(FxVec2::from_int(TRENCH_X + 3, 495));
    assert_eq!(open.ents.kind[a.index()], EntityKind::Corpse);
    // Each burst leaves a crater.
    assert!(open.terrain.height_at(FxVec2::from_int(TRENCH_X + 3, 495)) < Fx::from_milli(-300));
}

#[test]
fn last_man_down_deletes_the_squad() {
    let mut r = rig(false);
    let n = r.members().len();
    for k in 0..n {
        r.put(k, 500 + k as i32, 500);
    }
    r.status();
    // S3b: fragments, not a radius: men in a line shield each other,
    // so it takes a few bursts at points along the line.
    for k in 0..40 {
        if r.game.squad(r.squad).is_none() {
            break;
        }
        r.burst(FxVec2::from_int(500 + (k % n as i32), 501));
    }
    assert!(r.game.squad(r.squad).is_none());
    assert_eq!(r.game.players[1].losses, n as u32);
    assert!(r.ents.soldiers().next().is_none());
    // Corpses count down and are reported for removal.
    let corpse_ticks = r.game.setup().rules.combat.corpse_ticks;
    let mut gone = Vec::new();
    for _ in 0..corpse_ticks {
        let ctx = StatusCtx {
            kind: &r.ents.kind,
            transform: &r.ents.transform,
            velocity: &r.ents.velocity,
            weapon: &r.ents.weapon,
            squad: &r.ents.squad,
            unit: &r.ents.unit,
            kit: &r.ents.kit,
            game: &r.game,
            terrain: &r.terrain,
        };
        status(0, &ctx, &mut r.ents.combat, &mut gone);
    }
    assert_eq!(gone.len(), n);
}
