//! Combat, ballistics: spawning this tick's rounds and their flight.

use super::*;

/// Spawns this tick's sorted fire requests into the pool: HE shells first,
/// then small arms while more than [`crate::projectile::SHELL_RESERVE`] slots
/// are free. Returns `(fired, dropped)`.
pub(crate) fn spawn_rounds(
    reqs: &[FireRequest],
    pool: &mut crate::projectile::ProjectilePool,
    hash: &mut HashCache,
) -> (u64, u64) {
    let (mut fired, mut dropped) = (0u64, 0u64);
    for he in [true, false] {
        // S14 F1: flame particles never enter the pool
        // (`MatchState::spawn_flame`).
        for r in reqs.iter().filter(|r| r.he == he && !r.flame) {
            fired += 1;
            if !he && pool.free_count() <= crate::projectile::SHELL_RESERVE {
                dropped += 1;
                continue;
            }
            let p = Projectile {
                pos: r.pos,
                vel: r.vel,
                owner: r.shooter,
                drag: Fx::ZERO,
                ttl: r.ttl.max(1),
                weapon: r.weapon,
                player: r.player,
                ammo: r.ammo,
                origin: r.pos,
                mission: r.mission,
            };
            match pool.spawn(p) {
                Some(slot) => hash.mark_pool_slot(slot),
                None => dropped += 1,
            }
        }
    }
    (fired, dropped)
}

// ------------------------------------------------------------ ballistics --

/// What a projectile did to soldiers, vehicles or the ground (merged in
/// slot order).
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub(crate) enum Blow {
    /// A soldier (S12: or downed man) struck, and the W1 zone (torso with
    /// `[wounds] enabled` 0).
    Hit(SimId, u8),
    NearMiss(SimId),
    /// A shell burst at this point (on the surface for a ground hit; at the
    /// hit point on a soldier).
    Burst(FxVec3),
    /// A shell met a vehicle's or wreck's plate (S3). The Damage stage
    /// rolls everything (`crate::damage`); a bursting round bursts there
    /// too.
    Armour {
        vehicle: SimId,
        hit: ArmourHit,
        /// The round's velocity at impact.
        vel: FxVec3,
        /// Its muzzle point (penetration range).
        origin: FxVec3,
    },
    /// A small-arms round stopped on a vehicle or wreck: no damage, no
    /// event (counted only).
    Stopped(SimId),
    /// S6: a round that does not burst stopped on static box `idx` (this
    /// tick's `MatchState::statics`): it takes `bullet_box_damage` (small
    /// arms) or `shell_box_damage` (a main-gun round). S10a: the second
    /// field is the range from the muzzle (a piece's armour gate).
    Static(u32, Fx),
    /// S14 F3, F5: a burn pulse on soldier or downed man `id` (a burning
    /// man, or one in burning ground): `dmg` HP with no zone, credited to
    /// `by` (player, kill class), and `supp` suppression points.
    Burn {
        id: SimId,
        dmg: u32,
        by: (u8, u16),
        supp: u32,
    },
}

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub(crate) struct BallisticEvent {
    pub weapon: u16,
    pub player: u8,
    /// The round's ammo (`NO_AMMO` for small arms and mortars), its pool
    /// slot (RNG keys) and shooter.
    pub ammo: u16,
    pub slot: u32,
    pub shooter: SimId,
    pub blow: Blow,
    /// S5b: the round's fire mission (0: none).
    pub mission: u32,
    /// S15 P1-P2: where the round was fired from (its flown range and
    /// direction at a plate); `None` for events with no round (burns,
    /// tests).
    pub origin: Option<FxVec3>,
}

/// Hit capsule `(a, b, radius)` of a soldier: a vertical segment standing or
/// crouched, a horizontal one along the heading when prone.
pub(crate) fn capsule(t: &Transform, c: &Combat, body: &BodyTuning) -> (FxVec3, FxVec3, Fx) {
    let pos = t.pos;
    if c.stance == Stance::Prone {
        let (s, co) = t.yaw.sin_cos();
        let half = Fx::from_milli(body.prone_half_mm as i32);
        let f = FxVec3::new(co.mul(half), s.mul(half), Fx::ZERO);
        let r = Fx::from_milli(body.prone_radius_mm as i32);
        let mid = FxVec3::new(pos.x, pos.y, pos.z + r);
        return (mid - f, mid + f, r);
    }
    let r = Fx::from_milli(body.radius_mm as i32);
    let top = (c.height - r).max(r);
    (
        FxVec3::new(pos.x, pos.y, pos.z + r),
        FxVec3::new(pos.x, pos.y, pos.z + top),
        r,
    )
}

/// Closest points of segments `p1 + s·d1` and `p2 + t·d2` (`s, t` in
/// `[0, 1]`; after Ericson, *Real-Time Collision Detection* 5.1.9). Inputs
/// are relative to a nearby origin so all products stay in Q16.16.
/// Returns `(s, distance²)`.
pub(crate) fn seg_seg(p1: FxVec3, d1: FxVec3, p2: FxVec3, d2: FxVec3) -> (Fx, Fx) {
    let eps = Fx::from_raw(16);
    let r = p1 - p2;
    let a = d1.dot(d1);
    let e = d2.dot(d2);
    let f = d2.dot(r);
    let clamp01 = |v: Fx| v.clamp(Fx::ZERO, Fx::ONE);
    let (s, t);
    if a <= eps && e <= eps {
        (s, t) = (Fx::ZERO, Fx::ZERO);
    } else if a <= eps {
        s = Fx::ZERO;
        t = clamp01(f.div(e));
    } else {
        let c = d1.dot(r);
        if e <= eps {
            t = Fx::ZERO;
            s = clamp01((-c).div(a));
        } else {
            let b = d1.dot(d2);
            let denom = a.mul(e) - b.mul(b);
            let mut s0 = if denom > eps {
                clamp01((b.mul(f) - c.mul(e)).div(denom))
            } else {
                Fx::ZERO
            };
            let mut t0 = (b.mul(s0) + f).div(e);
            if t0 < Fx::ZERO {
                t0 = Fx::ZERO;
                s0 = clamp01((-c).div(a));
            } else if t0 > Fx::ONE {
                t0 = Fx::ONE;
                s0 = clamp01((b - c).div(a));
            }
            (s, t) = (s0, t0);
        }
    }
    let gap = (p1 + d1 * s) - (p2 + d2 * t);
    (s, gap.dot(gap))
}

/// Read-only inputs of [`fly`].
pub(crate) struct FlightCtx<'a> {
    pub ents: &'a Entities,
    pub spatial: &'a SpatialHash,
    pub terrain: &'a Heightfield,
    pub weapons: &'a [WeaponSetup],
    pub near_miss: Fx,
    /// Hit capsules (`[combat.body]`).
    pub body: &'a BodyTuning,
    /// S3: vehicles and wrecks (`None` when there are none), their plates,
    /// and the rounds.
    pub vehicles: Option<&'a VehicleDerived>,
    pub armour: &'a ArmourTables,
    pub ammo: &'a [AmmoSetup],
    /// S6: this tick's structure boxes and set-down crates.
    pub statics: &'a [crate::structures::StaticBox],
    /// S12: the downed men's hash (`None` without any) and `[wounds]` when
    /// `enabled` (hit zones).
    pub downed: Option<&'a SpatialHash>,
    pub wounds: Option<&'a frontline_content::tuning::WoundsTuning>,
    /// S17a T3: rounds pass the shooter's allies as they pass his own men.
    pub teams: Teams,
}

/// A soldier near a round's segment this substep.
struct Near {
    id: SimId,
    /// His hit capsule's axis (S3b: near misses are measured to the body,
    /// head to feet, not to its middle).
    axis: (FxVec3, FxVec3),
    /// Unclamped position along the segment where it passes his middle
    /// (picks the one substep that counts the pass).
    s: Fx,
    /// Squared distance from the segment to his axis.
    dist_sq: Fx,
}

/// The broadphase pad around a vehicle's hull origin: its horizontal reach
/// plus the height of hull and turret (m).
pub(super) const VEHICLE_SPHERE_PAD_M: i32 = 3;

/// The first vehicle or wreck box the segment `from → from + d` enters,
/// among those not owned by `player` (wrecks belong to nobody): `(t, id,
/// hit)`, earliest first, ties by id. One bounding-sphere test per nearby
/// vehicle, then at most two box slab tests (counted in `tests`).
fn first_box(
    ctx: &FlightCtx,
    vd: &VehicleDerived,
    from: FxVec3,
    d: FxVec3,
    player: u8,
    tests: &mut u64,
) -> Option<(Fx, SimId, ArmourHit)> {
    let mid = from + d.div_int(2);
    let pad = Fx::from_int(VEHICLE_SPHERE_PAD_M);
    let reach = d.length().div_int(2) + vd.max_reach + pad;
    let mut best: Option<(Fx, SimId, ArmourHit)> = None;
    vd.index.for_each_near(mid.xy(), reach, |id| {
        let Some(f) = vd.frame(id) else { return };
        if !f.wreck && ctx.teams.allied(player, f.owner.0) {
            return;
        }
        let Some(a) = ctx.armour.vehicles.get(f.type_idx as usize) else {
            return;
        };
        if !armour::segment_near(from, d, f.origin, f.reach + pad) {
            return;
        }
        *tests += 2;
        if let Some(h) = armour::hit_armour(from, d, f, a)
            && best.is_none_or(|(bt, bid, _)| (h.t, id) < (bt, bid))
        {
            best = Some((h.t, id, h));
        }
    });
    best
}

/// The tie rule between a box hit and a capsule hit at segment fractions
/// `box_t` and `capsule_t`: the earlier wins, the box on a tie. (The
/// terrain test that follows includes its end point, so terrain wins a tie
/// with either; ties within boxes or capsules go to the lower id.)
#[inline]
pub(super) fn box_before(box_t: Option<Fx>, capsule_t: Option<Fx>) -> bool {
    box_t.is_some_and(|b| capsule_t.is_none_or(|c| b <= c))
}

/// Integrates one chunk of match projectile slots for `substeps` substeps
/// (see the module docs). Finished projectiles are cleared and reported in
/// `ended`; their effects go to `events`, both in slot order. `box_tests`
/// counts the armour slab tests.
#[allow(clippy::too_many_arguments)]
pub(crate) fn fly(
    chunk: usize,
    slots: &mut [Option<Projectile>],
    ctx: &FlightCtx,
    substeps: u32,
    ended: &mut Vec<(u32, ProjectileEnd)>,
    events: &mut Vec<BallisticEvent>,
    box_tests: &mut u64,
) -> bool {
    let base = chunk * crate::ecs::CHUNK_SIZE;
    let ents = ctx.ents;
    let mut near: Vec<Near> = Vec::new();
    let mut changed = false;
    for (j, slot) in slots.iter_mut().enumerate() {
        let Some(p) = slot else { continue };
        changed = true;
        let slot_id = (base + j) as u32;
        let shell = p.ammo != NO_AMMO;
        // Mortar shells test only the ground and vehicles (as in S1);
        // main-gun shells and rockets also soldiers, like small arms.
        let mortar = !shell
            && ctx
                .weapons
                .get(p.weapon as usize)
                .is_some_and(|w| w.he.is_some());
        let bursts = mortar
            || ctx
                .ammo
                .get(p.ammo as usize)
                .is_some_and(|a| a.mechanism.bursts());
        // S8a (6.4): small arms with a penetration table take the plate
        // rule in the Damage stage; the others stop on any plate.
        let pens = !shell
            && !mortar
            && ctx
                .weapons
                .get(p.weapon as usize)
                .is_some_and(|w| !w.pen.is_empty());
        let (weapon, player, shooter, ammo, mission, origin) =
            (p.weapon, p.player, p.owner, p.ammo, p.mission, p.origin);
        let ev = |blow| BallisticEvent {
            weapon,
            player,
            ammo,
            slot: slot_id,
            shooter,
            blow,
            mission,
            origin: Some(origin),
        };
        for _ in 0..substeps {
            let from = p.pos;
            let next = advance(p);
            let d = next - from;
            let len = d.length();
            let boxed = ctx
                .vehicles
                .and_then(|vd| first_box(ctx, vd, from, d, player, box_tests));
            // S6: a structure box or crate in front of any vehicle box takes
            // its place (strictly nearer; a tie goes to the vehicle).
            let sboxed = if ctx.statics.is_empty() {
                None
            } else {
                crate::structures::first_static(ctx.statics, from, d, ctx.teams.allies_mask(player))
            };
            let static_first = sboxed.is_some_and(|(st, _)| boxed.is_none_or(|(vt, _, _)| st < vt));
            let any_box_t = if static_first {
                sboxed.map(|b| b.0)
            } else {
                boxed.map(|b| b.0)
            };
            // Soldiers near the segment, nearest capsule hit first.
            let mut hit: Option<(Fx, SimId)> = None;
            near.clear();
            if !mortar {
                let mid = from + d.div_int(2);
                let reach = len.div_int(2) + ctx.near_miss + Fx::from_int(2);
                let len_sq = d.dot(d);
                ctx.spatial.for_each_near(mid.xy(), reach, |id| {
                    let i = id.index();
                    if ctx.teams.allied(player, ents.owner[i].0) || id == shooter {
                        return;
                    }
                    let t = &ents.transform[i];
                    let c = &ents.combat[i];
                    // Local coordinates around the soldier keep products small.
                    let o = t.pos;
                    let (a, b, r) = capsule(t, c, ctx.body);
                    let (s, dsq) = seg_seg(from - o, d, a - o, b - a);
                    if dsq <= r.mul(r) && hit.is_none_or(|(hs, hid)| (s, id) < (hs, hid)) {
                        hit = Some((s, id));
                    }
                    let centre = body_point(o, c);
                    let rel = centre - from;
                    let su = if len_sq > Fx::ZERO {
                        rel.dot(d).div(len_sq)
                    } else {
                        Fx::ZERO
                    };
                    near.push(Near {
                        id,
                        axis: (a, b),
                        s: su,
                        dist_sq: dsq,
                    });
                });
                // S12 W12: a round meets a downed man in its way (no near
                // miss: he is out).
                if let Some(dh) = ctx.downed {
                    dh.for_each_near(mid.xy(), reach, |id| {
                        let i = id.index();
                        if ctx.teams.allied(player, ents.owner[i].0) {
                            return;
                        }
                        let t = &ents.transform[i];
                        let o = t.pos;
                        let (a, b, r) = capsule(t, &ents.combat[i], ctx.body);
                        let (s, dsq) = seg_seg(from - o, d, a - o, b - a);
                        if dsq <= r.mul(r) && hit.is_none_or(|(hs, hid)| (s, id) < (hs, hid)) {
                            hit = Some((s, id));
                        }
                    });
                }
            }
            // Earliest hit wins; at equal t: terrain, then box, then
            // capsule. A box hit re-tests the terrain in front of it at
            // 0.25 m steps (a crest just in front of a hull blocks).
            let box_first = box_before(any_box_t, hit.map(|h| h.0));
            let mut end_s = Fx::ONE;
            let ground = if box_first {
                let bt = any_box_t.expect("box first");
                end_s = bt;
                ctx.terrain.segment_hit_fine(from, from + d * bt)
            } else {
                if let Some((s, _)) = hit {
                    end_s = s;
                }
                ctx.terrain.segment_hit(from, from + d * end_s)
            };
            if let Some(g) = ground {
                end_s = if len > Fx::ZERO {
                    (g - from).length().div(len)
                } else {
                    Fx::ZERO
                };
            }
            let capsule_hit = if ground.is_none() && !box_first {
                hit
            } else {
                None
            };
            let box_hit = if ground.is_none() && box_first && !static_first {
                boxed
            } else {
                None
            };
            let static_hit = if ground.is_none() && box_first && static_first {
                sboxed
            } else {
                None
            };
            // Near misses: passed (closest approach inside the segment and
            // before the round stopped), or close to where it struck earth.
            let nm_sq = ctx.near_miss.mul(ctx.near_miss);
            for n in &near {
                if Some(n.id) == capsule_hit.map(|h| h.1) {
                    continue;
                }
                let passed = n.s >= Fx::ZERO && n.s < end_s && n.dist_sq <= nm_sq;
                let by_impact = ground.is_some_and(|g| {
                    let (a, b) = n.axis;
                    seg_seg(g - a, FxVec3::ZERO, FxVec3::ZERO, b - a).1 <= nm_sq
                });
                if passed || by_impact {
                    events.push(ev(Blow::NearMiss(n.id)));
                }
            }
            if let Some(g) = ground {
                p.pos = g;
                if bursts {
                    let surface = FxVec3::new(g.x, g.y, ctx.terrain.height_at(g.xy()));
                    events.push(ev(Blow::Burst(surface)));
                }
                ended.push((slot_id, ProjectileEnd::GroundHit));
                *slot = None;
                break;
            }
            if let Some((st, k)) = static_hit {
                p.pos = from + d * st;
                events.push(ev(if bursts {
                    Blow::Burst(p.pos)
                } else {
                    Blow::Static(k as u32, (p.pos - p.origin).xy().length())
                }));
                ended.push((slot_id, ProjectileEnd::VehicleHit));
                *slot = None;
                break;
            }
            if let Some((_, vid, h)) = box_hit {
                p.pos = h.point;
                // S7: a small-arms round through an open face or into an
                // exposed seat goes on to the crew (`damage::open_hit`);
                // S8a: one that may beat the plate, and every shield hit,
                // take the plate rule (`damage::resolve`).
                let blow = if shell || mortar || pens || h.via != armour::HitVia::Plate {
                    Blow::Armour {
                        vehicle: vid,
                        hit: h,
                        vel: p.vel,
                        origin: p.origin,
                    }
                } else {
                    Blow::Stopped(vid)
                };
                events.push(ev(blow));
                ended.push((slot_id, ProjectileEnd::VehicleHit));
                *slot = None;
                break;
            }
            if let Some((s, id)) = capsule_hit {
                p.pos = from + d * s;
                let zone = ctx.wounds.map_or(crate::wounds::ZONE_TORSO, |w| {
                    let i = id.index();
                    crate::wounds::zone_at(&ents.transform[i], &ents.combat[i], p.pos.z, w)
                });
                events.push(ev(if bursts {
                    Blow::Burst(p.pos)
                } else {
                    Blow::Hit(id, zone)
                }));
                ended.push((slot_id, ProjectileEnd::SoldierHit));
                *slot = None;
                break;
            }
            if let Some(end) = finish(p, next, ctx.terrain) {
                ended.push((slot_id, end));
                *slot = None;
                break;
            }
        }
    }
    changed
}
