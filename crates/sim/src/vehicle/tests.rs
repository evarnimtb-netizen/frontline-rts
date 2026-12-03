//! Vehicle unit tests.

use super::*;
use crate::terrain::TerrainKind;
use frontline_content::{Difficulty, MatchRequest, ModDefs};

fn setup() -> MatchSetup {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../mods/ww2");
    let mut defs = ModDefs::load(&root).unwrap();
    let rules = defs
        .add_rules_override(&root.join("tests/rules_test_unlock.toml"))
        .unwrap();
    let mut req = MatchRequest::skirmish(1, "ww2:germany", "ww2:usa", Difficulty::Normal);
    req.rules = rules;
    defs.resolve(&req).unwrap()
}

/// A Panzer IV on flat 256 m ground at (100, 100) heading east.
struct Rig {
    s: MatchSetup,
    terrain: Heightfield,
    block: BlockLayer,
    geo: Geo,
    vs: VehicleState,
    t: Transform,
    vel: Velocity,
}

impl Rig {
    fn new() -> Rig {
        // The tank at index 0: the list is sorted by id, trucks first.
        let mut s = setup();
        let pz = s
            .vehicles
            .iter()
            .position(|v| v.id == "ww2:ger_pz4_h")
            .expect("the Panzer IV");
        s.vehicles.swap(0, pz);
        let terrain = Heightfield::generate(TerrainKind::Flat, 256, 1);
        let block = BlockLayer::new(terrain.dim(), BlockLayer::ditch_dm_of(&s));
        let geo = Geo::of(&s.vehicles[0], &s.rules.vehicles.driving);
        let vs = VehicleState::new(0, &s.vehicles[0], &s.rules.vehicles);
        let mut r = Rig {
            s,
            terrain,
            block,
            geo,
            vs,
            t: Transform::default(),
            vel: Velocity::default(),
        };
        r.place(FxVec2::from_int(100, 100), Fx::ZERO);
        r
    }

    fn place(&mut self, p: FxVec2, yaw: Fx) {
        self.t.pos = p.extend(Fx::ZERO);
        self.t.yaw = yaw;
        settle(
            &self.terrain,
            &self.block,
            &self.geo,
            &mut self.vs,
            &mut self.t,
        );
    }

    fn drive(&mut self, throttle: i8, steer: i8, ticks: u32) {
        for _ in 0..ticks {
            let ctx = DriveCtx {
                terrain: &self.terrain,
                block: &self.block,
                v: &self.s.vehicles[0],
                geo: &self.geo,
                rules: &self.s.rules.vehicles,
                hz: 30,
                seed: 7,
                escape: None,
                piece_near: None,
            };
            drive(
                &ctx,
                SimId(3),
                &mut self.vs,
                &mut self.t,
                &mut self.vel,
                throttle,
                steer,
            );
            assert!(!self.on_blocked(), "a track sample on a blocked node");
        }
    }

    fn on_blocked(&self) -> bool {
        let g = sample_ground(&self.terrain, self.t.pos.xy(), self.t.yaw, &self.geo);
        g.xy.iter()
            .flatten()
            .any(|p| self.block.blocked_at(&self.terrain, *p))
    }

    fn xy(&self) -> FxVec2 {
        self.t.pos.xy()
    }

    /// A trench along `line` (the rules' profile, finished).
    fn trench(&mut self, line: &[FxVec2]) {
        let d = self.s.rules.dig.clone();
        let n = d.passes as i32;
        let len = crate::squad::polyline_length(line);
        crate::dig::stamp(&mut self.terrain, line, 1, Fx::ZERO, len, n, n, &d, 0);
    }
}

#[test]
fn drive_accelerates_turns_and_pivots() {
    let mut r = Rig::new();
    r.drive(127, 0, 90);
    // 1.5 m/s² for 3 s.
    assert!(
        (r.vs.speed - Fx::from_milli(4500)).abs() < Fx::from_milli(60),
        "{:?}",
        r.vs.speed
    );
    assert_eq!(r.t.yaw, Fx::ZERO);
    assert!(r.xy().x > Fx::from_int(106));
    r.drive(127, 0, 120);
    assert_eq!(r.vs.speed, Fx::from_int(6), "top speed");
    // Braking at 4 m/s²: 1.5 s to stand.
    r.drive(0, 0, 46);
    assert_eq!(r.vs.speed, Fx::ZERO);
    // Pivot: 30°/s on the spot.
    let at = r.xy();
    r.drive(0, 127, 30);
    assert_eq!(r.xy(), at);
    assert!(
        (r.t.yaw - deg(30)).abs() < Fx::from_milli(10),
        "{:?}",
        r.t.yaw
    );
    // Reverse at most 2 m/s.
    r.drive(-127, 0, 90);
    assert_eq!(r.vs.speed, Fx::from_int(-2));
    assert!(r.vel.lin.dot(yaw_dir(r.t.yaw)) < Fx::ZERO);
}

#[test]
fn immobile_vehicles_do_not_move() {
    let mut r = Rig::new();
    let at = r.xy();
    r.vs.seats[0].hp = 0; // driver
    r.drive(127, 127, 30);
    assert_eq!(r.xy(), at);
    assert_eq!(r.t.yaw, Fx::ZERO);
    r.vs.seats[0].hp = 100;
    r.vs.components[ComponentKind::TrackLeft.index()] = 0;
    r.drive(127, 0, 30);
    assert_eq!(r.xy(), at);
    r.vs.components[ComponentKind::TrackLeft.index()] = 100;
    r.vs.bog = 10;
    r.drive(127, 0, 10);
    assert_eq!(r.xy(), at);
    assert_eq!(r.vs.bog, 0);
    r.drive(127, 0, 10);
    assert!(r.xy().x > at.x, "free again");
    // A damaged engine halves top speed; a wounded driver 80 %.
    let mut r = Rig::new();
    r.vs.components[ComponentKind::Engine.index()] = 40;
    r.vs.seats[0].hp = 40;
    r.drive(127, 0, 200);
    assert_eq!(r.vs.speed, Fx::from_int(6).mul_int(50 * 80).div_int(10_000));
    // S3b: a damaged transmission (under half its HP) halves top speed
    // too; destroyed, it immobilises.
    let mut r = Rig::new();
    r.vs.components[ComponentKind::Transmission.index()] = 49;
    r.drive(127, 0, 200);
    assert_eq!(r.vs.speed, Fx::from_int(3));
    let mut r = Rig::new();
    let at = r.xy();
    r.vs.components[ComponentKind::Transmission.index()] = 0;
    assert!(r.vs.immobilised(&r.s.vehicles[0]));
    r.drive(127, 0, 30);
    assert_eq!(r.xy(), at);
}

#[test]
fn the_barrel_box_follows_the_gun() {
    let r = Rig::new();
    let m = r.s.vehicles[0].main_gun().unwrap();
    let mut vs = r.vs.clone();
    let f = frame_of(SimId(1), PlayerId(0), &r.t, &vs, &r.geo);
    // Along the hull axis (east), from the turret front to the muzzle.
    let muzzle = crate::gunnery::main_muzzle(&f, &vs, m);
    let tip = f.barrel.center + f.barrel.axes.x * f.barrel.half.x;
    assert!(
        (tip - muzzle).length() < Fx::from_milli(5),
        "{tip:?} {muzzle:?}"
    );
    assert_eq!(f.barrel.half.x, Fx::from(m.barrel_length).div_int(2));
    // Turned 90° and elevated 10°: the box turns with the gun.
    vs.turret_yaw = Fx::FRAC_PI_2;
    vs.gun_pitch = crate::armour::deg(10);
    let f = frame_of(SimId(1), PlayerId(0), &r.t, &vs, &r.geo);
    let muzzle = crate::gunnery::main_muzzle(&f, &vs, m);
    let tip = f.barrel.center + f.barrel.axes.x * f.barrel.half.x;
    assert!(
        (tip - muzzle).length() < Fx::from_milli(5),
        "{tip:?} {muzzle:?}"
    );
    assert!(f.barrel.axes.x.y > Fx::from_milli(950) && f.barrel.axes.x.z > Fx::ZERO);
}

#[test]
fn drive_refuses_blocked_ground_and_a_footprint_on_it_is_immobile() {
    let mut r = Rig::new();
    // A wreck footprint across the way at x = 130.
    let wreck = Footprint {
        center: FxVec2::from_int(130, 100),
        fwd: FxVec2::new(Fx::ZERO, Fx::ONE),
        half_x: Fx::from_int(3),
        half_y: Fx::from_int(1),
    };
    r.block.mark_all();
    r.block
        .update(&r.terrain, &[], &[wreck], &[], &r.s.rules.vehicles.path);
    assert!(r.block.blocked_at(&r.terrain, FxVec2::from_int(130, 100)));
    // Full throttle into it for 10 s: stops short (`drive` asserts no
    // sample is ever on a blocked node).
    r.drive(127, 0, 300);
    assert!(r.xy().x < Fx::from_int(124), "{:?}", r.xy());
    assert_eq!(r.vs.speed, Fx::ZERO);
    // Nose against it, a pivot would swing a front corner in; backing
    // off first frees it.
    r.drive(-127, 0, 30);
    r.drive(0, 127, 30);
    assert!(r.t.yaw > deg(20));
    // Ground that becomes blocked under it: immobile until it opens.
    let mut r = Rig::new();
    let under = Footprint {
        center: r.xy(),
        ..wreck
    };
    r.block.mark_all();
    r.block
        .update(&r.terrain, &[], &[under], &[], &r.s.rules.vehicles.path);
    let at = r.xy();
    let ctx_drive = |r: &mut Rig| {
        let ctx = DriveCtx {
            terrain: &r.terrain,
            block: &r.block,
            v: &r.s.vehicles[0],
            geo: &r.geo,
            rules: &r.s.rules.vehicles,
            hz: 30,
            seed: 7,
            escape: None,
            piece_near: None,
        };
        drive(&ctx, SimId(3), &mut r.vs, &mut r.t, &mut r.vel, 127, 0);
    };
    for _ in 0..30 {
        ctx_drive(&mut r);
    }
    assert!(r.vs.on_blocked);
    assert_eq!(r.xy(), at);
    r.block.mark_all();
    r.block
        .update(&r.terrain, &[], &[], &[], &r.s.rules.vehicles.path);
    for _ in 0..30 {
        ctx_drive(&mut r);
    }
    assert!(!r.vs.on_blocked);
    assert!(r.xy().x > at.x);
}

#[test]
fn slopes_slow_and_steep_ones_stop_a_climb() {
    // A 40 % ramp from x = 120 to 160, then a 70 % wall from x = 200.
    let mut r = Rig::new();
    r.terrain.edit_heights_for_test(|gx, _, h| {
        let x = gx as i32 * SPACING_M;
        *h = if x <= 120 {
            Fx::ZERO
        } else if x <= 160 {
            Fx::from_int(x - 120).mul_int(40).div_int(100)
        } else if x <= 200 {
            Fx::from_int(16)
        } else {
            Fx::from_int(16) + Fx::from_int(x - 200).mul_int(70).div_int(100)
        };
    });
    r.place(FxVec2::from_int(100, 100), Fx::ZERO);
    let mut slowest = Fx::from_int(10);
    for _ in 0..30 * 40 {
        r.drive(127, 0, 1);
        let x = r.xy().x;
        if x > Fx::from_int(135) && x < Fx::from_int(150) {
            slowest = slowest.min(r.vs.speed);
        }
    }
    // 40 % of 50 %: 100 − 70·0.8 = 44 % of 6 m/s, about 2.6 m/s.
    assert!(
        slowest < Fx::from_int(3) && slowest > Fx::from_int(2),
        "{slowest:?}"
    );
    assert!(r.vs.pitch.abs() <= deg(r.s.rules.vehicles.driving.max_tilt_deg as i32));
    assert!(
        r.xy().x > Fx::from_int(160),
        "climbed the ramp: {:?}",
        r.xy()
    );
    assert!(
        r.xy().x < Fx::from_int(206),
        "stopped at the wall: {:?}",
        r.xy()
    );
}

#[test]
fn pose_bridges_narrow_ditches_and_follows_slopes() {
    let mut r = Rig::new();
    // A 1.6 m wide trench under the middle of the hull, across it.
    r.trench(&[FxVec2::from_int(100, 80), FxVec2::from_int(100, 120)]);
    r.place(FxVec2::from_int(100, 100), Fx::ZERO);
    // A nose dive would be about 29°; it rests on the edges (or the
    // parapet just behind the trench).
    assert!(r.vs.pitch.abs() < deg(5), "no nose dive: {:?}", r.vs.pitch);
    assert!(r.t.pos.z > -Fx::from_milli(50), "{:?}", r.t.pos.z);
    // Rear on flat ground, front up a 25 % slope: nose up.
    let mut r = Rig::new();
    r.terrain.edit_heights_for_test(|gx, _, h| {
        let x = gx as i32 * SPACING_M;
        *h = Fx::from_int((x - 100).max(0)).div_int(4);
    });
    r.place(FxVec2::from_int(100, 100), Fx::ZERO);
    assert!(
        r.vs.pitch > deg(5) && r.vs.pitch < deg(14),
        "{:?}",
        r.vs.pitch
    );
    // Heading north across the same slope: rolled, left side down
    // (the left is west, lower).
    r.place(FxVec2::from_int(120, 100), Fx::FRAC_PI_2);
    assert!(r.vs.roll < -deg(5), "{:?}", r.vs.roll);
    assert!(r.vs.pitch.abs() < deg(1));
}

#[test]
fn a_trench_crossing_rolls_the_bog_once() {
    let mut r = Rig::new();
    r.s.vehicles[0].mobility.bog_pct = 100;
    r.s.vehicles[0].mobility.unbog_ticks = [60, 60];
    r.trench(&[FxVec2::from_int(130, 60), FxVec2::from_int(130, 140)]);
    // Over the trench at full throttle: capped at 1 m/s, bogged once.
    let mut capped = false;
    let mut bogged_ticks = 0;
    for _ in 0..30 * 40 {
        r.drive(127, 0, 1);
        if r.vs.crossing {
            capped |= r.vs.speed <= Fx::ONE && r.vs.speed > Fx::ZERO;
        }
        bogged_ticks += (r.vs.bog > 0) as u32;
    }
    assert!(capped);
    assert_eq!(r.vs.crossings, 1);
    assert_eq!(bogged_ticks, 60);
    assert!(r.xy().x > Fx::from_int(140), "{:?}", r.xy());
    // Driving along a trench with the left track in it: one crossing,
    // not one per node. (A hull straddling a trench has no track
    // sample over it: no crossing at all.)
    let mut r = Rig::new();
    r.s.vehicles[0].mobility.bog_pct = 0;
    r.trench(&[FxVec2::from_int(60, 102), FxVec2::from_int(200, 102)]);
    r.place(FxVec2::from_int(70, 101), Fx::ZERO);
    r.drive(127, 0, 30 * 60);
    assert_eq!(r.vs.crossings, 1);
}

#[test]
fn push_out_moves_men_aside_but_never_one_in_a_trench_under_the_hull() {
    let mut r = Rig::new();
    r.trench(&[FxVec2::from_int(100, 60), FxVec2::from_int(100, 140)]);
    let mut ents = Entities::default();
    let mut put = |p: FxVec2, h: Fx| {
        let id = ents.spawn(EntityKind::Soldier, PlayerId(1));
        ents.transform[id.index()].pos = p.extend(r.terrain.height_at(p));
        ents.combat[id.index()].height = h;
        id
    };
    // Hull centred at (102, 100): one man in the trench at x = 100,
    // one standing in the open at x = 104 just left of the axis, one
    // right of the axis.
    let deep = put(FxVec2::from_int(100, 100), Fx::from_milli(1000));
    let open = put(
        FxVec2::new(Fx::from_int(104), Fx::from_milli(100_300)),
        Fx::from_milli(1700),
    );
    let right = put(
        FxVec2::new(Fx::from_int(103), Fx::from_milli(99_500)),
        Fx::from_milli(1700),
    );
    let mut hash = HashCache::default();
    let mut spatial = SpatialHash::new(256);
    spatial.rebuild(&ents);
    r.place(FxVec2::from_int(102, 100), Fx::ZERO);
    let f = frame_of(SimId(9), PlayerId(0), &r.t, &r.vs, &r.geo);
    let before = ents.transform[deep.index()].pos;
    push_out(
        &mut ents,
        &r.terrain,
        &spatial,
        &mut hash,
        &f,
        &r.geo,
        Fx::from_milli(300),
        &r.s.rules.vehicles.driving,
    );
    assert_eq!(
        ents.transform[deep.index()].pos,
        before,
        "spared under the hull"
    );
    let out = Fx::from_int(100) + r.geo.hull_half.y + Fx::from_milli(300);
    assert!(ents.transform[open.index()].pos.y >= out - Fx::from_milli(10));
    assert!(ents.transform[right.index()].pos.y <= Fx::from_int(200) - out + Fx::from_milli(10));
    assert_eq!(ents.transform[open.index()].pos.x, Fx::from_int(104));
}

#[test]
fn block_layer_follows_ditch_lines_wrecks_and_dirty_rects() {
    let s = setup();
    let mut terrain = Heightfield::generate(TerrainKind::Flat, 256, 1);
    let mut b = BlockLayer::new(terrain.dim(), BlockLayer::ditch_dm_of(&s));
    assert_eq!(b.ditch_dm, 19);
    // A deep cut (2.3 m) along y = 100 that is not an AT-ditch line:
    // depth alone never blocks.
    let d = s.rules.at_ditch.clone();
    let n = d.passes as i32;
    let line = vec![FxVec2::from_int(60, 100), FxVec2::from_int(90, 100)];
    crate::dig::stamp(
        &mut terrain,
        &line,
        1,
        Fx::ZERO,
        Fx::from_int(30),
        n,
        n,
        &d,
        0,
    );
    // Stacked craters on it go deeper still (additive): still open.
    for k in 0..4 {
        terrain.crater(
            FxVec2::from_int(70 + k, 100),
            Fx::from_milli(600),
            Fx::ONE,
            1,
        );
    }
    assert!(terrain.dug_dm(terrain.nearest_grid(FxVec2::from_int(72, 100)).0, 25) > 25);
    b.mark_all();
    b.update(&terrain, &[], &[], &[], &s.rules.vehicles.path);
    assert_eq!(b.blocked_count(), 0);
    // As a ditch line it blocks, dilated by a node, with a clearance band.
    b.mark_all();
    b.update(
        &terrain,
        std::slice::from_ref(&line),
        &[],
        &[],
        &s.rules.vehicles.path,
    );
    let at = |x: i32, y: i32| node_at(&terrain, FxVec2::from_int(x, y));
    assert!(b.is_blocked(at(76, 100)) && b.is_blocked(at(76, 104)));
    assert!(!b.is_blocked(at(76, 108)) && b.is_margin(at(76, 108)));
    assert!(!b.is_margin(at(76, 112)));
    // A rect update outside leaves it; one over it recomputes it.
    b.mark_rect(FxVec2::from_int(200, 200), FxVec2::from_int(210, 210));
    b.update(&terrain, &[], &[], &[], &s.rules.vehicles.path);
    assert!(b.is_blocked(at(76, 100)));
    b.mark_rect(FxVec2::from_int(70, 96), FxVec2::from_int(80, 104));
    b.update(&terrain, &[], &[], &[], &s.rules.vehicles.path);
    assert!(!b.is_blocked(at(76, 100)));
}

#[test]
fn hull_basis_is_orthonormal_and_follows_the_convention() {
    let b = Basis::hull(deg(30), deg(10), deg(-5));
    let one = Fx::ONE.raw() as i64;
    for v in [b.x, b.y, b.z] {
        let l = v.length().raw() as i64;
        assert!((l - one).abs() < 40, "{l}");
    }
    assert!(b.x.dot(b.y).abs() < Fx::from_milli(2));
    assert!(b.x.dot(b.z).abs() < Fx::from_milli(2));
    assert!(b.y.dot(b.z).abs() < Fx::from_milli(2));
    // Positive pitch raises the nose; negative roll lowers the left.
    assert!(b.x.z > Fx::ZERO);
    assert!(b.y.z < Fx::ZERO);
    // Turned basis keeps up.
    let t = b.turned(deg(90));
    assert_eq!(t.z, b.z);
    assert!((t.x - b.y).length() < Fx::from_milli(2));
}

#[test]
fn approach_is_bounded() {
    assert_eq!(approach(Fx::ZERO, Fx::ONE, Fx::HALF), Fx::HALF);
    assert_eq!(approach(Fx::ZERO, Fx::HALF, Fx::ONE), Fx::HALF);
    assert_eq!(approach(Fx::ONE, -Fx::ONE, Fx::HALF), Fx::HALF);
}

#[test]
fn near_line_measures_segment_distance() {
    let l = vec![FxVec2::from_int(10, 10), FxVec2::from_int(30, 10)];
    let r = FxVec2::from_int(2, 0).length_sq_raw();
    assert!(near_line(&l, FxVec2::from_int(20, 12), r));
    assert!(!near_line(&l, FxVec2::from_int(20, 13), r));
    assert!(near_line(&l, FxVec2::from_int(31, 11), r));
    assert!(!near_line(&l, FxVec2::from_int(33, 10), r));
}
