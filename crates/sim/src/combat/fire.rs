//! Combat, aim and fire: target search, spread, cadence and the small-arms round.

use super::*;

// ----------------------------------------------------------- aim + fire --

/// Read-only inputs of [`aim_and_fire`].
pub(crate) struct FireCtx<'a> {
    pub kind: &'a [EntityKind],
    pub owner: &'a [PlayerId],
    pub transform: &'a [Transform],
    pub velocity: &'a [Velocity],
    pub squad: &'a [Option<SquadId>],
    pub unit: &'a [Unit],
    pub marks: &'a [Mark],
    pub mark_of: &'a [u32],
    /// S8a: live vehicles (small-arms targets).
    pub vmarks: &'a [VMark],
    pub game: &'a MatchState,
    pub terrain: &'a Heightfield,
    /// S14 M2: live soldiers on foot (this tick's movement hash).
    pub spatial: &'a SpatialHash,
    pub seed: u64,
    pub tick: u64,
}

#[inline]
pub(super) fn is_still(v: &Velocity, body: &BodyTuning) -> bool {
    v.lin.length_sq_raw() <= range_sq(Fx::from_milli(body.still_mm_s as i32))
}

/// Muzzle of a soldier in his firing posture.
#[inline]
pub(super) fn muzzle(pos: FxVec3, c: &Combat, body: &BodyTuning) -> FxVec3 {
    FxVec3::new(
        pos.x,
        pos.y,
        pos.z + c.fire_height - Fx::from_milli(body.muzzle_drop_mm as i32),
    )
}

/// Target search for soldier `i`: the squad focus (if any and valid),
/// then the `pool` nearest other seen enemies in range. Candidates are tried
/// from index `rot` (wrapping) and the first with a clear line from `from`
/// wins; at most [`LOS_TRIES`] rays.
fn search(
    ctx: &FireCtx,
    i: usize,
    from: FxVec3,
    r: u64,
    focus: Option<SimId>,
    pool: usize,
    rot: usize,
) -> Option<SimId> {
    let owner = ctx.owner[i].0;
    let xy = from.xy();
    // Candidates `(dist², id, mark index)`: the focus, then the nearest.
    let mut cands = [(u64::MAX, SimId(u32::MAX), 0u32); 1 + SWEEP_POOL];
    let mut n = 0usize;
    if let Some(f) = focus
        && valid_target(&ctx.game.teams, ctx.marks, ctx.mark_of, f, owner, xy, r).is_some()
    {
        cands[0] = (0, f, ctx.mark_of[f.index()]);
        n = 1;
    }
    let first = n;
    let cap = first + pool.min(SWEEP_POOL);
    for (k, m) in ctx.marks.iter().enumerate() {
        if Some(m.id) == focus || !ctx.game.teams.enemy_seen(owner, m.owner, m.seen_by) {
            continue;
        }
        let d = (m.pos.xy() - xy).length_sq_raw();
        if d > r {
            continue;
        }
        let key = (d, m.id, k as u32);
        let mut j = if n < cap {
            n += 1;
            n - 1
        } else if key < cands[cap - 1] {
            cap - 1
        } else {
            continue;
        };
        cands[j] = key;
        // Keep the nearest part sorted.
        while j > first && cands[j] < cands[j - 1] {
            cands.swap(j, j - 1);
            j -= 1;
        }
    }
    (0..n.min(LOS_TRIES)).find_map(|k| {
        let (_, id, m) = cands[(rot + k) % n];
        let aim = ctx.marks[m as usize].aim;
        (ctx.terrain.line_of_sight(from, aim)
            && !ctx
                .game
                .smoke_blocks(from, aim, ctx.tick, (id, SimId(i as u32))))
        .then_some(id)
    })
}

/// S8a: the nearest vehicle soldier `i` with weapon `wi` may fire at from
/// `from` within `r` with a clear line: `(dist², id, aim)`.
fn search_vehicle(
    ctx: &FireCtx,
    i: usize,
    from: FxVec3,
    wi: u16,
    r: u64,
) -> Option<(u64, SimId, FxVec3)> {
    // Review L1: a weapon with no penetration table skips the loop.
    if ctx.vmarks.is_empty()
        || ctx
            .game
            .armour
            .reach
            .get(wi as usize)
            .is_none_or(|t| t.is_empty())
    {
        return None;
    }
    let owner = ctx.owner[i].0;
    let mut best: Option<(u64, SimId, FxVec3)> = None;
    for m in ctx.vmarks {
        let Some(aim) = vehicle_aim(ctx.game, owner, from, wi, m, r) else {
            continue;
        };
        let d = (aim.xy() - from.xy()).length_sq_raw();
        if best.is_some_and(|(bd, bid, _)| (bd, bid) <= (d, m.id)) {
            continue;
        }
        if ctx.terrain.line_of_sight(from, aim)
            && !ctx
                .game
                .smoke_blocks(from, aim, ctx.tick, (m.id, SimId(i as u32)))
        {
            best = Some((d, m.id, aim));
        }
    }
    best
}

/// Triangular roll in `[-s, s]`.
#[inline]
pub(crate) fn tri(r: &mut RngStream, s: Fx) -> Fx {
    (r.range_fx(-s, s) + r.range_fx(-s, s)).div_int(2)
}

/// Spread of a shot in percent of the weapon's (movement, suppression or
/// pin, range).
pub(super) fn spread_pct(
    rules: &CombatSetup,
    c: &Combat,
    moving: bool,
    dist: Fx,
    range: Fx,
) -> i64 {
    let mut pct: i64 = 100;
    if moving {
        pct = pct * rules.moving_spread_pct as i64 / 100;
    }
    if c.pinned {
        pct = pct * rules.pinned_spread_pct as i64 / 100;
    } else {
        let per = rules.suppression.spread_per_point_pct as i64;
        pct = pct * (100 + (c.suppression / 1000) as i64 * per / 100) / 100;
    }
    let extra =
        rules.range_spread_pct as i64 * dist.raw().max(0) as i64 / range.raw().max(1) as i64;
    pct * (100 + extra) / 100
}

/// Velocity of a round fired from `from` at `aim` (drop-compensated, then
/// turned by triangular yaw and pitch errors of up to `spread` radians).
pub(crate) fn shot_velocity(
    from: FxVec3,
    aim: FxVec3,
    speed: Fx,
    spread: Fx,
    r: &mut RngStream,
) -> FxVec3 {
    let mut d = aim - from;
    let t = d.length().div(speed);
    d.z += GRAVITY.mul(t).mul(t).div_int(2);
    let dir = d.normalize_or_zero();
    let right = FxVec3::new(-dir.y, dir.x, Fx::ZERO).normalize_or_zero();
    let up = FxVec3::new(Fx::ZERO, Fx::ZERO, Fx::ONE);
    let turned = dir + right * tri(r, spread) + up * tri(r, spread);
    turned.normalize_or_zero() * speed
}

/// Ticks until the shot after shot number `shots` (1-based): the weapon's
/// milli-tick interval spread over successive shots, so the long-run rate is
/// exact (Bresenham on the soldier's shot counter, which is hashed).
pub(crate) fn interval_after(w: &WeaponSetup, shots: u32) -> u32 {
    let n = shots.max(1) as u64;
    let i = w.interval_milli as u64;
    (n * i / 1000 - (n - 1) * i / 1000) as u32
}

/// A whole number of ticks no shorter than the interval.
pub(super) fn interval_ceil(w: &WeaponSetup) -> u32 {
    w.interval_milli.div_ceil(1000)
}

/// Substeps a round of `w` lives: 1.25 × its range in flight, plus two.
pub(crate) fn round_ttl(w: &WeaponSetup) -> u16 {
    let t = Fx::from(w.range_max)
        .mul_int(5)
        .div_int(4)
        .div(w.muzzle_speed.into());
    (t.mul_int(SUBSTEP_HZ).floor_int() + 2).clamp(2, u16::MAX as i32) as u16
}

/// Targeting and small-arms fire for one entity chunk (see the module
/// docs). Writes only this chunk's combat and weapon state; fire requests go
/// to `out` in id order.
pub(crate) fn aim_and_fire(
    chunk: usize,
    ctx: &FireCtx,
    combat: &mut [Combat],
    weapon: &mut [Weapon],
    kits: &mut [Kit],
    out: &mut Vec<FireRequest>,
    strikes: &mut Vec<SimId>,
) -> bool {
    let base = chunk * crate::ecs::CHUNK_SIZE;
    let setup = ctx.game.setup();
    let rules = &setup.rules.combat;
    let hz = setup.tick_hz;
    let mut changed = false;
    for (j, ((c, ws), kit)) in combat
        .iter_mut()
        .zip(weapon.iter_mut())
        .zip(kits.iter_mut())
        .enumerate()
    {
        let i = base + j;
        if ctx.kind[i] != EntityKind::Soldier {
            continue;
        }
        let Some(sq) = ctx.squad[i].and_then(|s| ctx.game.squad(s)) else {
            continue;
        };
        changed = true;
        ws.cooldown = ws.cooldown.saturating_sub(1);
        c.retarget = c.retarget.saturating_sub(1);
        // S8a: a passenger does not fire from the vehicle (v1).
        if ctx.unit[i].riding.is_some() {
            c.target = None;
            continue;
        }
        // S12 W7: a carrier (always detached) does not fire.
        if ctx.unit[i].detached
            && setup.rules.wounds.enabled != 0
            && ctx
                .game
                .casualties
                .values()
                .any(|cs| cs.carriers.contains(&Some(SimId(i as u32))))
        {
            c.target = None;
            continue;
        }
        // S4: every man carries his own weapon (`Kit::weapon`); S5a: his
        // slot's sidearm while his main weapon is dry.
        let ty = &setup.squad_types[sq.type_idx as usize];
        let wi = crate::supply::active_weapon(ty, kit);
        let w = &setup.weapons[wi as usize];
        let feed = ty.feed_slot(w);
        // S14 M2-M3: a strike running or starting takes his turn (no aim,
        // no fire; nothing with `[melee] enabled` 0 and no strike).
        if crate::flame::strike_tick(ctx, i, c, ws, kit, ty, wi, feed.is_some(), strikes) {
            continue;
        }
        // A launcher carrier fires in `fire_launchers` (S3).
        if w.class == WeaponClass::Launcher {
            continue;
        }
        // S14 F1: a flamethrower fires only with `[flame] enabled` (0: he
        // holds it, as before S14 no def carried one).
        if w.class == WeaponClass::Flame && setup.rules.flame.enabled == 0 {
            c.target = None;
            continue;
        }
        // S5a: counted rounds. A dry weapon reloads from his pouches once
        // it may, else he draws his sidearm, else he holds fire.
        if feed.is_some() && w.he.is_none() && c.mag == 0 {
            if ws.cooldown > 0 || !crate::supply::reload_dry(setup, ty, kit, c, ws) {
                c.target = None;
                continue;
            }
            continue;
        }
        // S4: his training scales his aim time, spread and reload.
        let tr = training_of(setup, sq);
        // S12 W4: a wounded man spreads, aims and reloads worse.
        let (tr_spread, tr_aim, tr_reload) = if c.wound.state == crate::wounds::WOUNDED {
            let wt = &setup.rules.wounds;
            (
                pct_of(tr.spread_pct, wt.wounded_spread_pct),
                pct_of(tr.aim_time_pct, wt.wounded_reload_pct),
                pct_of(tr.reload_pct, wt.wounded_reload_pct),
            )
        } else {
            (tr.spread_pct, tr.aim_time_pct, tr.reload_pct)
        };
        let aim_ticks = pct_of(hz / 2, tr_aim) as u16;
        let still = is_still(&ctx.velocity[i], &rules.body);
        let u = &ctx.unit[i];
        // S3b: a ducked man keeps his target but does not fire; coming up
        // again costs the half second of aiming.
        if c.ducked {
            ws.cooldown = ws.cooldown.max(aim_ticks);
            continue;
        }
        // A man winding up a throw does not fire; S6: nor one carrying a
        // crate.
        let may = w.he.is_none()
            && kit.windup.is_none()
            && !ctx.game.supply6().carries(SimId(i as u32))
            && match engage_of(&sq.order, u) {
                Engage::Never => false,
                Engage::Still => still,
                Engage::Always => true,
            };
        if !may {
            c.target = None;
            continue;
        }
        let owner = ctx.owner[i].0;
        let pos = ctx.transform[i].pos;
        // S3b Suppress: area fire at the line, no target search.
        if let Some(line) = suppress_of(&sq.order, u) {
            c.target = None;
            // S5a: a Suppress order fires to full range, except in hold.
            if u.fire == FireMode::Hold || ws.cooldown > 0 || (c.still as u32) < w.setup_ticks {
                continue;
            }
            let id = SimId(i as u32);
            let from = muzzle(pos, c, &rules.body);
            let range: Fx = w.range_max.into();
            let t = RngStream::new(ctx.seed, ctx.tick, id, Purpose::SUPPRESS)
                .range_fx(Fx::ZERO, Fx::ONE);
            // S14 Fix 1: a flame man aims his stream at the target's height.
            let aimed = if w.class == WeaponClass::Flame {
                crate::flame::flame_suppress_aim(
                    ctx.game,
                    ctx.terrain,
                    owner,
                    &line,
                    t,
                    from,
                    range,
                )
            } else {
                suppress_aim(ctx.terrain, rules, &line, t, from, range)
            };
            let Some((aim, probe)) = aimed else {
                continue;
            };
            if !ctx.terrain.line_of_sight(from, probe) {
                continue;
            }
            let dist = (aim - from).length();
            let pct = spread_pct(rules, c, !still, dist, range) * tr_spread as i64 / 100;
            let spread = Fx::from_raw(
                (Fx::from(w.spread).raw() as i64 * pct / 100).min(i32::MAX as i64) as i32,
            );
            let mut rng = RngStream::new(ctx.seed, ctx.tick, id, Purpose::AIM);
            let vel = shot_velocity(from, aim, w.muzzle_speed.into(), spread, &mut rng);
            fire_round(
                out, ws, c, kit, feed, w, id, wi, owner, from, vel, tr_reload,
            );
            continue;
        }
        // S5a fire discipline: the reach his fire mode allows.
        let r = range_sq(fire_reach(&rules.fire, u.fire, w));
        let from = muzzle(pos, c, &rules.body);
        // S8a: a vehicle target (an exposed crew or a plate the weapon
        // beats) stays valid while `vehicle_aim` gives a point.
        let vmark = |t: SimId| ctx.vmarks.iter().find(|m| m.id == t);
        let mut vaim: Option<FxVec3> = None;
        if let Some(t) = c.target {
            let ok = if ctx.kind.get(t.index()) == Some(&EntityKind::Vehicle) {
                vaim = vmark(t).and_then(|m| vehicle_aim(ctx.game, owner, from, wi, m, r));
                vaim.is_some()
            } else {
                valid_target(
                    &ctx.game.teams,
                    ctx.marks,
                    ctx.mark_of,
                    t,
                    owner,
                    pos.xy(),
                    r,
                )
                .is_some()
            };
            if !ok {
                c.target = None;
            }
        }
        if c.target.is_none() || c.retarget == 0 {
            let before = c.target;
            // S14 F1: a flamethrower searches like an MG.
            let man = if matches!(w.class, WeaponClass::Mg | WeaponClass::Flame) {
                let roll =
                    RngStream::new(ctx.seed, ctx.tick, SimId(i as u32), Purpose::SWEEP).next_u64();
                search(ctx, i, from, r, None, SWEEP_POOL, (roll >> 32) as usize)
            } else {
                let focus = if u.detached { None } else { sq.focus };
                search(ctx, i, from, r, focus, LOS_TRIES, 0)
            };
            // S8a: the nearest vehicle he can hurt, if nearer than the man
            // (soldiers win a tie).
            let veh = search_vehicle(ctx, i, from, wi, r);
            let man_d = man.map(|t| {
                (ctx.marks[ctx.mark_of[t.index()] as usize].pos.xy() - from.xy()).length_sq_raw()
            });
            c.target = match (man, veh) {
                (Some(_), Some((vd, vid, p))) if man_d.is_some_and(|md| vd < md) => {
                    vaim = Some(p);
                    Some(vid)
                }
                (Some(m), _) => {
                    vaim = None;
                    Some(m)
                }
                (None, Some((_, vid, p))) => {
                    vaim = Some(p);
                    Some(vid)
                }
                (None, None) => None,
            };
            c.retarget = if c.target.is_some() { hz } else { hz / 3 }.max(1) as u16;
            if c.target.is_some() && before.is_none() {
                // Aim before opening fire (and rise from cover); switching
                // targets mid-fight costs nothing.
                ws.cooldown = ws.cooldown.max(aim_ticks);
            }
        }
        let Some(t) = c.target else { continue };
        // S9 (S9-12 (A)): a man at a gun's slot fires his own weapon only
        // while the gun has no target and the enemy is within
        // `self_defence_m`.
        if let Some(s) = ctx.unit[i].serving
            && !crate::guns::may_fire_rifle(ctx.game, s.gun, pos.xy(), ctx.transform, t, ctx.kind)
        {
            c.target = None;
            continue;
        }
        if ws.cooldown > 0 || (c.still as u32) < w.setup_ticks {
            continue;
        }
        let id = SimId(i as u32);
        let aim = match vaim {
            Some(p) => p,
            None => ctx.marks[ctx.mark_of[t.index()] as usize].aim,
        };
        let dist = (aim - from).length();
        let range: Fx = w.range_max.into();
        let pct = spread_pct(rules, c, !still, dist, range) * tr_spread as i64 / 100;
        let spread =
            Fx::from_raw((Fx::from(w.spread).raw() as i64 * pct / 100).min(i32::MAX as i64) as i32);
        let mut rng = RngStream::new(ctx.seed, ctx.tick, id, Purpose::AIM);
        let vel = shot_velocity(from, aim, w.muzzle_speed.into(), spread, &mut rng);
        fire_round(
            out, ws, c, kit, feed, w, id, wi, owner, from, vel, tr_reload,
        );
    }
    changed
}

/// S5a: how far a man in fire mode `mode` opens fire with weapon `w`
/// (docs/slices/S5a-ammo.md "Fire discipline and fire modes"):
/// `discipline` within the weapon's `hold_beyond_pct` of its range (else
/// the rules'), `at_will` to it, `hold` within `hold_open_m`.
pub(crate) fn fire_reach(
    t: &frontline_content::tuning::FireTuning,
    mode: FireMode,
    w: &WeaponSetup,
) -> Fx {
    let full: Fx = w.range_max.into();
    match mode {
        FireMode::AtWill => full,
        FireMode::Discipline => {
            let pct = if w.hold_beyond_pct > 0 {
                w.hold_beyond_pct
            } else {
                t.hold_beyond_pct
            };
            // In i64: a 600 m range times 100 overflows Q16.16.
            Fx::from_raw((full.raw() as i64 * pct.min(100) as i64 / 100) as i32)
        }
        FireMode::Hold => Fx::from_int(t.hold_open_m.min(10_000) as i32).min(full),
    }
}

/// S5a MG bursts: the cooldown after shot number `shots` (1-based) of
/// weapon `w` within its magazine: the shot interval, plus the weapon's
/// `burst_pause_ticks` after every `burst_rounds` shots (counted on the
/// shot counter; a reload also pauses).
pub(crate) fn burst_cooldown(w: &WeaponSetup, shots: u32) -> u32 {
    let base = interval_after(w, shots);
    if w.burst_rounds > 0 && shots.is_multiple_of(w.burst_rounds) {
        base + w.burst_pause_ticks
    } else {
        base
    }
}

/// S4: the training profile of squad `sq`'s card.
#[inline]
pub(crate) fn training_of<'a>(
    setup: &'a MatchSetup,
    sq: &Squad,
) -> &'a frontline_content::setup::TrainingSetup {
    let t = setup.squad_types[sq.type_idx as usize].training;
    &setup.training[t as usize]
}

/// Saturating narrowing of a tick or hit-point count to the `u16` the sim
/// state stores.
pub(crate) trait SatU16 {
    /// `self` capped at `u16::MAX`.
    fn sat_u16(self) -> u16;
    /// `self` clamped into `1..=u16::MAX`.
    fn sat_u16_min1(self) -> u16;
}

impl SatU16 for u32 {
    #[inline]
    fn sat_u16(self) -> u16 {
        self.min(u16::MAX as u32) as u16
    }
    #[inline]
    fn sat_u16_min1(self) -> u16 {
        self.clamp(1, u16::MAX as u32) as u16
    }
}

/// `v` scaled by `pct` percent (exact at 100).
#[inline]
pub(crate) fn pct_of(v: u32, pct: u32) -> u32 {
    (v as u64 * pct as u64 / 100).min(u32::MAX as u64) as u32
}

/// Requests one small-arms round and runs the magazine and cooldown.
/// S5a: with a feed slot the reload comes from the man's carried rounds
/// (none: the weapon is dry; on his sidearm the reload waits for
/// [`crate::supply::reload_dry`], which may switch back to his main
/// weapon); legacy weapons refill from nothing.
#[allow(clippy::too_many_arguments)]
fn fire_round(
    out: &mut Vec<FireRequest>,
    ws: &mut Weapon,
    c: &mut Combat,
    kit: &mut Kit,
    feed: Option<usize>,
    w: &WeaponSetup,
    id: SimId,
    wi: u16,
    owner: u8,
    from: FxVec3,
    vel: FxVec3,
    reload_pct: u32,
) {
    out.push(FireRequest {
        shooter: id,
        seq: 0,
        pos: from,
        vel,
        weapon: wi,
        player: owner,
        ttl: round_ttl(w),
        he: false,
        ammo: crate::projectile::NO_AMMO,
        mission: 0,
        // S14 F1: a particle, routed to `MatchState::flame`.
        flame: w.class == WeaponClass::Flame,
    });
    ws.shots = ws.shots.wrapping_add(1);
    c.since_shot = 0;
    c.mag = c.mag.saturating_sub(1);
    if c.mag == 0 {
        match feed {
            None => c.mag = w.magazine.sat_u16(),
            Some(_) if kit.on_sidearm => {}
            Some(k) => {
                let take = w.magazine.sat_u16().min(kit.rounds[k]);
                kit.rounds[k] -= take;
                c.mag = take;
            }
        }
        // S5a: an empty weapon with nothing to reload waits one interval
        // (a squadmate may feed it); `reload_dry` then runs the reload.
        ws.cooldown = if c.mag == 0 {
            interval_ceil(w)
        } else {
            pct_of(w.reload_ticks, reload_pct).max(interval_ceil(w))
        }
        .sat_u16();
    } else {
        ws.cooldown = burst_cooldown(w, ws.shots).sat_u16();
    }
}
