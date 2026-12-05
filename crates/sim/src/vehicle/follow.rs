//! Vehicles, path following: path requests, road speed, the movement stage and push-out.

use super::*;

// ------------------------------------------------------- path following --

/// Asks for a vehicle path to `goal`; the vehicle brakes until it is
/// served. A request already queued for the squad gets the new `avoid`.
pub(crate) fn request_vehicle_path(
    sq: &mut Squad,
    id: SquadId,
    queue: &mut PathQueue,
    goal: FxVec2,
    avoid: Option<u32>,
) {
    let nav = &mut sq.nav;
    nav.phase = NavPhase::PathPending;
    nav.goal = goal;
    nav.path.clear();
    nav.next = 0;
    nav.partial = false;
    nav.slots.clear();
    nav.phase_ticks = 0;
    let q = &mut queue.queues[sq.owner.0 as usize];
    match q
        .iter_mut()
        .find(|r| matches!(r, PathReq::Vehicle { squad, .. } if *squad == id))
    {
        Some(r) => *r = PathReq::Vehicle { squad: id, avoid },
        None => q.push(PathReq::Vehicle { squad: id, avoid }),
    }
}

/// Stops a vehicle squad where it stands (arrival, Stop).
pub(crate) fn hold_vehicle(nav: &mut Nav, pos: FxVec2) {
    nav.phase = NavPhase::Holding;
    nav.path.clear();
    nav.next = 0;
    nav.partial = false;
    nav.phase_ticks = 0;
    nav.slots = vec![pos];
}

/// Whether a `Move` from a hull at `t` to `target` reverses: the target is
/// behind the hull and within `reverse_m` (the rules' `reverse_order_m`).
pub(crate) fn reverses_to(t: &Transform, target: FxVec2, reverse_m: u32) -> bool {
    let d = target - t.pos.xy();
    d.dot_raw(yaw_dir(t.yaw)) < 0
        && d.length_sq_raw() <= FxVec2::from_int(reverse_m as i32, 0).length_sq_raw()
}

/// Whether an attack-moving vehicle halts: its main gun has a target and
/// can fire at it (gunner in his seat, gun whole, a round loaded or left).
pub(crate) fn halts_to_fire(vs: &VehicleState, v: &VehicleSetup) -> bool {
    vs.target.is_some()
        && vs.manned(v, SeatRole::Gunner)
        && vs.component(ComponentKind::Gun) > 0
        && (vs.loaded.is_some() || vs.ammo.iter().any(|n| *n > 0))
}

/// S16a (R1): the forward and reverse road factors (percent) of a hull
/// at `xy`: the def's `[vehicles.road]` values on a road node with road
/// rules on, else (100, 100). Woods do not slow a hull on a road node.
pub(crate) fn road_factors(
    r: &VehicleRulesSetup,
    m: &frontline_content::vehicle::MobilitySetup,
    terrain: &Heightfield,
    xy: FxVec2,
) -> (u32, u32) {
    if on_road(r, terrain, xy) {
        (m.road_pct(&r.road), m.road_reverse_pct(&r.road))
    } else {
        (100, 100)
    }
}

/// S16a (R1): whether road rules apply to a hull centred at `xy` (road
/// rules on and a road node there).
pub(super) fn on_road(r: &VehicleRulesSetup, terrain: &Heightfield, xy: FxVec2) -> bool {
    r.road.enabled == 1 && terrain.road_at(xy)
}

/// S16a (R1): the drive controller's top speed for a hull at `xy`, forward
/// or `reverse`: the def's speed times its road factor there.
fn road_top(c: &Follow, xy: FxVec2, reverse: bool) -> Fx {
    let m = &c.v.mobility;
    let (f, r) = road_factors(c.rules, m, c.terrain, xy);
    let (s, pct): (Fx, u32) = if reverse {
        (m.reverse.into(), r)
    } else {
        (m.speed.into(), f)
    };
    if pct == 100 {
        s
    } else {
        s.mul_int(pct as i32).div_int(100)
    }
}

/// Speed cap as a throttle magnitude against the def's top speed.
fn throttle_for(cap: Fx, top: Fx) -> i32 {
    if top <= Fx::ZERO {
        return 0;
    }
    ((cap.raw() as i64 * 127) / top.raw() as i64).clamp(0, 127) as i32
}

/// The follower's re-path after it found itself stuck or its way newly
/// blocked: `(squad, goal, avoided node)`.
type Repath = (SquadId, FxVec2, Option<u32>);

impl MatchState {
    /// Movement stage, after the soldiers: every vehicle follows its path
    /// (or stands), drives one step and pushes soldiers out of its
    /// footprint, serially in ascending id. `soldiers` is this tick's
    /// soldier hash (built before the soldiers moved; queries are padded).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn move_vehicles(
        &mut self,
        ents: &mut Entities,
        terrain: &Heightfield,
        soldiers: &SpatialHash,
        soldier_r: Fx,
        hash: &mut HashCache,
        seed: u64,
        tick: u64,
        events: &mut Vec<ArmourEv>,
    ) {
        if self.vehicles.is_empty() {
            return;
        }
        let hz = self.setup.tick_hz;
        let mut repath: Vec<Repath> = Vec::new();
        let mut bogged: Vec<(SimId, u8, FxVec3)> = Vec::new();
        let escorts: Vec<(SimId, Option<Fx>)> = self
            .vehicles
            .keys()
            .map(|&id| {
                (
                    id,
                    self.push_speed(id).or_else(|| self.escort_speed(ents, id)),
                )
            })
            .collect();
        let MatchState {
            setup,
            vehicles,
            squads,
            vderived,
            teams,
            ..
        } = self;
        for (&id, vs) in vehicles.iter_mut() {
            let i = id.index();
            if ents.kind[i] != EntityKind::Vehicle {
                continue;
            }
            let v = &setup.vehicles[vs.type_idx as usize];
            let geo = &vderived.geo[vs.type_idx as usize];
            let pushed = vs
                .served
                .as_ref()
                .is_some_and(|s| s.state == GunState::Pushing);
            // S9: a gun pushed at walking pace is not "stuck".
            if pushed {
                vs.progress_at = ents.transform[i].pos.xy();
                vs.progress_ticks = 0;
            }
            let (throttle, steer) = if v.served() && !pushed {
                (0, 0)
            } else {
                match ents.squad[i].and_then(|s| squads.get_mut(&s).map(|q| (s, q))) {
                    Some((sid, sq)) => follow(
                        &Follow {
                            id,
                            sid,
                            escort: escorts
                                .binary_search_by_key(&id, |e| e.0)
                                .ok()
                                .and_then(|k| escorts[k].1),
                            ents,
                            terrain,
                            soldiers,
                            derived: vderived,
                            v,
                            geo,
                            drv: &setup.rules.vehicles.driving,
                            teams: *teams,
                            rules: &setup.rules.vehicles,
                            hz,
                            tick,
                        },
                        sq,
                        vs,
                        &mut repath,
                    ),
                    None => (0, 0),
                }
            };
            let xy = ents.transform[i].pos.xy();
            let reach = geo.reach
                + Fx::from_int(setup.rules.vehicles.path.wreck_pad_m as i32 + 3 * SPACING_M);
            let near = vderived
                .piece_feet
                .iter()
                .filter(|(_, f)| {
                    let r = reach + FxVec2::new(f.half_x, f.half_y).length();
                    (f.center - xy).length_sq_raw() <= (r.raw().max(0) as u64).pow(2)
                })
                .min_by_key(|(id, f)| ((f.center - xy).length_sq_raw(), *id))
                .map(|(_, f)| f.center);
            let escape = if vs.on_blocked { near } else { None };
            let ctx = DriveCtx {
                terrain,
                block: vderived.block_of(v),
                v,
                geo,
                rules: &setup.rules.vehicles,
                hz,
                seed,
                escape,
                piece_near: near,
            };
            let mut t = ents.transform[i];
            let mut vel = ents.velocity[i];
            let was_bogged = vs.bog > 0;
            let moved = drive(&ctx, id, vs, &mut t, &mut vel, throttle, steer);
            if vs.bog > 0 && !was_bogged {
                bogged.push((id, ents.owner[i].0, t.pos));
            }
            ents.transform[i] = t;
            ents.velocity[i] = vel;
            hash.mark_entity_chunk(id.chunk());
            // S9: a gun never pushes men out of its way (they stand at its
            // slots; Build B moves it only when pushed or hitched).
            if moved && !v.served() {
                let f = frame_of(id, ents.owner[i], &t, vs, geo);
                push_out(
                    ents,
                    terrain,
                    soldiers,
                    hash,
                    &f,
                    geo,
                    soldier_r,
                    &setup.rules.vehicles.driving,
                );
            }
        }
        self.tow_bars(ents, terrain, hash);
        for (id, owner, pos) in bogged {
            let ev = ArmourEv::new(ArmourEventKind::Bogged, id, owner, NONE_U8).at(pos);
            self.push_event(events, ev);
        }
        for (sid, goal, avoid) in repath {
            if let Some(sq) = self.squads.get_mut(&sid) {
                request_vehicle_path(sq, sid, &mut self.path_queue, goal, avoid);
                let lead = sq.members[0];
                if let Some(vs) = self.vehicles.get_mut(&lead) {
                    vs.repath_tick = Some(tick);
                    vs.progress_ticks = 0;
                }
            }
        }
    }
}

/// Read-only inputs of [`follow`].
struct Follow<'a> {
    id: SimId,
    sid: SquadId,
    /// The escort speed cap (`crate::orders`).
    escort: Option<Fx>,
    ents: &'a Entities,
    terrain: &'a Heightfield,
    soldiers: &'a SpatialHash,
    derived: &'a VehicleDerived,
    v: &'a VehicleSetup,
    geo: &'a Geo,
    drv: &'a DrivingTuning,
    /// S16a: the vehicle rules (`[vehicles.road]` for the road top speed).
    /// S17a: allied men count as own for the friendly-ahead yield.
    teams: crate::teams::Teams,
    rules: &'a VehicleRulesSetup,
    hz: u32,
    tick: u64,
}

/// S7 casemate gunnery (`docs/slices/S7-casemate-td.md` 3): pivot the
/// hull toward `vs.lay_turn` with the `FaceUnits` steer (proportional
/// within `full_steer_deg`; the turn per tick never exceeds the error, so
/// it does not overshoot), done within `face_done_deg`. No turn asked: no
/// steer.
fn lay_pivot(c: &Follow, yaw: Fx, vs: &mut VehicleState) -> (i8, i8) {
    let Some(want) = vs.lay_turn else {
        return (0, 0);
    };
    let err = (want - yaw).wrap_angle();
    if err.abs() <= deg(c.drv.face_done_deg as i32) {
        vs.lay_turn = None;
        return (0, 0);
    }
    let full = deg(c.drv.full_steer_deg as i32);
    let steer = (err.raw() as i64 * 127 / full.raw().max(1) as i64).clamp(-127, 127);
    (0, steer as i8)
}

/// The RTS path follower: throttle and steer for this tick from the
/// squad's path (see the module docs). Arrival and the stuck and blocked
/// checks update the squad; re-paths go to `repath`.
/// S8b: counts a re-path of a wheeled vehicle at `pos`. Wheels cannot pivot
/// off blocked ground and the search can keep returning a way they cannot
/// take, so `wheeled_stuck_repaths` of them in one place end the move like
/// an arrival (no endless re-search, S7 tick fix): true then.
fn wheeled_gives_up(
    c: &Follow,
    nav: &mut Nav,
    order: &mut Order,
    vs: &mut VehicleState,
    pos: FxVec2,
) -> bool {
    let d = c.drv;
    if c.v.mobility.kind != MobilityKind::Wheeled {
        return false;
    }
    let same = vs.stuck_repaths > 0
        && (pos - vs.stuck_at).length_sq_raw()
            <= FxVec2::from_int(d.wheeled_waypoint_reach_m as i32, 0).length_sq_raw();
    if !same {
        vs.stuck_at = pos;
    }
    vs.stuck_repaths = if same {
        vs.stuck_repaths.saturating_add(1)
    } else {
        1
    };
    if (vs.stuck_repaths as u32) < d.wheeled_stuck_repaths {
        return false;
    }
    vs.stuck_repaths = 0;
    hold_vehicle(nav, pos);
    if matches!(
        *order,
        Order::Move { .. } | Order::AttackMove { .. } | Order::Retreat
    ) {
        *order = Order::Idle;
    }
    vs.reverse = false;
    true
}

fn follow(c: &Follow, sq: &mut Squad, vs: &mut VehicleState, repath: &mut Vec<Repath>) -> (i8, i8) {
    let i = c.id.index();
    let t = &c.ents.transform[i];
    let pos = t.pos.xy();
    let nav = &mut sq.nav;
    nav.phase_ticks = nav.phase_ticks.saturating_add(1);
    if nav.phase != NavPhase::Moving {
        vs.progress_at = pos;
        vs.progress_ticks = 0;
        // S8b: a wheeled vehicle cannot pivot; it keeps its heading.
        if c.v.mobility.kind == MobilityKind::Wheeled {
            vs.face = None;
            vs.lay_turn = None;
            return (0, 0);
        }
        // `FaceUnits`: pivot until the front points at the spot.
        let Some(f) = vs.face else {
            // S7: else the casemate gunner's hull turn.
            return lay_pivot(c, t.yaw, vs);
        };
        let to = f - pos;
        let err = (Fx::atan2(to.y, to.x) - t.yaw).wrap_angle();
        if to.length_sq_raw() == 0 || err.abs() <= deg(c.drv.face_done_deg as i32) {
            vs.face = None;
            return (0, 0);
        }
        let full = deg(c.drv.full_steer_deg as i32);
        let steer = (err.raw() as i64 * 127 / full.raw() as i64).clamp(-127, 127);
        return (0, steer as i8);
    }
    if nav.phase_ticks <= 1 {
        vs.progress_at = pos;
        vs.progress_ticks = 0;
    }
    // Attack-move: halt while the main gun has a target to fire at (S7:
    // and pivot a casemate toward it).
    if matches!(sq.order, Order::AttackMove { .. }) && halts_to_fire(vs, c.v) {
        vs.progress_at = pos;
        vs.progress_ticks = 0;
        return lay_pivot(c, t.yaw, vs);
    }
    let d = c.drv;
    let wheeled = c.v.mobility.kind == MobilityKind::Wheeled;
    let reach_m = if wheeled {
        d.wheeled_waypoint_reach_m
    } else {
        d.waypoint_reach_m
    };
    let arrive_mm = if wheeled {
        d.wheeled_arrive_mm
    } else {
        d.arrive_mm
    };
    let reach_sq = FxVec2::from_int(reach_m as i32, 0).length_sq_raw();
    let last = nav.path.len() as u32 - 1;
    while nav.next < last && (nav.path[nav.next as usize] - pos).length_sq_raw() <= reach_sq {
        nav.next += 1;
    }
    let wp = nav.path[nav.next as usize];
    let to = wp - pos;
    let dist = to.length();
    let gap_ok = vs
        .repath_tick
        .is_none_or(|r| c.tick >= r + (d.repath_gap_s * c.hz) as u64);
    if nav.next == last && dist <= Fx::from_milli(arrive_mm as i32) {
        // A partial path (the search hit its cap) continues from its end, at
        // most once per `repath_gap_s`. One that found no node nearer than
        // where the vehicle stands (a single point) is as close as it gets:
        // it ends like an arrival. Without this, a goal it cannot reach (a
        // wreck, blocked ground) re-searched every tick at the full cap
        // (S7 tick-time fix).
        if nav.partial && nav.path.len() > 1 {
            if gap_ok && !wheeled_gives_up(c, nav, &mut sq.order, vs, pos) {
                repath.push((c.sid, nav.goal, None));
            }
        } else {
            hold_vehicle(nav, pos);
            if matches!(
                sq.order,
                Order::Move { .. } | Order::AttackMove { .. } | Order::Retreat
            ) {
                sq.order = Order::Idle;
            }
            vs.reverse = false;
        }
        return (0, 0);
    }
    if dist > Fx::from_milli(250) {
        nav.heading = to.normalize_or_zero();
    }

    // Stuck: under 1 m of progress in 5 s re-paths around the node ahead.
    let fwd = yaw_dir(t.yaw);
    let dir = if vs.reverse { -fwd } else { fwd };
    // Backing off (below) is not progress.
    let backing =
        (d.back_off_s * c.hz..(d.back_off_s + 1) * c.hz).contains(&(vs.progress_ticks as u32));
    if !backing
        && (pos - vs.progress_at).length_sq_raw()
            >= FxVec2::from_int(d.stuck_progress_m as i32, 0).length_sq_raw()
    {
        vs.progress_at = pos;
        vs.progress_ticks = 0;
    } else {
        vs.progress_ticks = vs.progress_ticks.saturating_add(1);
    }
    if vs.progress_ticks as u32 >= d.stuck_s * c.hz && gap_ok {
        if wheeled_gives_up(c, nav, &mut sq.order, vs, pos) {
            return (0, 0);
        }
        let ahead = pos + dir * (c.geo.hull_half.x + Fx::from_int(SPACING_M));
        repath.push((c.sid, nav.goal, Some(node_at(c.terrain, ahead))));
        return (0, 0);
    }
    // Pressed against something for 2 s: back off for 1 s (a hull nose to
    // nose with blocked ground cannot pivot).
    if (d.back_off_s * c.hz..(d.back_off_s + 1) * c.hz).contains(&(vs.progress_ticks as u32)) {
        return (if vs.reverse { 80 } else { -80 }, 0);
    }
    // Every 0.5 s: has the way ahead become blocked?
    let every = (c.hz / 2).max(1);
    if nav.phase_ticks.is_multiple_of(every) && gap_ok {
        let next2 = nav.path.get(nav.next as usize + 1).copied();
        let b = c.derived.block_of(c.v);
        if b.segment_blocked(c.terrain, pos + dir * c.geo.hull_half.x, wp)
            || next2.is_some_and(|n| b.segment_blocked(c.terrain, wp, n))
        {
            if !wheeled_gives_up(c, nav, &mut sq.order, vs, pos) {
                repath.push((c.sid, nav.goal, None));
            }
            return (0, 0);
        }
    }

    // Heading and throttle; keep right of a vehicle coming head-on.
    let (cap, head_on) = yield_cap(c, dir);
    let mut desired = Fx::atan2(to.y, to.x);
    if vs.reverse {
        desired = (desired + Fx::PI).wrap_angle();
    }
    if head_on {
        desired = (desired - deg(d.keep_right_deg as i32)).wrap_angle();
    }
    let err = (desired - t.yaw).wrap_angle();
    let full = deg(d.full_steer_deg as i32);
    let steer = (err.raw() as i64 * 127 / full.raw() as i64).clamp(-127, 127) as i32;
    let ae = err.abs();
    let (lo, hi) = (deg(d.full_throttle_deg as i32), deg(d.pivot_err_deg as i32));
    let mut throttle: i32 = if ae >= hi {
        0
    } else if ae <= lo {
        127
    } else {
        ((hi - ae).raw() as i64 * 127 / (hi - lo).raw() as i64) as i32
    };
    if wheeled {
        // S8b: no pivot: it steers by rolling, so it keeps rolling.
        throttle = throttle.max(127 * d.wheeled_creep_pct as i32 / 100);
    }
    // S16a (R1): road-scaled while the hull is on a road node, so braking
    // for the last waypoint and escort pace scale with it.
    let top = road_top(c, pos, vs.reverse);
    // Brake for the last waypoint: v² = 2·brake·d.
    if nav.next == last {
        let cap = (Fx::from(c.v.mobility.brake).mul_int(2) * dist).sqrt();
        throttle = throttle.min(throttle_for(cap, top).max(8));
    }
    if let Some(cap) = cap {
        throttle = throttle.min(throttle_for(cap, top));
    }
    // Escorted: no faster than the followers walk.
    if let Some(cap) = c.escort {
        throttle = throttle.min(throttle_for(cap, top).max(8));
    }
    if wheeled {
        return wheeled_controls(c, vs, fwd, to, err, throttle, steer);
    }
    if ae >= hi && vs.speed.abs() < Fx::from_milli(d.pivot_speed_mm_s as i32) {
        // Pivot on the spot.
        throttle = 0;
    }
    if vs.reverse {
        throttle = -throttle;
    }
    (throttle as i8, steer as i8)
}

/// S8b (6.8): throttle and steer of a wheeled vehicle, which turns only by
/// rolling. On a large heading error it creeps at full lock instead of
/// pivoting; a waypoint inside the turning circle on its side (out of reach
/// on any forward arc) makes it back up with the opposite lock until the
/// waypoint is outside it. No state: geometry each tick. Reversing mirrors
/// the same rules through `sign`.
fn wheeled_controls(
    c: &Follow,
    vs: &VehicleState,
    fwd: FxVec2,
    to: FxVec2,
    err: Fx,
    throttle: i32,
    steer: i32,
) -> (i8, i8) {
    let creep = (127 * c.drv.wheeled_creep_pct as i32 / 100).clamp(1, 127);
    let sign = if vs.reverse { -1 } else { 1 };
    let r: Fx = c.v.mobility.turn_radius.into();
    let left = FxVec2::new(-fwd.y, fwd.x);
    let centre = if fwd.det(to) >= Fx::ZERO {
        left * r
    } else {
        -(left * r)
    };
    let inside = (to - centre).length_sq_raw() < FxVec2::new(r, Fx::ZERO).length_sq_raw();
    if inside {
        // Roll the other way; the full opposite lock swings the nose (or
        // tail) toward the waypoint while it backs out of the circle.
        let t = -sign;
        let lock = if err >= Fx::ZERO { 127 } else { -127 };
        return ((creep * t) as i8, (lock * t) as i8);
    }
    ((throttle * sign) as i8, (steer * sign) as i8)
}

/// Speed cap from what is ahead (`None`: no cap). A wreck or a standing
/// vehicle in the yield box is braked for (the speed from which the hull
/// stops 1 m short of it), one coming head-on too, in half the gap (it
/// brakes as well); the box is at least 1.5 hull lengths and long enough
/// for that at top speed. One driving the same
/// way is followed at its speed; one crossing is yielded to by the higher
/// id only. A friendly soldier within 4 m ahead caps at walking pace.
fn yield_cap(c: &Follow, dir: FxVec2) -> (Option<Fx>, bool) {
    let i = c.id.index();
    let t = &c.ents.transform[i];
    let owner = c.ents.owner[i];
    let pos = t.pos.xy();
    let hx = c.geo.hull_half.x;
    let hy = c.geo.hull_half.y;
    let front = pos + dir * hx;
    let brake2 = Fx::from(c.v.mobility.brake).mul_int(2);
    // S16a (R1): the stop distance at the road-scaled top speed.
    let top = road_top(c, pos, false);
    // At least 1.5 hull lengths, and long enough for two vehicles closing
    // head-on at top speed to stop (each in half the gap, plus 2 m).
    let len = hx
        .mul_int(2)
        .mul_int(c.drv.yield_len_pct as i32)
        .div_int(100)
        .max((top * top / brake2).mul_int(2) + Fx::from_int(2));
    let mut cap: Option<Fx> = None;
    let mut head_on = false;
    let mut lower = |v: Fx| cap = Some(cap.map_or(v, |c| c.min(v)));
    let stop_at = |along: Fx| (brake2 * (along - Fx::ONE).max(Fx::ZERO)).sqrt();
    let still = Fx::from_milli(c.drv.yield_still_mm_s as i32);
    c.derived
        .index
        .for_each_near(front, len + c.derived.max_reach, |other| {
            if other == c.id {
                return;
            }
            let Some(f) = c.derived.frame(other) else {
                return;
            };
            let Some(og) = c.derived.geo.get(f.type_idx as usize) else {
                return;
            };
            let (cs, r) = f.circles(og);
            let mut along_min: Option<Fx> = None;
            for cc in cs {
                let rel = cc - front;
                let along = rel.dot(dir);
                let lat = dir.det(rel).abs();
                if along >= -r
                    && along <= len + r
                    && lat <= hy + r + Fx::from_milli(c.drv.circle_pad_mm as i32)
                {
                    along_min = Some(along_min.map_or(along, |a: Fx| a.min(along)));
                }
            }
            // Gap from our front to the other's circle rim.
            let Some(along) = along_min.map(|a| a - r) else {
                return;
            };
            let ov = c.ents.velocity[other.index()].lin;
            let toward = ov.dot(dir);
            if toward < -still {
                // Head-on: both brake, each in half the gap, and keep right.
                lower(stop_at(along.div_int(2)));
                head_on = true;
            } else if f.wreck || ov.length() <= still {
                lower(stop_at(along));
            } else if toward > still {
                // Same way: no faster than it while close.
                if along < hx.mul_int(2) {
                    lower(toward);
                }
            } else if c.id > other {
                lower(stop_at(along));
            }
        });
    let ahead = Fx::from_int(c.drv.friendly_ahead_m as i32);
    let walk = Fx::from_milli(c.drv.walk_mm_s as i32);
    c.soldiers.for_each_near(front, ahead + hy + Fx::ONE, |s| {
        let si = s.index();
        if c.teams.hostile_id(owner, c.ents.owner[si]) || c.ents.kind[si] != EntityKind::Soldier {
            return;
        }
        let rel = c.ents.transform[si].pos.xy() - front;
        let along = rel.dot(dir);
        if along >= Fx::ZERO && along <= ahead && dir.det(rel).abs() <= hy + Fx::HALF {
            lower(walk);
        }
    });
    (cap, head_on)
}

/// Pushes soldiers out of a moving vehicle's footprint, sideways (see the
/// module docs).
#[allow(clippy::too_many_arguments)]
pub(super) fn push_out(
    ents: &mut Entities,
    terrain: &Heightfield,
    soldiers: &SpatialHash,
    hash: &mut HashCache,
    f: &VehicleFrame,
    geo: &Geo,
    soldier_r: Fx,
    drv: &DrivingTuning,
) {
    let c = f.hull.center.xy();
    let fwd = yaw_dir(f.yaw);
    let left = fwd.perp();
    let (hx, hy) = (geo.hull_half.x, geo.hull_half.y);
    let belly = geo.hull_center.z - geo.hull_half.z;
    let reach = geo.reach + Fx::from_int(2);
    let mut hits: Vec<SimId> = Vec::new();
    soldiers.for_each_near(c, reach, |s| hits.push(s));
    hits.sort_unstable();
    let depth = |p: FxVec2| (terrain.base_height_at(p) - terrain.height_at(p)).max(Fx::ZERO);
    for s in hits {
        let si = s.index();
        if ents.kind[si] != EntityKind::Soldier {
            continue;
        }
        let pos = ents.transform[si].pos;
        let rel = pos.xy() - c;
        let lx = rel.dot(fwd);
        let ly = rel.dot(left);
        if lx.abs() > hx || ly.abs() > hy {
            continue;
        }
        // The hull's belly above his position: a man below it (in a trench
        // under the hull) stays where he is.
        let ox = lx + geo.hull_center.x;
        let a = &f.hull.axes;
        let belly_z = f.origin.z + a.x.z * ox + a.y.z * ly + a.z.z * belly;
        if pos.z + ents.combat[si].height < belly_z {
            continue;
        }
        let here = depth(pos.xy());
        let out = hy + soldier_r + Fx::from_milli(drv.push_gap_mm as i32);
        let first = if ly >= Fx::ZERO { Fx::ONE } else { Fx::NEG_ONE };
        let deeper = Fx::from_milli(drv.push_deeper_mm as i32);
        let dest = [first, -first].into_iter().find_map(|side| {
            let p = terrain.clamp(c + fwd * lx + left * (out * side));
            (depth(p) <= here + deeper).then_some(p)
        });
        if let Some(p) = dest {
            ents.transform[si].pos = p.extend(terrain.height_at(p));
            hash.mark_entity_chunk(s.chunk());
        }
    }
}
