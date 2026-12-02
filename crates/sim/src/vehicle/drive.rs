//! Vehicles, drive: one driving step and settling on the ground.

use super::*;

// ---------------------------------------------------------------- drive --

/// Read-only inputs of [`drive`].
pub struct DriveCtx<'a> {
    pub terrain: &'a Heightfield,
    pub block: &'a BlockLayer,
    pub v: &'a VehicleSetup,
    pub geo: &'a Geo,
    pub rules: &'a VehicleRulesSetup,
    pub hz: u32,
    pub seed: u64,
    /// S10b review R15: the vehicle stands on nodes blocked near an
    /// obstacle piece (this one's centre, the nearest): it may move as long
    /// as no more of its track samples lie on blocked nodes than now, or
    /// its track samples' mean does not come nearer the piece (it can turn
    /// and drive out, not on through).
    pub escape: Option<FxVec2>,
    /// S10b-ai Build E (item 3): the nearest obstacle piece's centre within
    /// reach. A tracked hull whose turning step is refused may then still
    /// roll straight on if that takes its track samples' mean farther from
    /// the piece and every track sample on a blocked node is on a piece-only
    /// node (a hull wedged beside a piece, its tail on the edge of the
    /// piece's node, drives clear before it turns). None with no pieces on
    /// the map, so play without obstacles is unchanged.
    pub piece_near: Option<FxVec2>,
}

/// Steps vehicle `id` one tick with the §5.12.3 inputs (see the module
/// docs): `throttle` and `steer` in −127..=127 (−128 counts as −127),
/// positive throttle forward, positive steer counter-clockwise. Writes the
/// pose, the speed, the planar velocity and the ground flags. Returns
/// whether the hull moved or turned.
pub fn drive(
    ctx: &DriveCtx,
    id: SimId,
    vs: &mut VehicleState,
    t: &mut Transform,
    vel: &mut Velocity,
    throttle: i8,
    steer: i8,
) -> bool {
    let (v, m, r) = (ctx.v, &ctx.v.mobility, ctx.rules);
    let hz = ctx.hz.max(1) as i32;
    let throttle = (throttle as i32).max(-127);
    let steer = (steer as i32).max(-127);
    // S10b review R15: on blocked ground beside an obstacle it may still
    // drive out (the `escape` rule below), so only the other causes hold it.
    let immobile = if ctx.escape.is_some() {
        vs.wreck_tick.is_some()
            || vs.abandoned.is_some()
            || vs.bog > 0
            || vs.repairing.is_some()
            || vs.immobilised(v)
    } else {
        vs.immobile(v)
    };
    let on_blocked = |g: &Ground| {
        g.xy.iter()
            .flatten()
            .filter(|p| ctx.block.blocked_at(ctx.terrain, **p))
            .count()
    };
    // The track samples' mean, squared distance to the piece (raw).
    let away = |g: &Ground, c: FxVec2| {
        let mut sum = FxVec2::ZERO;
        g.xy.iter().flatten().for_each(|p| sum += *p - c);
        sum.div_int((2 * TRACK_SAMPLES) as i32).length_sq_raw()
    };
    let (held, held_d) = match ctx.escape {
        Some(c) => {
            let g0 = sample_ground(ctx.terrain, t.pos.xy(), t.yaw, ctx.geo);
            (on_blocked(&g0), away(&g0, c))
        }
        None => (0, 0),
    };
    if vs.bog > 0 {
        vs.bog -= 1;
    }

    // Speed limits (percent of the def's speeds).
    let mut pct: i64 = 100;
    let grade = grade_pct(vs.pitch) as i64;
    let max_slope = m.max_slope_pct.max(1) as i64;
    pct = pct * (100 - m.slope_loss_pct as i64 * grade.min(max_slope) / max_slope) / 100;
    let xy = t.pos.xy();
    // S16a (R1): on a road node the cap is the road factor of the def's
    // speed (applied with the other caps below), and woods do not slow,
    // whatever the factor (100 for a gun, or a road_speed_pct of 100), as
    // R3 skips the woods cost on every road node.
    let (road_f, road_r) = road_factors(r, m, ctx.terrain, xy);
    if !on_road(r, ctx.terrain, xy) && ctx.terrain.woods_at(xy) {
        pct = pct * m.woods_speed_pct as i64 / 100;
    }
    let driver = vs.seat(v, SeatRole::Driver).map_or(0, |s| s.hp as u32);
    // S9: a pushed gun has no driver or engine (parts a def lacks read 0);
    // a tow with a gun on its hitch is slower.
    if !v.served() {
        if driver < r.wounded_hp {
            pct = pct * 80 / 100;
        }
        if (vs.component(ComponentKind::Engine) as u32) < 50 {
            pct = pct * 50 / 100;
        }
    }
    if vs.towing.is_some()
        && let Some(t) = &v.tow
    {
        pct = pct * t.towed_speed_pct as i64 / 100;
    }
    // S3b: a damaged transmission (below half its HP) halves speed too.
    let gearbox = v
        .components
        .get(ComponentKind::Transmission.index())
        .map_or(0, |c| c.hp);
    if (vs.component(ComponentKind::Transmission) as u32) * 2 < gearbox {
        pct = pct * 50 / 100;
    }
    // Off a road both factors are 100, so `pct * 100 / 100` is `pct`.
    let scale = |s: Fx, road: i64| s.mul_int((pct * road / 100) as i32).div_int(100);
    let mut max_f = scale(m.speed.into(), road_f as i64);
    let mut max_r = scale(m.reverse.into(), road_r as i64);
    if vs.crossing {
        let cap: Fx = r.crossing_speed.into();
        max_f = max_f.min(cap);
        max_r = max_r.min(cap);
    }
    let target = if immobile {
        Fx::ZERO
    } else if throttle >= 0 {
        max_f.mul_int(throttle).div_int(127)
    } else {
        -max_r.mul_int(-throttle).div_int(127)
    };

    // Speed: accelerate away from zero, brake toward it.
    let accel = Fx::from(m.accel).div_int(hz);
    let brake = Fx::from(m.brake).div_int(hz);
    let s0 = vs.speed;
    let speed = if immobile {
        Fx::ZERO
    } else if target > s0 {
        approach(s0, target, if s0 >= Fx::ZERO { accel } else { brake })
    } else {
        approach(s0, target, if s0 > Fx::ZERO { brake } else { accel })
    };
    let wheeled = m.kind == MobilityKind::Wheeled;
    let turn = if immobile {
        Fx::ZERO
    } else if wheeled {
        // S8b (6.8): a bicycle: the yaw rate is speed over radius, so no
        // turn at a standstill, and reversing turns the other way.
        speed
            .div(m.turn_radius.into())
            .mul_int(steer)
            .div_int(127)
            .div_int(hz)
    } else {
        deg(m.turn_deg_s).mul_int(steer).div_int(127).div_int(hz)
    };

    // Candidate pose; refused steps fall back to turning only (S8b: not a
    // wheeled vehicle, which cannot turn without rolling), then to
    // standing still.
    let yaw0 = t.yaw;
    let yaw1 = (yaw0 + turn).wrap_angle();
    let step = yaw_dir(yaw1) * speed.div_int(hz);
    let ok = |g: &Ground| {
        let gp = ground_pose(g, ctx.geo);
        let free = if let Some(c) = ctx.escape {
            on_blocked(g) <= held || away(g, c) >= held_d
        } else {
            !blocked(ctx, g)
        };
        free && !(grade_pct(gp.pitch) > m.max_slope_pct && gp.pitch.abs() > vs.pitch.abs())
    };
    let moving = step != FxVec2::ZERO;
    let turning = yaw1 != yaw0;
    let speed0 = speed;
    let (mut xy1, mut yaw, mut speed) = (ctx.terrain.clamp(xy + step), yaw1, speed);
    let mut g = sample_ground(ctx.terrain, xy1, yaw, ctx.geo);
    if (moving || turning) && !ok(&g) {
        speed = Fx::ZERO;
        xy1 = xy;
        g = sample_ground(ctx.terrain, xy1, yaw, ctx.geo);
        if wheeled || !(turning && ok(&g)) {
            yaw = yaw0;
            g = sample_ground(ctx.terrain, xy1, yaw, ctx.geo);
            if let Some(c) = ctx.piece_near.filter(|_| moving && turning && !wheeled) {
                let xy2 = ctx.terrain.clamp(xy + yaw_dir(yaw0) * speed0.div_int(hz));
                let g2 = sample_ground(ctx.terrain, xy2, yaw0, ctx.geo);
                let g0 = sample_ground(ctx.terrain, xy, yaw0, ctx.geo);
                let piece_only = g2.xy.iter().flatten().all(|p| {
                    let n = node_at(ctx.terrain, *p);
                    !ctx.block.is_blocked(n) || ctx.block.is_piece(n)
                });
                let gp = ground_pose(&g2, ctx.geo);
                let flat =
                    !(grade_pct(gp.pitch) > m.max_slope_pct && gp.pitch.abs() > vs.pitch.abs());
                if ok(&g2) || (piece_only && flat && away(&g2, c) > away(&g0, c)) {
                    (xy1, speed, g) = (xy2, speed0, g2);
                }
            }
        }
    }

    // Ground flags: blocked footprint, crossing and the bog roll.
    vs.on_blocked = blocked(ctx, &g);
    let dug: Fx = r.crossing_dug.into();
    let over = g.depth.iter().flatten().any(|d| *d >= dug);
    if over {
        if vs.clear_ticks as u32 >= r.crossing_gap_ticks {
            vs.crossings = vs.crossings.saturating_add(1);
            let mut rr = RngStream::new(ctx.seed, vs.crossings as u64, id, Purpose::BOG);
            if rr.range_i32(0, 100) < m.bog_pct as i32 {
                let [lo, hi] = m.unbog_ticks;
                vs.bog = rr.range_i32(lo as i32, hi.max(lo) as i32) as u32;
                speed = Fx::ZERO;
            }
        }
        vs.clear_ticks = 0;
    } else {
        vs.clear_ticks = vs.clear_ticks.saturating_add(1);
    }
    vs.crossing = over;

    // Pose: pitch and roll follow the ground at a limited rate.
    let gp = ground_pose(&g, ctx.geo);
    let rate = deg(r.driving.tilt_rate_deg_s as i32).div_int(hz);
    vs.pitch = approach(vs.pitch, gp.pitch, rate);
    vs.roll = approach(vs.roll, gp.roll, rate);
    let changed = xy1 != xy || yaw != yaw0;
    t.pos = xy1.extend(gp.z);
    t.yaw = yaw;
    vs.speed = speed;
    // S8b (6.9): how long it has stood (the optics' settle time).
    vs.still_ticks = if speed == Fx::ZERO {
        vs.still_ticks.saturating_add(1)
    } else {
        0
    };
    vel.lin = (xy1 - xy).mul_int(hz);
    vs.avg_vel = vs.avg_vel + (vel.lin - vs.avg_vel).div_int(hz);
    changed
}

/// Whether any track sample of `g` is on a blocked node.
fn blocked(ctx: &DriveCtx, g: &Ground) -> bool {
    g.xy.iter()
        .flatten()
        .any(|p| ctx.block.blocked_at(ctx.terrain, *p))
}

/// Settles a vehicle on the ground at its current pose (spawn and setup
/// tools): height, pitch and roll at once, ground flags.
pub(crate) fn settle(
    terrain: &Heightfield,
    block: &BlockLayer,
    geo: &Geo,
    vs: &mut VehicleState,
    t: &mut Transform,
) {
    let g = sample_ground(terrain, t.pos.xy(), t.yaw, geo);
    let gp = ground_pose(&g, geo);
    t.pos.z = gp.z;
    vs.pitch = gp.pitch;
    vs.roll = gp.roll;
    vs.on_blocked = g.xy.iter().flatten().any(|p| block.blocked_at(terrain, *p));
}
