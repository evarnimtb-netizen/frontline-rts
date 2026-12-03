//! Combat, casualties: kills, falls, credit and downed men.

use super::*;

impl MatchState {
    /// Turns soldier `id` into a corpse and takes him out of his squad.
    pub(crate) fn kill(
        &mut self,
        ents: &mut Entities,
        hash: &mut HashCache,
        id: SimId,
        corpse_ticks: u32,
    ) {
        let i = id.index();
        let owner = ents.owner[i].0 as usize;
        // S12 checker G4: an undressed wounded soldier (his buddies stand
        // down at his death).
        let undressed = ents.kind[i] == EntityKind::Soldier
            && ents.combat[i].wound.state == crate::wounds::WOUNDED
            && !ents.combat[i].wound.bandaged;
        // S4: what he carried (a crew weapon is dropped where he fell);
        // S5a: with the rounds left in it.
        let carried = ents.kit[i].weapon;
        let left_in = if ents.kit[i].on_sidearm {
            0
        } else {
            ents.combat[i].mag
        };
        let fell_at = ents.transform[i].pos.xy();
        // S8a: a passenger leaves his slot; his body lies on the vehicle's
        // ground level where he sat.
        if let Some(r) = ents.unit[i].riding {
            // S15 R4: a rider killed on a deck.
            if self.rider_slots_of(r.vehicle)
                && let Some(p) = self.players.get_mut(owner)
            {
                p.s15.rider_casualties = p.s15.rider_casualties.saturating_add(1);
            }
            if let Some(vs) = self.vehicles.get_mut(&r.vehicle)
                && vs.riders.get(r.slot as usize) == Some(&Some(id))
            {
                vs.riders[r.slot as usize] = None;
            }
            ents.transform[i].pos.z = ents.transform[r.vehicle.index()].pos.z;
            if let Some(p) = self.players.get_mut(owner) {
                p.s8a.riders_lost = p.s8a.riders_lost.saturating_add(1);
            }
        }
        // S9: a gun crewman leaves his slot.
        if let Some(s) = ents.unit[i].serving
            && let Some(sv) = self
                .vehicles
                .get_mut(&s.gun)
                .and_then(|v| v.served.as_mut())
            && let Some(sl) = sv.slots.get_mut(s.slot as usize)
            && sl.man == Some(id)
        {
            sl.man = None;
            // S11b X1: an infantry gun's crew counts in `s11b`.
            let inf_gun = self.vehicles.get(&s.gun).is_some_and(|v| {
                self.setup.vehicles[v.type_idx as usize].role
                    == frontline_content::VehicleRole::InfGun
            });
            if let Some(p) = self.players.get_mut(owner) {
                if inf_gun {
                    p.s11b.arty_crew_lost = p.s11b.arty_crew_lost.saturating_add(1);
                } else {
                    p.s9.gun_crew_lost = p.s9.gun_crew_lost.saturating_add(1);
                }
            }
        }
        // S10a-ai: a man killed inside an enemy wire band.
        if !self.fort.wire.is_empty()
            && !self.fort_off
            && self.fort.in_enemy_wire(
                &self.setup.forts,
                fell_at,
                PlayerId(owner as u8),
                &self.teams,
            )
            && let Some(a) = self.fort.accounts.get_mut(owner)
        {
            a.men_lost_in_wire = a.men_lost_in_wire.saturating_add(1);
        }
        ents.kind[i] = EntityKind::Corpse;
        ents.velocity[i] = Velocity::default();
        let prone = Fx::from_milli(self.setup.rules.combat.body.prone_mm as i32);
        let c = &mut ents.combat[i];
        *c = Combat {
            stance: Stance::Prone,
            height: prone,
            fire_height: prone,
            corpse: corpse_ticks.sat_u16_min1(),
            seen_by: c.seen_by,
            ..Combat::default()
        };
        ents.unit[i] = Unit::default();
        ents.kit[i] = Kit::default();
        hash.mark_entity_chunk(id.chunk());
        if let Some(p) = self.players.get_mut(owner) {
            p.losses += 1;
        }
        // S12: a downed man's casualty ends with him (none without wounds);
        // checker G4: his tender and carriers (and medics walking to him),
        // or an undressed wounded man's buddies, rejoin their squads.
        if !self.casualties.is_empty()
            && let Some(c) = self.casualties.remove(&id)
        {
            let jobs: Vec<SimId> = c
                .tend
                .map(|t| t.0)
                .into_iter()
                .chain(c.carriers.iter().flatten().copied())
                .collect();
            let reach = crate::medics::REACH_M;
            self.release_helpers(ents, hash, id, fell_at, reach, &jobs);
        } else if undressed {
            let reach = crate::medics::BUDDY_REACH_M;
            self.release_helpers(ents, hash, id, fell_at, reach, &[]);
        }
        self.leave_squad(ents, id, carried, left_in, fell_at);
    }

    /// Takes man `id` (who fell at `fell_at` carrying `carried` with
    /// `left_in` rounds in it) out of his squad: slots, focus, the AT and
    /// rifle-grenade states, a crew weapon to the squad's drops, path
    /// requests, the squad itself when he was its last man (S12: shared by
    /// `kill` and the W5 down).
    fn leave_squad(
        &mut self,
        ents: &mut Entities,
        id: SimId,
        carried: u16,
        left_in: u16,
        fell_at: FxVec2,
    ) {
        let i = id.index();
        let Some(sid) = ents.squad[i].take() else {
            return;
        };
        let Some(sq) = self.squads.get_mut(&sid) else {
            return;
        };
        if let Some(k) = sq.members.iter().position(|m| *m == id) {
            sq.members.remove(k);
            if k < sq.nav.slots.len() {
                sq.nav.slots.remove(k);
            }
        }
        if sq.focus == Some(id) {
            sq.focus = None;
        }
        // S4: a crew weapon (an AT team's launcher since S3) waits
        // `handover_ticks` for the next man (`pick_up`); other weapons stay
        // with the man who carried them.
        if let Some(p) = &mut sq.pzf
            && p.man == Some(id)
        {
            (p.man, p.target, p.aim) = (None, None, 0);
        }
        // S11b (review A-1): the rifle grenadier's aim or stow ends with
        // him (a save in this tick must load).
        if let Some(r) = &mut sq.rg
            && r.man == Some(id)
        {
            (r.man, r.target, r.aim, r.stow) = (None, None, 0, 0);
        }
        let ty = &self.setup.squad_types[sq.type_idx as usize];
        if ty.vehicle.is_none() {
            let w = &self.setup.weapons[carried as usize];
            if let Some(l) = &mut sq.launcher
                && l.carrier == Some(id)
            {
                l.carrier = None;
            }
            if w.crew && sq.drops.len() < crate::game::MAX_DROPS {
                sq.drops.push(crate::game::WeaponDrop {
                    weapon: carried,
                    at: fell_at,
                    ticks: w.handover_ticks.sat_u16(),
                    mag: left_in,
                });
            }
        }
        for q in &mut self.path_queue.queues {
            q.retain(|r| *r != PathReq::Unit(id));
        }
        if sq.members.is_empty() {
            self.lose_squad_kg(sid);
            self.squads.remove(&sid);
            // S14 C5: its clear ends with it (a save this tick must load).
            self.clears.remove(&sid);
            for q in &mut self.path_queue.queues {
                q.retain(|r| *r != PathReq::Squad(sid));
            }
        }
        // S10a: carried construction kg shrink with the squad (nothing to
        // do without any).
        if !self.fort_off {
            self.trim_carried();
        }
    }

    /// S10b: a man a mine burst dropped counts in `men_lost_to_mines`.
    pub(super) fn mine_loss(&mut self, ents: &Entities, mine_dead: &[SimId], id: SimId) {
        if !mine_dead.is_empty()
            && mine_dead.contains(&id)
            && ents.kind[id.index()] == EntityKind::Soldier
            && let Some(a) = self
                .fort
                .accounts
                .get_mut(ents.owner[id.index()].0 as usize)
        {
            a.men_lost_to_mines = a.men_lost_to_mines.saturating_add(1);
        }
    }

    /// Kills `id` and credits `by` (player, kill class) with him; `ff`: an
    /// own mission burst's (S11a2 F4: a loss, no kill).
    pub(super) fn fall(
        &mut self,
        ctx: &mut DamageCtx,
        id: SimId,
        by: (u8, u16),
        ff: bool,
        corpse_ticks: u32,
    ) {
        self.kill(ctx.ents, ctx.hash, id, corpse_ticks);
        ctx.stats.deaths += 1;
        self.credit_kill(by, ff);
    }

    /// S12 F2 (review R1): [`Self::fall`] for a man who was already down.
    fn finish(
        &mut self,
        ctx: &mut DamageCtx,
        id: SimId,
        by: (u8, u16),
        ff: bool,
        corpse_ticks: u32,
    ) {
        self.kill(ctx.ents, ctx.hash, id, corpse_ticks);
        ctx.stats.deaths += 1;
        self.credit_finish(by, ff);
    }

    /// S12 F2 (review R1): the kill credit of a downed man's death (a
    /// bleed-out, a later hit, a same-tick second hit): [`Self::credit_kill`]
    /// and, not for own fire, the hitter's `finished_by_class`, so that
    /// `kills_by - finished_by_class` counts the men killed outright and a
    /// casualty counts once, by the class that first took him out.
    pub(crate) fn credit_finish(&mut self, by: (u8, u16), ff: bool) {
        self.credit_kill(by, ff);
        if !ff
            && let Some(p) = self.players.get_mut(by.0 as usize)
            && let Some(n) = p
                .s12
                .finished_by_class
                .get_mut(kill_class::base(by.1) as usize)
        {
            *n = n.saturating_add(1);
        }
    }

    /// The kill credit of one death (S12: factored out of the Damage
    /// stage's kill loop; a bleed-out credits the last hitter the same
    /// way). `ff`: own fire (S11a2 F4: `ff_kills`, no kill).
    pub(crate) fn credit_kill(&mut self, (by, class): (u8, u16), ff: bool) {
        if ff {
            if let Some(p) = self.players.get_mut(by as usize) {
                let k = (kill_class::base(class) != kill_class::MORTAR) as usize;
                p.s11a2.ff_kills[k] = p.s11a2.ff_kills[k].saturating_add(1);
            }
            return;
        }
        if let Some(p) = self.players.get_mut(by as usize) {
            p.kills += 1;
            p.kills_by[kill_class::base(class) as usize] += 1;
            // S7: per shooting vehicle type.
            if let Some(n) =
                kill_class::vehicle(class).and_then(|t| p.s7.kills_by_vehicle.get_mut(t))
            {
                *n += 1;
            }
        }
        // S9: with a captured gun.
        if let Some(t) = kill_class::vehicle(class) {
            self.note_gun_kill(by as usize, t, 1);
        }
    }

    /// S12 W3, W5, W13: this tick's falls with wounds on, `dead` sorted by
    /// man, each man's hits in event order. A man downed before this tick
    /// dies (`downed_killed`); a standing man dies outright (`Hit::outright`,
    /// or with no room for a casualty) or goes down, and a second hit in
    /// the same tick then kills him.
    pub(super) fn resolve_falls(
        &mut self,
        ctx: &mut DamageCtx,
        dead: &[Fallen],
        mine_dead: &[SimId],
        w: &frontline_content::tuning::WoundsTuning,
        corpse_ticks: u32,
    ) {
        let mut k = 0;
        while k < dead.len() {
            let id = dead[k].0;
            let n = dead[k..].iter().take_while(|f| f.0 == id).count();
            let group = &dead[k..k + n];
            k += n;
            let i = id.index();
            let owner = ctx.ents.owner[i].0;
            let first = group[0];
            let by = (first.1, first.2);
            match ctx.ents.kind[i] {
                EntityKind::Downed => {
                    self.bump_s12(owner, |c| &mut c.downed_killed);
                    self.finish(ctx, id, by, self.teams.allied(by.0, owner), corpse_ticks);
                }
                EntityKind::Soldier => {
                    if first.3.outright(w) || self.casualties.len() >= crate::wounds::MAX_CASUALTIES
                    {
                        self.mine_loss(ctx.ents, mine_dead, id);
                        self.bump_s12(owner, |c| &mut c.killed_outright);
                        self.fall(ctx, id, by, self.teams.allied(by.0, owner), corpse_ticks);
                        continue;
                    }
                    // Checker F3: a man a mine downs counts in
                    // `men_lost_to_mines` at the down (once; his later
                    // death does not count again).
                    self.mine_loss(ctx.ents, mine_dead, id);
                    self.down(
                        ctx.ents,
                        ctx.hash,
                        Some(ctx.terrain),
                        id,
                        by,
                        ctx.tick,
                        ctx.seed,
                    );
                    if let Some(next) = group.get(1) {
                        let by2 = (next.1, next.2);
                        self.bump_s12(owner, |c| &mut c.downed_killed);
                        self.finish(ctx, id, by2, self.teams.allied(by2.0, owner), corpse_ticks);
                    }
                }
                _ => {}
            }
        }
    }

    /// Adds one to an S12 counter of player `p`.
    pub(crate) fn bump_s12(
        &mut self,
        p: u8,
        f: impl FnOnce(&mut crate::wounds::S12Counters) -> &mut u32,
    ) {
        if let Some(pl) = self.players.get_mut(p as usize) {
            let n = f(&mut pl.s12);
            *n = n.saturating_add(1);
        }
    }

    /// S12 W5: soldier `id` goes down, hit by `by` (player, kill class): he
    /// leaves his squad as [`Self::kill`] takes him out (a crew weapon to
    /// its drops), a rider is set down at his vehicle's door and a gun
    /// crewman where he stands, and he bleeds out at a seeded tick (RNG
    /// `WOUND_BLEED`, one draw). Counts `downed` for his player and
    /// `downed_by_class` for the hitter (not for own fire).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn down(
        &mut self,
        ents: &mut Entities,
        hash: &mut HashCache,
        terrain: Option<&Heightfield>,
        id: SimId,
        by: (u8, u16),
        tick: u64,
        seed: u64,
    ) {
        let i = id.index();
        let owner = ents.owner[i].0;
        let carried = ents.kit[i].weapon;
        let left_in = if ents.kit[i].on_sidearm {
            0
        } else {
            ents.combat[i].mag
        };
        // S8a: a rider leaves his slot and lies at the door.
        if let Some(r) = ents.unit[i].riding {
            // S15 R4: a rider downed on a deck.
            if self.rider_slots_of(r.vehicle)
                && let Some(p) = self.players.get_mut(owner as usize)
            {
                p.s15.rider_casualties = p.s15.rider_casualties.saturating_add(1);
            }
            if let Some(vs) = self.vehicles.get_mut(&r.vehicle)
                && vs.riders.get(r.slot as usize) == Some(&Some(id))
            {
                vs.riders[r.slot as usize] = None;
            }
            let spot = self
                .door_spot(ents, r.vehicle)
                .map(|d| d.0)
                .unwrap_or(ents.transform[r.vehicle.index()].pos.xy());
            let z = terrain.map_or(ents.transform[r.vehicle.index()].pos.z, |t| {
                t.height_at(spot)
            });
            ents.transform[i].pos = spot.extend(z);
            if let Some(p) = self.players.get_mut(owner as usize) {
                p.s8a.riders_lost = p.s8a.riders_lost.saturating_add(1);
            }
        }
        // S9: a gun crewman leaves his slot where he stands.
        if let Some(sv) = ents.unit[i].serving
            && let Some(st) = self
                .vehicles
                .get_mut(&sv.gun)
                .and_then(|v| v.served.as_mut())
            && let Some(sl) = st.slots.get_mut(sv.slot as usize)
            && sl.man == Some(id)
        {
            sl.man = None;
            let inf_gun = self.vehicles.get(&sv.gun).is_some_and(|v| {
                self.setup.vehicles[v.type_idx as usize].role
                    == frontline_content::VehicleRole::InfGun
            });
            if let Some(p) = self.players.get_mut(owner as usize) {
                if inf_gun {
                    p.s11b.arty_crew_lost = p.s11b.arty_crew_lost.saturating_add(1);
                } else {
                    p.s9.gun_crew_lost = p.s9.gun_crew_lost.saturating_add(1);
                }
            }
        }
        let fell_at = ents.transform[i].pos.xy();
        // Checker G4: an undressed wounded man's buddies stand down.
        let undressed =
            ents.combat[i].wound.state == crate::wounds::WOUNDED && !ents.combat[i].wound.bandaged;
        let sq = ents.squad[i];
        let card = sq
            .and_then(|s| self.squads.get(&s))
            .map_or(0, |q| q.type_idx);
        ents.kind[i] = EntityKind::Downed;
        ents.velocity[i] = Velocity::default();
        let prone = Fx::from_milli(self.setup.rules.combat.body.prone_mm as i32);
        let c = &mut ents.combat[i];
        let wound = crate::wounds::Wound {
            state: crate::wounds::DOWNED,
            bandaging: 0,
            by,
            ..c.wound
        };
        *c = Combat {
            hp: 1,
            stance: Stance::Prone,
            height: prone,
            fire_height: prone,
            seen_by: c.seen_by,
            wound,
            // S14 F3: a downed man keeps burning (the next pulse kills
            // him, W3); a strike in progress ends.
            close: crate::flame::Close {
                burn_until: c.close.burn_until,
                burn_by: c.close.burn_by,
                ..crate::flame::Close::default()
            },
            ..Combat::default()
        };
        ents.unit[i] = Unit::default();
        ents.kit[i] = Kit::default();
        hash.mark_entity_chunk(id.chunk());
        let w = &self.setup.rules.wounds;
        let hz = self.setup.tick_hz as i32;
        let mut rng = RngStream::new(seed, tick, id, Purpose::WOUND_BLEED);
        let bleed = rng.range_i32(
            w.down_bleed_min_s as i32 * hz,
            w.down_bleed_max_s as i32 * hz,
        );
        self.casualties.insert(
            id,
            crate::wounds::Casualty {
                from_squad: sq.unwrap_or_default(),
                card,
                bleed_out_at: tick + bleed.max(1) as u64,
                ..crate::wounds::Casualty::default()
            },
        );
        self.bump_s12(owner, |c| &mut c.downed);
        if self.teams.hostile(by.0, owner) {
            let k = kill_class::base(by.1) as usize;
            if let Some(p) = self.players.get_mut(by.0 as usize)
                && let Some(n) = p.s12.downed_by_class.get_mut(k)
            {
                *n = n.saturating_add(1);
            }
        }
        if undressed {
            let reach = crate::medics::BUDDY_REACH_M;
            self.release_helpers(ents, hash, id, fell_at, reach, &[]);
        }
        self.leave_squad(ents, id, carried, left_in, fell_at);
    }
}
