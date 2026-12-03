//! Combat, damage: explosions, bursts, fragments and suppression.

use super::*;

// ---------------------------------------------------------------- damage --

/// A burst this tick, for the snapshot.
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub(crate) struct Explosion {
    pub pos: FxVec3,
    /// Weapon index (shells) or item index (frags, satchels).
    pub weapon: u16,
    pub kind: BlastKind,
}

/// One HE burst: a mortar shell or a thrown item going off.
pub(crate) struct Burst<'a> {
    /// On the surface.
    pub pos: FxVec3,
    pub player: u8,
    pub he: &'a HeSetup,
    pub damage: u32,
    /// Suppression points at the blast point.
    pub suppression: u32,
    /// Satchel: the crater levels trenches (`Heightfield::crater_cut`).
    pub cut: bool,
    /// Crater depth roll.
    pub key: (SimId, Purpose),
    /// `game::kill_class` of the men it kills (S3 report).
    pub class: u16,
    /// S7: a thrown item going off inside an open box (vehicle, box).
    pub inside: Option<(SimId, u8)>,
    /// S10b R20: a demolition charge tamped against this piece.
    pub piece: Option<u32>,
    /// S11a2 F1: a fire-mission round's burst with `friendly_fire` on: it
    /// hurts the firing player's own men (blast, suppression, fragments),
    /// and own statics and hulls stop its fragments undamaged.
    pub ff: bool,
}

/// Mutable world parts the damage stage needs.
pub(crate) struct DamageCtx<'a> {
    pub ents: &'a mut Entities,
    pub terrain: &'a mut Heightfield,
    pub spatial: &'a SpatialHash,
    pub hash: &'a mut HashCache,
    pub stats: &'a mut Stats,
    pub seed: u64,
    pub tick: u64,
    /// S8a: passengers dropped to 0 HP inside a vehicle (`damage::deal`),
    /// killed with the rest at the end of the Damage stage.
    pub fallen: Vec<Fallen>,
    /// S11a2 F4: own men killed by an own fire-mission burst this tick
    /// (pushed on the killing hit only); the kill loop credits no kill
    /// for them.
    pub ff_dead: Vec<SimId>,
    /// S11a2 F4: own men hit by the burst being dealt (scratch, cleared
    /// per burst).
    pub ff_hit: Vec<SimId>,
    /// S12: `[wounds]` when `enabled` (set by `apply_blows`; `None`: a man
    /// at 0 HP dies, as before S12).
    pub wounds: Option<frontline_content::tuning::WoundsTuning>,
    /// S12: the downed men's spatial hash (`None` without any).
    pub downed: Option<&'a SpatialHash>,
    /// S17a T3: an ally is spared or hit as an own man.
    pub teams: Teams,
    /// S14 M3: strikers whose wind-up ended this tick, ascending id
    /// (resolved after the blows, `MatchState::resolve_strikes`).
    pub strikes: &'a [SimId],
}

/// A soldier at 0 HP this tick: `(victim, killer's player, kill class,
/// the hit)` (S12: the hit decides Downed or dead, W3).
pub(crate) type Fallen = (SimId, u8, u16, crate::wounds::Hit);

/// Takes `dmg` hit points from soldier (S12: or downed man) `id`, hit in
/// `zone` (`blast`: overpressure); one who drops to 0 joins `dead` with the
/// player who hit him, the `game::kill_class` and the hit (W1-W3 with
/// `wounds`). Returns whether this hit dropped him (S11a2 F4). S12: a man
/// already at 0 this tick who is hit again joins `dead` once more (with
/// `wounds` only: a down then a kill in one tick).
#[allow(clippy::too_many_arguments)]
pub(crate) fn hurt(
    ents: &mut Entities,
    hash: &mut HashCache,
    dead: &mut Vec<Fallen>,
    id: SimId,
    dmg: u32,
    by: (u8, u16),
    hit: (u8, bool),
    wounds: Option<&frontline_content::tuning::WoundsTuning>,
) -> bool {
    let c = &mut ents.combat[id.index()];
    if c.hp == 0 {
        // Checker F4: one more entry (the any-later-hit kill, W3) whoever
        // hit him; resolve_falls reads at most two per man.
        if wounds.is_some() && dead.iter().filter(|f| f.0 == id).count() < 2 {
            dead.push((id, by.0, by.1, crate::wounds::Hit::default()));
        }
        return false;
    }
    let fell = crate::wounds::deal(c, dmg, hit.0, hit.1, by, wounds);
    if let Some(h) = fell {
        dead.push((id, by.0, by.1, h));
    }
    hash.mark_entity_chunk(id.chunk());
    fell.is_some()
}

/// S11a2 F4: [`hurt`] by burst `b`; an own man hit by an own mission burst
/// is noted (`ff_hit`) and, on the killing hit, joins `ff_dead`. S12:
/// `zone` of a fragment hit, `None` for the overpressure.
fn hurt_by(
    ctx: &mut DamageCtx,
    dead: &mut Vec<Fallen>,
    b: &Burst,
    id: SimId,
    dmg: u32,
    zone: Option<u8>,
) {
    let hit = (zone.unwrap_or(crate::wounds::ZONE_NONE), zone.is_none());
    let killed = hurt(
        ctx.ents,
        ctx.hash,
        dead,
        id,
        dmg,
        (b.player, b.class),
        hit,
        ctx.wounds.as_ref(),
    );
    if b.ff && ctx.teams.allied(b.player, ctx.ents.owner[id.index()].0) {
        ctx.ff_hit.push(id);
        if killed {
            ctx.ff_dead.push(id);
        }
    }
}

/// Most fragment rays thrown in one tick (S3b engine budget): when this
/// tick's bursts ask for more, each throws its share, scaled down
/// proportionally (`Stats::frag_rays_capped`).
pub const MAX_FRAG_RAYS_PER_TICK: u32 = 4096;

/// A ray that starts this close to a struck vehicle's box and goes into it
/// is stopped by that vehicle (a burst on a plate) (m).
const STRUCK_PROBE: Fx = Fx::from_ratio(1, 10);

/// [`frag_share`] for the world tests.
#[cfg(test)]
pub(crate) fn frag_share_for_test(count: u32, requested: u64) -> u32 {
    frag_share(count, requested)
}

/// Fragment rays of burst `b` this tick: its `frag_count`, scaled down
/// when the tick's bursts together ask for more than the budget.
pub(super) fn frag_share(count: u32, requested: u64) -> u32 {
    let cap = MAX_FRAG_RAYS_PER_TICK as u64;
    if requested <= cap {
        count
    } else {
        (count as u64 * cap / requested) as u32
    }
}

impl MatchState {
    /// One HE burst (see the module docs): suppression within the
    /// suppression radius, overpressure within `blast_radius` with a clear
    /// line, `rays` fragment rays, the crater. `struck` is the vehicle or
    /// wreck a bursting round struck (it stops rays that go into it, and
    /// its plate hit is its damage).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn burst(
        &mut self,
        ctx: &mut DamageCtx,
        b: &Burst,
        rays: u32,
        struck: Option<SimId>,
        rules: &CombatSetup,
        dead: &mut Vec<Fallen>,
        fires: &mut FireRolls,
        events: &mut Vec<ArmourEv>,
    ) {
        let pos = b.pos;
        let blast = &rules.blast;
        let lift = FxVec3::new(pos.x, pos.y, pos.z + Fx::from_milli(blast.lift_mm as i32));
        let he = b.he;
        let blast_r: Fx = he.blast_radius.into();
        let supp_r: Fx = he.suppression_radius.into();
        let mut ids = Vec::new();
        ctx.spatial
            .for_each_near(pos.xy(), supp_r.max(blast_r), |id| ids.push(id));
        // S12 W12: downed men take blasts and fragments too.
        if let Some(dh) = ctx.downed {
            dh.for_each_near(pos.xy(), supp_r.max(blast_r), |id| ids.push(id));
        }
        ids.sort_unstable();
        ids.dedup();
        ctx.ff_hit.clear();
        for id in ids {
            let i = id.index();
            // S11a2 F2: an own mission burst spares no own man (S17a T3: an
            // ally counts as own).
            let own = ctx.teams.allied(b.player, ctx.ents.owner[i].0);
            let downed = ctx.ents.kind[i] == EntityKind::Downed;
            if (ctx.ents.kind[i] != EntityKind::Soldier && !downed) || (own && !b.ff) {
                continue;
            }
            let c = ctx.ents.combat[i];
            if c.hp == 0 {
                continue;
            }
            let body = body_point(ctx.ents.transform[i].pos, &c);
            let dist = (body - pos).length();
            if dist > supp_r && dist > blast_r {
                continue;
            }
            // S10a: overhead cover: no piece of another player between
            // (S11a2 F2: an own victim is covered by any piece, his own too).
            let skip_owner = if own { u8::MAX } else { b.player };
            let clear = ctx.terrain.line_of_sight(lift, body)
                && self.out_of_box(b, lift, body)
                && !self.piece_between(lift, body, skip_owner);
            if dist <= supp_r && !downed {
                let mut add = (b.suppression as i64 * 1000 * (supp_r - dist).raw() as i64
                    / supp_r.raw().max(1) as i64) as u32;
                if !clear {
                    add =
                        (add as u64 * rules.suppression.blast_behind_cover_pct as u64 / 100) as u32;
                }
                add_suppression(&mut ctx.ents.combat[i], add);
                ctx.hash.mark_entity_chunk(id.chunk());
            }
            // Overpressure: close in, with a clear line.
            if clear && dist <= blast_r {
                hurt_by(ctx, dead, b, id, b.damage, None);
            }
        }
        // S15 R3a: riders on a deck (not in the soldier hash) are
        // suppressed as men in the open at their vehicle's position (no
        // cover). Nothing while `[riders] enabled` is 0.
        if self.setup.rules.riders.enabled == 1 {
            self.burst_riders(ctx, b, pos, supp_r);
        }
        // S10b R20: a demolition charge's piece takes its tamped damage
        // (whatever its owner, no line check) instead of the overpressure.
        let tamped = b.piece.and_then(|pid| {
            self.statics
                .0
                .iter()
                .position(|sb| sb.of == crate::structures::StaticRef::Piece(pid))
                .map(|k| (k, pid))
        });
        if let Some((k, pid)) = tamped {
            self.demolish_piece(k, pid, b.damage, (b.player, b.class), ctx.tick);
        }
        // S6: overpressure on structure boxes and crates within the blast
        // radius with a clear line (ascending index).
        if blast_r > Fx::ZERO && !self.statics.0.is_empty() {
            let near: Vec<usize> = self
                .statics
                .0
                .iter()
                .enumerate()
                .filter(|&(k, sb)| {
                    // S17b (checker after A): an ally's boxes are spared
                    // like own ones (T3, T8).
                    tamped.is_none_or(|t| t.0 != k)
                        && ctx.teams.hostile(b.player, sb.owner)
                        && sb.reach >= Fx::ZERO
                        && crate::armour::box_dist_sq_raw(&sb.frame, pos)
                            <= (blast_r.raw() as u64).pow(2)
                        && ctx.terrain.line_of_sight(lift, sb.frame.center)
                })
                .map(|(k, _)| k)
                .collect();
            for k in near {
                self.hit_static(k, b.damage, Some((b.player, b.class)), ctx.tick);
            }
        }
        // S10a: overpressure on enemy wire (rule 4; nothing without wire).
        if !self.fort.wire.is_empty() && !self.fort_off {
            self.blast_wire(
                ctx.terrain,
                pos,
                lift,
                blast_r,
                b.damage,
                b.player,
                b.key.1 == Purpose::CHARGE_CRATER,
            );
        }
        // S10b R12: mines within the blast radius go off next tick
        // (nothing without mines).
        if !self.fort.mines.is_empty() && !self.fort_off {
            self.blast_mines(ctx.terrain, pos.xy(), lift, blast_r, ctx.tick);
        }
        self.fragments(ctx, b, rays, struck, rules, dead, fires, events);
        // S11a2 F4: the burst's own hits (wounds: men hit and still alive).
        if b.ff && !ctx.ff_hit.is_empty() {
            let mut hit = std::mem::take(&mut ctx.ff_hit);
            hit.sort_unstable();
            hit.dedup();
            let wounds = hit
                .iter()
                .filter(|id| ctx.ents.combat[id.index()].hp > 0)
                .count() as u32;
            if let Some(p) = self.players.get_mut(b.player as usize) {
                let c = &mut p.s11a2;
                c.ff_bursts = c.ff_bursts.saturating_add(1);
                c.ff_wounds = c.ff_wounds.saturating_add(wounds);
            }
            hit.clear();
            ctx.ff_hit = hit;
        }
        // S7: the exposed crew of open-topped vehicles.
        self.blast_open_crew(
            ctx,
            pos,
            he,
            b.damage,
            (b.player, b.class),
            b.inside,
            fires,
            events,
        );
        // A burst on a vehicle (or a man) well above the ground leaves it as
        // it is (S3).
        if pos.z > ctx.terrain.height_at(pos.xy()) + Fx::from_milli(blast.crater_lift_mm as i32) {
            return;
        }
        let mut rng = RngStream::new(ctx.seed, ctx.tick, b.key.0, b.key.1);
        let pct = rng.range_i32(
            blast.crater_depth_min_pct as i32,
            blast.crater_depth_max_pct as i32,
        );
        let depth = Fx::from(he.crater_depth).mul_int(pct).div_int(100);
        if b.cut {
            ctx.terrain
                .crater_cut(pos.xy(), he.crater_radius.into(), depth, ctx.tick);
        } else {
            // S3b: loose spoil (a parapet) under the burst flies.
            ctx.terrain.crater_spoil(
                pos.xy(),
                he.crater_radius.into(),
                depth,
                self.setup.rules.dig.common.spoil_crater_pct,
                ctx.tick,
            );
        }
    }

    /// S7: whether the line `from → to` from a burst inside an open box
    /// leaves it through an open face (always true for a burst outside).
    fn out_of_box(&self, b: &Burst, from: FxVec3, to: FxVec3) -> bool {
        let Some((v, bx)) = b.inside else {
            return true;
        };
        let (Some(f), Some(vs)) = (self.vderived.frame(v), self.vehicles.get(&v)) else {
            return true;
        };
        let plates = &self.armour.vehicles[vs.type_idx as usize];
        let k = (bx as usize).min((f.n_boxes as usize).max(1) - 1);
        let dir = (to - from).normalize_or_zero();
        let (_, face) = armour::exit_of(&f.boxes[k], from, dir);
        plates.face(armour::BoxPart(k as u8), face).open
    }

    /// `n` fragment rays of burst `b` (S3b, the physical-contact rule): from
    /// `combat.blast.lift_mm` above the burst, azimuth stratified (ray `k`
    /// at `k · 360° / n` plus a triangular jitter of half a stratum),
    /// elevation uniform in the HE def's band above the ground plane
    /// (`[-max, max]` for a burst well above the ground: on a vehicle or a
    /// man). S3c: a ground burst where the ground falls away within
    /// `combat.blast.frag_fall_probe_cm` (8 samples) adds rays below the
    /// band, down to the steepest fall's angle, at the band's density
    /// (at most `n` more; flat ground adds none). Each ray stops at the first enemy soldier capsule, vehicle,
    /// wreck or barrel box it meets within `frag_reach`, unless the earth
    /// stops it first (`Heightfield::segment_hit`, so trench walls and
    /// parapets block). A man struck takes `frag_damage` falling linearly
    /// to `frag_far_pct` at full reach, and the rules' hit suppression; an
    /// enemy vehicle struck in a hull side's track band takes
    /// `frag_track_damage` on that track. Friendly men are not in the way
    /// (no friendly fire); a man whose capsule holds the ray origin (the
    /// burst is on him) is left to the overpressure. RNG `FRAGMENT` /
    /// `ITEM_FRAGMENT` keyed by the burst's key, rays in order.
    #[allow(clippy::too_many_arguments)]
    fn fragments(
        &mut self,
        ctx: &mut DamageCtx,
        b: &Burst,
        n: u32,
        struck: Option<SimId>,
        rules: &CombatSetup,
        dead: &mut Vec<Fallen>,
        fires: &mut FireRolls,
        events: &mut Vec<ArmourEv>,
    ) {
        let he = b.he;
        let reach: Fx = he.frag_reach.into();
        if n == 0 || reach <= Fx::ZERO {
            return;
        }
        ctx.stats.frag_rays += n as u64;
        let pos = b.pos;
        let o = FxVec3::new(
            pos.x,
            pos.y,
            pos.z + Fx::from_milli(rules.blast.lift_mm as i32),
        );
        let air = pos.z
            > ctx.terrain.height_at(pos.xy()) + Fx::from_milli(rules.blast.crater_lift_mm as i32);
        let [e0, e1] = he.frag_elev_deg;
        let (elo, ehi) = if air {
            (armour::deg(-e1), armour::deg(e1))
        } else {
            (armour::deg(e0), armour::deg(e1))
        };
        // S3c (B8): where the ground falls away beside a ground burst,
        // extra rays go down over the fall at the band's density.
        let (fall_lo, extra) = if air || rules.blast.frag_fall_probe_cm == 0 || ehi <= elo {
            (elo, 0)
        } else {
            let r = Fx::from_ratio(rules.blast.frag_fall_probe_cm as i64, 100);
            let h0 = ctx.terrain.height_at(pos.xy());
            let mut drop = Fx::ZERO;
            for k in 0..8 {
                let (s, c) = Fx::from_ratio(k as i64 * 785, 1000).sin_cos(); // k · 45°
                let at = ctx.terrain.clamp(pos.xy() + FxVec2::new(c, s) * r);
                drop = drop.max(h0 - ctx.terrain.height_at(at));
            }
            if drop <= Fx::ZERO {
                (elo, 0)
            } else {
                let lo = elo - Fx::atan2(drop, r);
                let extra = ((n as i64 * (elo - lo).raw() as i64) / (ehi - elo).raw() as i64)
                    .clamp(0, n as i64) as u32;
                (lo, extra)
            }
        };
        // Enemy men within reach, ascending id: (id, feet, capsule).
        let mut ids = Vec::new();
        ctx.spatial
            .for_each_near(pos.xy(), reach + Fx::ONE, |id| ids.push(id));
        // S12 W12: and downed men.
        if let Some(dh) = ctx.downed {
            dh.for_each_near(pos.xy(), reach + Fx::ONE, |id| ids.push(id));
        }
        ids.sort_unstable();
        ids.dedup();
        let mut men: Vec<(SimId, FxVec3, FxVec3, FxVec3, Fx)> = Vec::new();
        for id in ids {
            let i = id.index();
            let c = &ctx.ents.combat[i];
            // S11a2 F3: an own mission burst's fragments find own men too.
            if !matches!(ctx.ents.kind[i], EntityKind::Soldier | EntityKind::Downed)
                || (ctx.teams.allied(b.player, ctx.ents.owner[i].0) && !b.ff)
                || c.hp == 0
            {
                continue;
            }
            let t = &ctx.ents.transform[i];
            let (a, e, r) = capsule(t, c, &rules.body);
            // The burst is on him: the overpressure's.
            let (_, inside) = seg_seg(o - t.pos, FxVec3::ZERO, a - t.pos, e - a);
            if inside <= r.mul(r) {
                continue;
            }
            men.push((id, t.pos, a, e, r));
        }
        // Vehicles and wrecks within reach, ascending id.
        let mut vids = Vec::new();
        if !self.vderived.frames.is_empty() {
            self.vderived
                .index
                .for_each_near(pos.xy(), reach + self.vderived.max_reach, |id| {
                    vids.push(id)
                });
            vids.sort_unstable();
            vids.dedup();
        }
        let frames: Vec<VehicleFrame> = vids
            .iter()
            .filter_map(|&id| self.vderived.frame(id).copied())
            .collect();
        let purpose = if b.key.1 == Purpose::ITEM_CRATER {
            Purpose::ITEM_FRAGMENT
        } else if b.key.1 == Purpose::COOKOFF_CRATER {
            Purpose::COOKOFF_FRAGMENT
        } else if b.key.1 == Purpose::CHARGE_CRATER {
            Purpose::CHARGE_FRAGMENT
        } else if b.key.1 == Purpose::DEMO_CRATER {
            Purpose::DEMO_FRAGMENT
        } else {
            Purpose::FRAGMENT
        };
        // S6: live static boxes within reach not of this burst's player:
        // (index, frame). S11a2 F3: an own mission burst's rays stop at own
        // boxes too (they take nothing: see the hit below).
        let statics: Vec<(usize, crate::vehicle::BoxFrame)> = self
            .statics
            .0
            .iter()
            .enumerate()
            .filter(|(_, sb)| {
                (ctx.teams.hostile(b.player, sb.owner) || b.ff)
                    && sb.reach >= Fx::ZERO
                    && armour::segment_near(o, FxVec3::ZERO, sb.frame.center, reach + sb.reach)
            })
            .map(|(k, sb)| (k, sb.frame))
            .collect();
        let mut static_hits: Vec<(usize, u32)> = Vec::new();
        // S10a: wire sections struck (rule 4), in ray order.
        let mut wire_hits: Vec<(u32, u32)> = Vec::new();
        let wire_pct = self
            .setup
            .rules
            .fortify
            .as_ref()
            .map_or(0, |f| f.wire_frag_pct);
        let mut rng = RngStream::new(ctx.seed, ctx.tick, b.key.0, purpose);
        let stratum = Fx::TAU.div_int(n as i32);
        let half = stratum.div_int(2);
        let pad = Fx::from_int(VEHICLE_SPHERE_PAD_M);
        ctx.stats.frag_rays += extra as u64;
        let mut tracks: Vec<(SimId, ComponentKind, u32)> = Vec::new();
        // S7: seats and parts of open-topped vehicles struck, in ray order.
        let mut crew: Vec<(SimId, Inner, u32)> = Vec::new();
        let x_stratum = Fx::TAU.div_int(extra.max(1) as i32);
        let x_half = x_stratum.div_int(2);
        for k in 0..n + extra {
            // The band's rays first (as without the fall), then the extra
            // ones below it.
            let el = if k < n {
                let az = stratum.mul_int(k as i32) + half + tri(&mut rng, half);
                (az, rng.range_fx(elo, ehi))
            } else {
                let j = (k - n) as i32;
                let az = x_stratum.mul_int(j) + x_half + tri(&mut rng, x_half);
                (az, rng.range_fx(fall_lo, elo))
            };
            let (az, el) = el;
            let (sa, ca) = az.sin_cos();
            let (se, ce) = el.sin_cos();
            let dir = FxVec3::new(ca.mul(ce), sa.mul(ce), se);
            let d = dir * reach;
            let mut man: Option<(Fx, usize)> = None;
            for (j, &(_, feet, a, e, r)) in men.iter().enumerate() {
                let (s, dsq) = seg_seg(o - feet, d, a - feet, e - a);
                if dsq <= r.mul(r) && man.is_none_or(|(ms, _)| s < ms) {
                    man = Some((s, j));
                }
            }
            let mut boxed: Option<(Fx, usize, ArmourHit)> = None;
            let mut blocked = false;
            for (j, f) in frames.iter().enumerate() {
                if let Some((iv, ib)) = b.inside
                    && iv == f.id
                {
                    // S7: a burst inside an open box: rays leave only
                    // through its open face (and then miss this vehicle).
                    let plates = &self.armour.vehicles[f.type_idx as usize];
                    let bx = (ib as usize).min((f.n_boxes as usize).max(1) - 1);
                    let (_, face) = armour::exit_of(&f.boxes[bx], o, dir);
                    if !plates.face(armour::BoxPart(bx as u8), face).open {
                        blocked = true;
                    }
                    continue;
                }
                if Some(f.id) == struck {
                    // A burst on its plate: rays into it stop there.
                    let probe = o + dir * STRUCK_PROBE;
                    if f.armour_boxes()
                        .iter()
                        .any(|b| armour::box_dist_sq_raw(b, probe) == 0)
                    {
                        blocked = true;
                        continue;
                    }
                    // S7: a ray leaving the plate may still reach the
                    // vehicle's exposed crew or an open face (never another
                    // of its plates: closed vehicles as before).
                    let plates = &self.armour.vehicles[f.type_idx as usize];
                    if (!plates.exposed.is_empty() || f.n_riders > 0)
                        && let Some(h) = armour::hit_armour(o, d, f, plates)
                        && h.via != armour::HitVia::Plate
                        && boxed.is_none_or(|(bt, _, _)| h.t < bt)
                    {
                        boxed = Some((h.t, j, h));
                    }
                    continue;
                }
                if !armour::segment_near(o, d, f.origin, f.reach + pad) {
                    continue;
                }
                let plates = &self.armour.vehicles[f.type_idx as usize];
                if let Some(h) = armour::hit_armour(o, d, f, plates)
                    && boxed.is_none_or(|(bt, _, _)| h.t < bt)
                {
                    boxed = Some((h.t, j, h));
                }
            }
            if blocked {
                continue;
            }
            // S6: a structure box or crate nearer than any man or vehicle
            // stops the ray (unless the earth does first).
            let sbox = statics
                .iter()
                .filter_map(|(k, f)| armour::segment_box(f, o, d).map(|h| (h.0, *k)))
                .min();
            // S10a: a fragment crossing enemy wire below its height before
            // the ray stops deals its share and flies on (rule 4).
            if !self.fort.wire.is_empty() && !self.fort_off {
                let stop = [man.map(|m| m.0), boxed.map(|x| x.0), sbox.map(|x| x.0)]
                    .into_iter()
                    .flatten()
                    .min()
                    .unwrap_or(Fx::ONE);
                for (id, f) in self.frag_wire(ctx.terrain, o, d, stop, b.player) {
                    let lost = Fx::from_int(100 - he.frag_far_pct.min(100) as i32).mul(f);
                    let pct = (Fx::from_int(100) - lost).max(Fx::ZERO);
                    let dmg = (he.frag_damage as i64 * pct.raw() as i64 / (100i64 << Fx::FRAC_BITS))
                        as u32;
                    wire_hits.push((id, dmg * wire_pct / 100));
                }
            }
            if let Some((st, k)) = sbox
                && boxed.is_none_or(|(bt, _, _)| st < bt)
                && man.is_none_or(|(ms, _)| st < ms)
            {
                // S11a2 F3: an own box only stops the ray (S17b: an
                // ally's too, T3).
                let own_box = self
                    .statics
                    .0
                    .get(k)
                    .is_some_and(|sb| ctx.teams.allied(b.player, sb.owner));
                if !own_box && ctx.terrain.segment_hit(o, o + d * st).is_none() {
                    let lost = Fx::from_int(100 - he.frag_far_pct.min(100) as i32).mul(st);
                    let pct = (Fx::from_int(100) - lost).max(Fx::ZERO);
                    let dmg = (he.frag_damage as i64 * pct.raw() as i64 / (100i64 << Fx::FRAC_BITS))
                        as u32;
                    // S10a: a piece takes a fragment only when the
                    // fragment's pen there beats its armour (S8a rule).
                    let armour = self.statics.0.get(k).map_or(0, |sb| sb.armour_mm);
                    let pierces = armour == 0
                        || Fx::from_raw(
                            ((he.frag_pen_mm as i64 * pct.raw() as i64) / 100).min(i32::MAX as i64)
                                as i32,
                        ) > Fx::from_int(armour as i32);
                    if pierces {
                        static_hits.push((k, dmg));
                    }
                    ctx.stats.frag_hits += 1;
                }
                continue;
            }
            let box_first = box_before(boxed.map(|x| x.0), man.map(|m| m.0));
            let end = match (box_first, boxed, man) {
                (true, Some((t, _, _)), _) => t,
                (false, _, Some((s, _))) => s,
                _ => continue,
            };
            if ctx.terrain.segment_hit(o, o + d * end).is_some() {
                continue;
            }
            if box_first {
                let (bt, j, h) = boxed.expect("box first");
                let f = &frames[j];
                // S17a T3 (merge review): fragments spare an ally's
                // vehicle as an own one.
                if f.wreck || ctx.teams.allied(b.player, f.owner.0) {
                    continue;
                }
                let lost = Fx::from_int(100 - he.frag_far_pct.min(100) as i32).mul(bt);
                let pct = (Fx::from_int(100) - lost).max(Fx::ZERO);
                let dmg =
                    (he.frag_damage as i64 * pct.raw() as i64 / (100i64 << Fx::FRAC_BITS)) as u32;
                // S8a thin-plate rule (S7-8): the fragment's penetration
                // falls with distance as its damage does.
                let frag_pen = Fx::from_raw(
                    ((he.frag_pen_mm as i64 * pct.raw() as i64) / 100).min(i32::MAX as i64) as i32,
                );
                let plates = &self.armour.vehicles[f.type_idx as usize];
                let pierces = |h: &ArmourHit, t: Fx| {
                    frag_pen > Fx::ZERO
                        && armour::effective_thickness(
                            armour::impact_cos(dir, h.normal),
                            t,
                            Fx::ZERO,
                        ) < frag_pen
                };
                // S8a: a shield the fragment pierces lets it on to what is
                // behind it on this vehicle (one more hit), else stops it.
                let h = match h.via {
                    armour::HitVia::Shield(k) => {
                        let t = plates.shields.get(k as usize).copied().unwrap_or(Fx::ZERO);
                        if !pierces(&h, t) {
                            continue;
                        }
                        ctx.stats.frag_plate_pierces += 1;
                        let rest = d * (Fx::ONE - bt);
                        match armour::hit_armour_past(h.point, rest, f, plates, Some(k)) {
                            Some(next) => next,
                            None => continue,
                        }
                    }
                    _ => h,
                };
                let pierced = h.via == armour::HitVia::Plate
                    && h.part != armour::BoxPart::BARREL
                    && pierces(&h, plates.face(h.part, h.face).thickness);
                if pierced {
                    ctx.stats.frag_plate_pierces += 1;
                }
                // S7: through an open face or into an exposed seat (S8a: or
                // through a thin plate): the first seat or component inside
                // takes the fragment.
                if h.via != armour::HitVia::Plate || pierced {
                    let inner = match h.via {
                        armour::HitVia::Seat(k) => Some(Inner::Seat(k)),
                        armour::HitVia::Rider(k) => Some(Inner::Rider(k)),
                        armour::HitVia::Shield(_) => None,
                        _ => {
                            let v = &self.setup.vehicles[f.type_idx as usize];
                            let boxes = crate::damage::inner_boxes(f, v);
                            let bx = (h.part.0 as usize).min((f.n_boxes as usize).max(1) - 1);
                            let len = armour::exit_of(&f.boxes[bx], h.point, dir).0;
                            crate::damage::ray_boxes(&boxes, h.point, dir * len, 1)
                                .first()
                                .map(|&k| boxes[k].1)
                        }
                    };
                    if let Some(inner) = inner
                        && dmg > 0
                    {
                        crew.push((f.id, inner, dmg));
                        ctx.stats.frag_hits += 1;
                    }
                    continue;
                }
                if he.frag_track_damage == 0 {
                    continue;
                }
                if armour::in_track_band(&h, f.hull.half.z, plates.track_band_pct) {
                    let side =
                        crate::damage::band_part(&self.setup.vehicles[f.type_idx as usize], &h);
                    match tracks.iter_mut().find(|(v, c, _)| *v == f.id && *c == side) {
                        Some(t) => t.2 += he.frag_track_damage,
                        None => tracks.push((f.id, side, he.frag_track_damage)),
                    }
                    ctx.stats.frag_hits += 1;
                }
            } else {
                let (s, j) = man.expect("man first");
                let id = men[j].0;
                // 100 % at the burst, `frag_far_pct` at full reach.
                let lost = Fx::from_int(100 - he.frag_far_pct.min(100) as i32).mul(s);
                let pct = (Fx::from_int(100) - lost).max(Fx::ZERO);
                let dmg =
                    (he.frag_damage as i64 * pct.raw() as i64 / (100i64 << Fx::FRAC_BITS)) as u32;
                add_suppression(
                    &mut ctx.ents.combat[id.index()],
                    rules.hit_suppression * 1000,
                );
                // S12 W1: the ray's own hit point.
                let zone = ctx.wounds.as_ref().map_or(crate::wounds::ZONE_TORSO, |w| {
                    let z = (o + d * s).z;
                    let i = id.index();
                    crate::wounds::zone_at(&ctx.ents.transform[i], &ctx.ents.combat[i], z, w)
                });
                // S15 P1-P3: the fragment's pen falls as its damage does.
                let pen = Fx::from_raw(
                    ((he.frag_pen_mm as i64 * pct.raw() as i64) / 100).min(i32::MAX as i64) as i32,
                );
                let dmg = self.plate_damage(
                    ctx.ents,
                    id,
                    o.xy(),
                    zone,
                    crate::s15::PlateBlow::Fragment(pen),
                    dmg,
                );
                hurt_by(ctx, dead, b, id, dmg, Some(zone));
                ctx.stats.frag_hits += 1;
            }
        }
        // S6: boxes struck, in ray order (HE: a broken box with shells or
        // explosives cooks off).
        for (k, dmg) in static_hits {
            self.hit_static(k, dmg, Some((b.player, b.class)), ctx.tick);
        }
        // S10a: wire struck, in ray order.
        let how = if b.key.1 == Purpose::CHARGE_CRATER {
            crate::fort::WireGone::Blown
        } else {
            crate::fort::WireGone::Broken
        };
        for (id, dmg) in wire_hits {
            if self
                .fort
                .hurt_wire(id, dmg, crate::ecs::PlayerId(b.player), how)
            {
                self.wire_gone(id);
            }
        }
        // Tracks struck, ascending vehicle id (no fire, no rack: no
        // knock-out).
        tracks.sort_unstable_by_key(|&(v, c, _)| (v, c));
        let mut k = 0;
        while k < tracks.len() {
            let id = tracks[k].0;
            let dealt: Vec<Dealt> = tracks[k..]
                .iter()
                .take_while(|t| t.0 == id)
                .map(|&(_, c, dmg)| Dealt {
                    inner: Inner::Part(c),
                    dmg,
                })
                .collect();
            k += dealt.len();
            if ctx.ents.kind.get(id.index()) != Some(&EntityKind::Vehicle) {
                continue;
            }
            let vs = self.vehicles.get_mut(&id).expect("vehicle state");
            vs.repairing = None;
            vs.repair_progress = 0;
            vs.last_attacker = Some(b.player);
            self.deal(
                ctx,
                id,
                &dealt,
                (b.player, kill_class::OTHER),
                id,
                fires,
                events,
                pos,
                NO_AMMO,
            );
        }
        // S7: open-topped vehicles' crew and parts struck, ascending
        // vehicle id (ray order within one).
        crew.sort_by_key(|c| c.0);
        let mut k = 0;
        while k < crew.len() {
            let id = crew[k].0;
            let dealt: Vec<Dealt> = crew[k..]
                .iter()
                .take_while(|c| c.0 == id)
                .map(|&(_, inner, dmg)| Dealt { inner, dmg })
                .collect();
            k += dealt.len();
            self.hit_open(ctx, id, &dealt, (b.player, b.class), pos, fires, events);
        }
    }
}

#[inline]
pub(crate) fn add_suppression(c: &mut Combat, milli: u32) {
    c.suppression = c.suppression.saturating_add(milli).min(100_000);
}

/// Whether a man is crouched below cover (in a trench, not on the step).
#[inline]
pub(super) fn covered(c: &Combat) -> bool {
    c.in_trench && c.height < c.fire_height
}
