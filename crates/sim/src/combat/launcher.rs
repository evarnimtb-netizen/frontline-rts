//! Combat, launchers: AT launchers, rifle grenades, single-shot AT and pick-up.

use super::*;

// ------------------------------------------------------------- launchers --

impl MatchState {
    /// Fires the AT teams' launchers (S3; see the module docs), serially in
    /// ascending squad id after [`aim_and_fire`] counted the carriers'
    /// cooldowns down. Reads the vehicle frames of this tick's Movement.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn fire_launchers(
        &mut self,
        ents: &mut Entities,
        terrain: &Heightfield,
        hash: &mut HashCache,
        seed: u64,
        tick: u64,
        out: &mut Vec<FireRequest>,
        rockets: &mut u64,
    ) {
        // S4: crew weapons of fallen men are picked up first (the
        // launcher's hand-over is one of them).
        let dropping: Vec<SquadId> = self
            .squads
            .iter()
            .filter(|(_, sq)| !sq.drops.is_empty())
            .map(|(&id, _)| id)
            .collect();
        for id in dropping {
            self.pick_up(ents, hash, id);
        }
        let ids: Vec<SquadId> = self
            .squads
            .iter()
            .filter(|(_, sq)| sq.launcher.is_some())
            .map(|(&id, _)| id)
            .collect();
        for id in ids {
            self.fire_launcher(ents, terrain, hash, seed, tick, id, out, rockets);
        }
        // S4: single-shot AT items (Panzerfausts), serially in ascending
        // squad id.
        let ids: Vec<SquadId> = self
            .squads
            .iter()
            .filter(|(_, sq)| sq.pzf.is_some())
            .map(|(&id, _)| id)
            .collect();
        for id in ids {
            self.fire_single_shot(ents, terrain, hash, seed, tick, id, out, rockets);
        }
        // S11b G2-G3: rifle grenades, serially in ascending squad id (no
        // squad holds `rg` with `[items] rifle_grenades` 0).
        let ids: Vec<SquadId> = self
            .squads
            .iter()
            .filter(|(_, sq)| sq.rg.is_some())
            .map(|(&id, _)| id)
            .collect();
        for id in ids {
            self.fire_rifle_grenades(ents, terrain, hash, seed, tick, id, out);
        }
    }

    /// S11b G2-G3 (docs/slices/S11b.md 4): squad `id`'s rifle grenades.
    /// Every third of a second with no aim and no gap, the nearest (man,
    /// seen enemy man on foot) pair inside `[min_range, range]` with a
    /// clear line of fire (at most [`LOS_TRIES`] tried) starts an aim of
    /// `windup_ticks` at the target's ground point. The aim breaks (no gap)
    /// when the man may no longer fire (the single-shot rule: pinned,
    /// ducked, riding, hold fire) or the target dies or leaves the band
    /// (he need not stay in sight). At its end the grenade flies the low root of the
    /// drag-free arc to the point (`indirect::low_root`; no root, no shot)
    /// with two `tri` draws of spread; the man stows the launcher for
    /// `stow_ticks` (his rifle silent) and the squad waits
    /// `rifle_grenade_gap_ticks`. An ordinary shell burst (`mission` 0).
    #[allow(clippy::too_many_arguments)]
    fn fire_rifle_grenades(
        &mut self,
        ents: &mut Entities,
        terrain: &Heightfield,
        hash: &mut HashCache,
        seed: u64,
        tick: u64,
        id: SquadId,
        out: &mut Vec<FireRequest>,
    ) {
        let setup = &self.setup;
        let hz = setup.tick_hz.max(1);
        let sq = &self.squads[&id];
        let ty = &setup.squad_types[sq.type_idx as usize];
        let k = ItemKind::RifleGrenade.index();
        let Some((_, it)) = ty.kit(&setup.items, ItemKind::RifleGrenade) else {
            return;
        };
        let Some(wi) = it.weapon else { return };
        let w = &setup.weapons[wi as usize];
        let Some(ammo) = w.ammo else { return };
        let speed: Fx = setup
            .ammo
            .get(ammo as usize)
            .map_or(w.muzzle_speed, |a| a.speed)
            .into();
        let mut p = sq.rg.expect("rifle-grenade squad");
        let before = p;
        p.gap = p.gap.saturating_sub(1);
        p.search = p.search.saturating_sub(1);
        let body = &setup.rules.combat.body;
        let owner = sq.owner;
        let band = |from: FxVec2, at: FxVec2| {
            let d = (at - from).length_sq_raw();
            range_sq(it.range_min.into()) <= d && d <= range_sq(it.range_max.into())
        };
        // Whether man `m` may fire one now (the single-shot rule).
        let able = |ents: &Entities, m: SimId| {
            let i = m.index();
            sq.members.contains(&m)
                && ents.kind[i] == EntityKind::Soldier
                && ents.kit[i].items[k] > 0
                && ents.kit[i].windup.is_none()
                && !ents.combat[i].ducked
                && !ents.combat[i].pinned
                && ents.unit[i].riding.is_none()
                && match engage_of(&sq.order, &ents.unit[i]) {
                    Engage::Never => false,
                    Engage::Still => is_still(&ents.velocity[i], body),
                    Engage::Always => true,
                }
        };
        // An enemy man on foot this owner sees.
        let foe = |ents: &Entities, t: SimId| {
            let ti = t.index();
            ents.kind.get(ti) == Some(&EntityKind::Soldier)
                && self.teams.hostile_id(owner, ents.owner[ti])
                && ents.unit[ti].riding.is_none()
                && self.teams.sees(owner.0, ents.combat[ti].seen_by)
        };
        if let Some(m) = p.man {
            let i = m.index();
            if p.aim > 0 {
                let from = ents.transform[i].pos.xy();
                // The target must live and stay in the band (spec 5); he
                // need not stay in sight while the launcher is fitted.
                let ok = able(ents, m)
                    && p.target.is_some_and(|t| {
                        // Ids are not generational (review A-2): a slot
                        // reused by an own man is not the target.
                        ents.kind.get(t.index()) == Some(&EntityKind::Soldier)
                            && self.teams.hostile_id(owner, ents.owner[t.index()])
                            && band(from, ents.transform[t.index()].pos.xy())
                    })
                    && band(from, p.at);
                if !ok {
                    // A broken aim: no gap.
                    (p.man, p.target, p.aim) = (None, None, 0);
                } else {
                    // Fitting and aiming: his rifle waits.
                    let ws = &mut ents.weapon[i];
                    ws.cooldown = ws.cooldown.max(2);
                    hash.mark_entity_chunk(m.chunk());
                    p.aim -= 1;
                    if p.aim == 0 {
                        let muzzle = muzzle(ents.transform[i].pos, &ents.combat[i], body);
                        let to = FxVec3::new(p.at.x, p.at.y, terrain.height_at(p.at));
                        p.target = None;
                        p.man = None;
                        if let Some((vel, flight)) = crate::indirect::low_root(muzzle, to, speed) {
                            let spread = Fx::from_raw(
                                (Fx::from(w.spread).raw() as i64
                                    * training_of(setup, sq).spread_pct as i64
                                    / 100)
                                    .clamp(0, i32::MAX as i64)
                                    as i32,
                            );
                            let dir = vel.normalize_or_zero();
                            let right = FxVec3::new(-dir.y, dir.x, Fx::ZERO).normalize_or_zero();
                            let up = FxVec3::new(Fx::ZERO, Fx::ZERO, Fx::ONE);
                            let mut rng = RngStream::new(seed, tick, m, Purpose::RIFLE_GRENADE);
                            let (a, b) = (tri(&mut rng, spread), tri(&mut rng, spread));
                            let shot = vel + (right * a + up * b) * speed;
                            let ttl = (flight.mul_int(5).div_int(4).mul_int(SUBSTEP_HZ).floor_int()
                                + 2)
                            .clamp(2, u16::MAX as i32) as u16;
                            out.push(FireRequest {
                                shooter: m,
                                seq: 0,
                                pos: muzzle,
                                vel: shot,
                                weapon: wi,
                                player: owner.0,
                                ttl: ttl.max(round_ttl(w)),
                                he: true,
                                ammo,
                                mission: 0,
                                flame: false,
                            });
                            ents.kit[i].items[k] -= 1;
                            ents.combat[i].since_shot = 0;
                            if let Some(pl) = self.players.get_mut(owner.0 as usize) {
                                pl.s11b.rg_fired += 1;
                            }
                            p.gap = setup.rules.items.rifle_grenade_gap_ticks.sat_u16();
                            p.stow = it.stow_ticks.sat_u16();
                            if p.stow > 0 {
                                p.man = Some(m);
                                let ws = &mut ents.weapon[i];
                                ws.cooldown = ws.cooldown.max(2);
                            }
                        }
                    }
                }
            } else if p.stow > 0 {
                // Stowing the launcher: his rifle stays silent.
                if sq.members.contains(&m) && ents.kind[i] == EntityKind::Soldier {
                    p.stow -= 1;
                    let ws = &mut ents.weapon[i];
                    ws.cooldown = ws.cooldown.max(2);
                    hash.mark_entity_chunk(m.chunk());
                } else {
                    p.stow = 0;
                }
                if p.stow == 0 {
                    p.man = None;
                }
            }
        }
        if p.man.is_none() && p.gap == 0 && p.search == 0 {
            p.search = (hz / 3).max(1) as u16;
            // (distance², man, target): nearest first, ties by ids.
            let mut cands: Vec<(u64, SimId, SimId)> = Vec::new();
            for &m in &sq.members {
                if !able(ents, m) {
                    continue;
                }
                let at = ents.transform[m.index()].pos.xy();
                for t in ents.soldiers() {
                    if !foe(ents, t) {
                        continue;
                    }
                    let tp = ents.transform[t.index()].pos.xy();
                    if band(at, tp) {
                        cands.push(((tp - at).length_sq_raw(), m, t));
                    }
                }
            }
            cands.sort_unstable();
            for &(_, m, t) in cands.iter().take(LOS_TRIES) {
                let i = m.index();
                let from = muzzle(ents.transform[i].pos, &ents.combat[i], body);
                let ti = t.index();
                let aim = aim_point(ents.transform[ti].pos, &ents.combat[ti], body);
                if !terrain.line_of_sight(from, aim) || self.smoke_blocks(from, aim, tick, (t, m)) {
                    continue;
                }
                p.man = Some(m);
                p.target = Some(t);
                p.at = ents.transform[ti].pos.xy();
                p.aim = it.windup_ticks.sat_u16_min1();
                let ws = &mut ents.weapon[i];
                ws.cooldown = ws.cooldown.max(2);
                hash.mark_entity_chunk(m.chunk());
                break;
            }
        }
        if p != before {
            self.squads.get_mut(&id).expect("live").rg = Some(p);
        }
    }

    /// S4 single-shot AT items (module docs "Panzerfaust"): the squad's
    /// man with one aims `windup_ticks` at a seen enemy vehicle within the
    /// item weapon's engagement distance, then fires it as that launcher
    /// weapon (a physical round, a shell slot) and the tube is spent; his
    /// own weapon is idle while he aims. One per squad per
    /// `items.single_shot_gap_ticks`; the `AttackUnit` vehicle first.
    #[allow(clippy::too_many_arguments)]
    fn fire_single_shot(
        &mut self,
        ents: &mut Entities,
        terrain: &Heightfield,
        hash: &mut HashCache,
        seed: u64,
        tick: u64,
        id: SquadId,
        out: &mut Vec<FireRequest>,
        rockets: &mut u64,
    ) {
        let setup = &self.setup;
        let hz = setup.tick_hz.max(1);
        let sq = &self.squads[&id];
        let ty = &setup.squad_types[sq.type_idx as usize];
        let k = ItemKind::SingleShotAt.index();
        let Some((_, it)) = ty.kit(&setup.items, ItemKind::SingleShotAt) else {
            return;
        };
        let Some(wi) = it.weapon else { return };
        let w = &setup.weapons[wi as usize];
        let mut p = sq.pzf.expect("single-shot squad");
        let before = p;
        p.gap = p.gap.saturating_sub(1);
        p.search = p.search.saturating_sub(1);
        let body = &setup.rules.combat.body;
        let owner = sq.owner;
        // Whether man `m` may fire one now (the launcher carrier's rule).
        let able = |ents: &Entities, m: SimId| {
            let i = m.index();
            ents.kit[i].items[k] > 0
                && ents.kit[i].windup.is_none()
                && !ents.combat[i].ducked
                && !ents.combat[i].pinned
                && ents.unit[i].riding.is_none()
                && match engage_of(&sq.order, &ents.unit[i]) {
                    Engage::Never => false,
                    Engage::Still => is_still(&ents.velocity[i], body),
                    Engage::Always => true,
                }
        };
        if let (Some(m), Some(t)) = (p.man, p.target) {
            let i = m.index();
            let ok = sq.members.contains(&m)
                && able(ents, m)
                && self.launcher_target_ok(ents, owner, ents.transform[i].pos.xy(), w, t);
            if !ok {
                (p.man, p.target, p.aim) = (None, None, 0);
            } else {
                // Aiming: his own weapon waits.
                let ws = &mut ents.weapon[i];
                ws.cooldown = ws.cooldown.max(2);
                hash.mark_entity_chunk(m.chunk());
                p.aim = p.aim.saturating_sub(1);
                if p.aim == 0 {
                    let from = muzzle(ents.transform[i].pos, &ents.combat[i], body);
                    if let (Some(ammo), Some(tf)) = (w.ammo, self.vderived.frame(t)) {
                        let at = crate::gunnery::aim_at(from, tf, p.aim_turret);
                        let speed: Fx = setup
                            .ammo
                            .get(ammo as usize)
                            .map_or(w.muzzle_speed, |a| a.speed)
                            .into();
                        let vr = &setup.rules.vehicles;
                        let vel = self.vehicles.get(&t).map_or(FxVec2::ZERO, |v| {
                            if v.avg_vel.length() > Fx::from(vr.moving_speed) {
                                crate::gunnery::lead_estimate(
                                    v.avg_vel,
                                    seed,
                                    m,
                                    t,
                                    ents.kit[i].items[k],
                                    vr.gunnery.lead_error_pct,
                                    0,
                                    100,
                                )
                            } else {
                                v.avg_vel
                            }
                        });
                        let (dir, _) = crate::gunnery::solution(from, at, vel, speed);
                        let dist = (at - from).length();
                        let still = is_still(&ents.velocity[i], body);
                        let pct = spread_pct(
                            &setup.rules.combat,
                            &ents.combat[i],
                            !still,
                            dist,
                            w.range_max.into(),
                        ) * training_of(setup, sq).spread_pct as i64
                            / 100;
                        let spread = Fx::from_raw(
                            (Fx::from(w.spread).raw() as i64 * pct / 100).min(i32::MAX as i64)
                                as i32,
                        );
                        let mut rng = RngStream::new(seed, tick, m, Purpose::SINGLE_SHOT);
                        let right = FxVec3::new(-dir.y, dir.x, Fx::ZERO).normalize_or_zero();
                        let up = FxVec3::new(Fx::ZERO, Fx::ZERO, Fx::ONE);
                        let shot =
                            (dir + right * tri(&mut rng, spread) + up * tri(&mut rng, spread))
                                .normalize_or_zero();
                        out.push(FireRequest {
                            shooter: m,
                            seq: 0,
                            pos: from,
                            vel: shot * speed,
                            weapon: wi,
                            player: owner.0,
                            ttl: round_ttl(w),
                            he: true,
                            ammo,
                            mission: 0,
                            flame: false,
                        });
                        *rockets += 1;
                        ents.kit[i].items[k] -= 1;
                        ents.combat[i].since_shot = 0;
                        let ws = &mut ents.weapon[i];
                        ws.cooldown = ws.cooldown.max((hz / 2) as u16);
                        if let Some(pl) = self.players.get_mut(owner.0 as usize) {
                            pl.s4.single_shots += 1;
                        }
                    }
                    p.gap = setup.rules.items.single_shot_gap_ticks.sat_u16();
                    (p.man, p.target) = (None, None);
                }
            }
        }
        if p.man.is_none() && p.gap == 0 && p.search == 0 {
            p.search = (hz / 3).max(1) as u16;
            // The `AttackUnit` vehicle first, then the nearest (man,
            // vehicle) pair; at most `LOS_TRIES` lines of fire tried.
            let mut cands: Vec<(u64, SimId, SimId)> = Vec::new();
            for &m in &sq.members {
                if !able(ents, m) {
                    continue;
                }
                let at = ents.transform[m.index()].pos.xy();
                for (&t, ts) in &self.vehicles {
                    if ts.wreck_tick.is_some() || !self.launcher_target_ok(ents, owner, at, w, t) {
                        continue;
                    }
                    let d = (ents.transform[t.index()].pos.xy() - at).length_sq_raw();
                    let key = if p.attack == Some(t) { d / 4 } else { d.max(1) };
                    cands.push((key, m, t));
                }
            }
            cands.sort_unstable();
            for &(_, m, t) in cands.iter().take(LOS_TRIES) {
                let i = m.index();
                let from = muzzle(ents.transform[i].pos, &ents.combat[i], body);
                let Some(tf) = self.vderived.frame(t) else {
                    continue;
                };
                let Some(part) = crate::gunnery::aim_choice(from, tf, terrain) else {
                    continue;
                };
                let at = crate::gunnery::aim_at(from, tf, part != armour::BoxPart::HULL);
                if self.smoke_blocks(from, at, tick, (t, m)) {
                    continue;
                }
                p.man = Some(m);
                p.target = Some(t);
                p.aim_turret = part != armour::BoxPart::HULL;
                p.aim = it.windup_ticks.sat_u16_min1();
                let ws = &mut ents.weapon[i];
                ws.cooldown = ws.cooldown.max(2);
                hash.mark_entity_chunk(m.chunk());
                break;
            }
        }
        if p != before {
            self.squads.get_mut(&id).expect("live").pzf = Some(p);
        }
    }

    /// S4 crew weapons (module docs "Crew weapons"): counts squad `id`'s
    /// drops down; a drop whose time ran out goes to the nearest living
    /// man not carrying a crew weapon (crew assistants and ammo bearers
    /// first, ties by ascending id), who drops his own weapon and takes
    /// aim afresh. With nobody to take it, it is lost.
    fn pick_up(&mut self, ents: &mut Entities, hash: &mut HashCache, id: SquadId) {
        use frontline_content::setup::member_trait;
        let setup = &self.setup;
        let sq = self.squads.get_mut(&id).expect("live");
        let ty = &setup.squad_types[sq.type_idx as usize];
        let mut k = 0;
        while k < sq.drops.len() {
            let d = &mut sq.drops[k];
            d.ticks = d.ticks.saturating_sub(1);
            if d.ticks > 0 {
                k += 1;
                continue;
            }
            let d = sq.drops.remove(k);
            // S4 review L5: only a man within reach of the weapon takes it.
            let reach = range_sq(Fx::from_int(
                setup.rules.items.crew_pickup_reach_m.min(i32::MAX as u32) as i32,
            ));
            let mut candidates = 0u32;
            let picker = sq
                .members
                .iter()
                .copied()
                .filter(|m| !setup.weapons[ents.kit[m.index()].weapon as usize].crew)
                .inspect(|_| candidates += 1)
                .filter(|m| (ents.transform[m.index()].pos.xy() - d.at).length_sq_raw() <= reach)
                .min_by_key(|m| {
                    let kit = &ents.kit[m.index()];
                    let traits = ty.members.get(kit.slot as usize).map_or(0, |s| s.traits);
                    let helper =
                        traits & (member_trait::CREW_ASSISTANT | member_trait::AMMO_BEARER);
                    let dist = (ents.transform[m.index()].pos.xy() - d.at).length_sq_raw();
                    (helper == 0, dist, m.0)
                });
            let Some(p) = picker else {
                if candidates > 0 {
                    // Men left, none near: it waits (checked every tick).
                    sq.drops
                        .insert(k, crate::game::WeaponDrop { ticks: 1, ..d });
                    k += 1;
                }
                continue;
            };
            let i = p.index();
            let w = &setup.weapons[d.weapon as usize];
            // S5a: the rounds in his own weapon go back to his pouches.
            if crate::supply::counted(ty) {
                let own = &setup.weapons[crate::supply::active_weapon(ty, &ents.kit[i]) as usize];
                if let Some(k) = ty.feed_slot(own)
                    && own.he.is_none()
                {
                    let back = ents.combat[i].mag;
                    ents.kit[i].rounds[k] = ents.kit[i].rounds[k].saturating_add(back);
                }
                ents.kit[i].on_sidearm = false;
            }
            ents.kit[i].weapon = d.weapon;
            // He drops his own weapon and target and takes aim afresh.
            ents.combat[i].target = None;
            ents.combat[i].retarget = 0;
            // A fresh belt (S5a: the rounds left in it); never the count of
            // the magazine he just emptied into his pouches.
            ents.combat[i].mag = if crate::supply::counted(ty) {
                d.mag
            } else {
                w.magazine.sat_u16()
            };
            match &mut sq.launcher {
                Some(l) if d.weapon == ty.weapon && l.carrier.is_none() => l.carrier = Some(p),
                // A gun or tube is set up again.
                _ => ents.combat[i].still = 0,
            }
            hash.mark_entity_chunk(p.chunk());
            if let Some(pl) = self.players.get_mut(sq.owner.0 as usize) {
                pl.s4.pickups += 1;
            }
            self.pickup_events.push(crate::game::PickupEvent {
                squad: id,
                man: p,
                weapon: d.weapon,
            });
        }
    }

    /// Whether vehicle `t` is a launcher target for a man of `owner` at
    /// `from` with weapon `w`: a live enemy vehicle he sees within the
    /// engagement distance for its motion (`engage_still`, or
    /// `engage_moving` above the rules' moving speed), whatever the man's
    /// fire mode (S5a-30 (A): a man holding fire in an ambush fires by the
    /// same rule).
    fn launcher_target_ok(
        &self,
        ents: &Entities,
        owner: PlayerId,
        from: FxVec2,
        w: &WeaponSetup,
        t: SimId,
    ) -> bool {
        let ti = t.index();
        if ents.kind.get(ti) != Some(&EntityKind::Vehicle)
            || !self.teams.hostile_id(owner, ents.owner[ti])
            || !self.teams.sees(owner.0, ents.combat[ti].seen_by)
        {
            return false;
        }
        let Some(vs) = self.vehicles.get(&t) else {
            return false;
        };
        let moving = vs.avg_vel.length() > Fx::from(self.setup.rules.vehicles.moving_speed);
        let reach: Fx = if moving {
            w.engage_moving.into()
        } else {
            w.engage_still.into()
        };
        let reach = reach.min(w.range_max.into());
        (ents.transform[ti].pos.xy() - from).length_sq_raw() <= range_sq(reach)
    }

    #[allow(clippy::too_many_arguments)]
    fn fire_launcher(
        &mut self,
        ents: &mut Entities,
        terrain: &Heightfield,
        hash: &mut HashCache,
        seed: u64,
        tick: u64,
        id: SquadId,
        out: &mut Vec<FireRequest>,
        rockets: &mut u64,
    ) {
        let setup = &self.setup;
        let hz = setup.tick_hz.max(1);
        let sq = &self.squads[&id];
        let ty = &setup.squad_types[sq.type_idx as usize];
        let w = &setup.weapons[ty.weapon as usize];
        let mut l = sq.launcher.clone().expect("launcher squad");
        // S4: while the carrier's launcher waits for the next man (a
        // `WeaponDrop`, picked up in `pick_up`), nobody fires it.
        let Some(c) = l.carrier else {
            self.squads.get_mut(&id).expect("live").launcher = Some(l);
            return;
        };
        let i = c.index();
        let owner = ents.owner[i];
        let pos = ents.transform[i].pos;
        let body = &self.setup.rules.combat.body;
        let still = is_still(&ents.velocity[i], body);
        let may = ents.kit[i].windup.is_none()
            && !ents.combat[i].ducked
            && l.rounds > 0
            // S8a: not from a transport.
            && ents.unit[i].riding.is_none()
            && match engage_of(&sq.order, &ents.unit[i]) {
                Engage::Never => false,
                Engage::Still => still,
                Engage::Always => true,
            };
        let loader = sq.members.len() >= 2;
        hash.mark_entity_chunk(c.chunk());
        if !may {
            ents.combat[i].target = None;
            self.squads.get_mut(&id).expect("live").launcher = Some(l);
            return;
        }
        let from = muzzle(pos, &ents.combat[i], &self.setup.rules.combat.body);
        let ok = |t: SimId| self.launcher_target_ok(ents, owner, pos.xy(), w, t);
        let before = ents.combat[i].target;
        let mut target = before.filter(|&t| ok(t));
        if target.is_none() || ents.combat[i].retarget == 0 {
            // The ordered vehicle first, then the nearest; at most
            // `LOS_TRIES` candidates get a line-of-fire check.
            let mut cands: Vec<(u64, SimId)> = Vec::new();
            for (&t, ts) in &self.vehicles {
                if ts.wreck_tick.is_some() || !ok(t) {
                    continue;
                }
                let d = (ents.transform[t.index()].pos.xy() - pos.xy()).length_sq_raw();
                cands.push((if l.attack == Some(t) { 0 } else { d.max(1) }, t));
            }
            cands.sort_unstable();
            target = None;
            for &(_, t) in cands.iter().take(LOS_TRIES) {
                let Some(tf) = self.vderived.frame(t) else {
                    continue;
                };
                let Some(part) = crate::gunnery::aim_choice(from, tf, terrain) else {
                    continue;
                };
                let at = crate::gunnery::aim_at(from, tf, part != armour::BoxPart::HULL);
                if self.smoke_blocks(from, at, tick, (t, c)) {
                    continue;
                }
                target = Some(t);
                l.aim_turret = part != armour::BoxPart::HULL;
                break;
            }
            ents.combat[i].retarget = if target.is_some() { hz } else { hz / 3 }.max(1) as u16;
            if target.is_some() && before.is_none() {
                // Aim (and rise to the fire step) before the first rocket.
                let ws = &mut ents.weapon[i];
                ws.cooldown = ws.cooldown.max((hz / 2) as u16);
            }
        }
        ents.combat[i].target = target;
        let fire = target.filter(|_| {
            ents.weapon[i].cooldown == 0 && (ents.combat[i].still as u32) >= w.setup_ticks
        });
        if let (Some(t), Some(ammo)) = (fire, w.ammo)
            && let Some(tf) = self.vderived.frame(t)
        {
            let at = crate::gunnery::aim_at(from, tf, l.aim_turret);
            let speed: Fx = setup
                .ammo
                .get(ammo as usize)
                .map_or(w.muzzle_speed, |a| a.speed)
                .into();
            // S3b: the gunner's estimate of a moving vehicle's velocity
            // (no ranging in: each rocket, by the carrier's shot count).
            let vr = &setup.rules.vehicles;
            let vel = self.vehicles.get(&t).map_or(FxVec2::ZERO, |v| {
                if v.avg_vel.length() > Fx::from(vr.moving_speed) {
                    crate::gunnery::lead_estimate(
                        v.avg_vel,
                        seed,
                        c,
                        t,
                        ents.weapon[i].shots as u8,
                        vr.gunnery.lead_error_pct,
                        0,
                        100,
                    )
                } else {
                    v.avg_vel
                }
            });
            let (dir, _) = crate::gunnery::solution(from, at, vel, speed);
            let dist = (at - from).length();
            let pct = spread_pct(
                &setup.rules.combat,
                &ents.combat[i],
                !still,
                dist,
                w.range_max.into(),
            );
            let spread = Fx::from_raw(
                (Fx::from(w.spread).raw() as i64 * pct / 100).min(i32::MAX as i64) as i32,
            );
            let mut rng = RngStream::new(seed, tick, c, Purpose::AIM);
            let right = FxVec3::new(-dir.y, dir.x, Fx::ZERO).normalize_or_zero();
            let up = FxVec3::new(Fx::ZERO, Fx::ZERO, Fx::ONE);
            let shot = (dir + right * tri(&mut rng, spread) + up * tri(&mut rng, spread))
                .normalize_or_zero();
            out.push(FireRequest {
                shooter: c,
                seq: 0,
                pos: from,
                vel: shot * speed,
                weapon: ty.weapon,
                player: owner.0,
                ttl: round_ttl(w),
                he: true,
                ammo,
                mission: 0,
                flame: false,
            });
            l.rounds -= 1;
            *rockets += 1;
            self.players[owner.0 as usize].rockets += 1;
            let ws = &mut ents.weapon[i];
            ws.shots = ws.shots.wrapping_add(1);
            // 16 s without the loader (the gunner loads himself).
            let reload = w.reload_ticks * if loader { 1 } else { 2 };
            ws.cooldown = reload.sat_u16();
            ents.combat[i].since_shot = 0;
        }
        self.squads.get_mut(&id).expect("live").launcher = Some(l);
    }
}
