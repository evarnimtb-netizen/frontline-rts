//! Combat, mortars: the mortar squads' fire missions.

use super::*;

// --------------------------------------------------------------- mortars --

impl MatchState {
    /// Fires the mortar squads' fire missions (see the module docs and
    /// `crate::fire_mission`). Runs after [`aim_and_fire`] counted their
    /// cooldowns down; squads in ascending id.
    pub(crate) fn fire_mortars(
        &mut self,
        ents: &mut Entities,
        terrain: &Heightfield,
        hash: &mut HashCache,
        seed: u64,
        tick: u64,
        out: &mut Vec<FireRequest>,
    ) {
        let ids: Vec<SquadId> = self
            .squads
            .iter()
            .filter(|(_, sq)| {
                !sq.members.is_empty() && matches!(sq.order, Order::FireMission { .. })
            })
            .map(|(&id, _)| id)
            .collect();
        let mut repath = Vec::new();
        for id in ids {
            if let Some(spot) = self.fire_mission_tick(ents, terrain, hash, seed, tick, id, out) {
                repath.push((id, spot));
            }
        }
        for (id, spot) in repath {
            self.request_path(id, spot);
        }
    }

    /// One squad's mission this tick; `Some(spot)`: walk there (back into
    /// range).
    #[allow(clippy::too_many_arguments)]
    fn fire_mission_tick(
        &mut self,
        ents: &mut Entities,
        terrain: &Heightfield,
        hash: &mut HashCache,
        seed: u64,
        tick: u64,
        id: SquadId,
        out: &mut Vec<FireRequest>,
    ) -> Option<FxVec2> {
        use crate::fire_mission::{mode, phase};
        let setup = &self.setup;
        let mortar = &setup.rules.combat.mortar;
        let per_point = setup.rules.combat.suppression.spread_per_point_pct as i64;
        let hz = setup.tick_hz as u64;
        let sq = &self.squads[&id];
        // S4: the first man in formation order carrying a mortar who is
        // not detached fires it (with every one of them detached or fallen,
        // nobody).
        let gunner = self.mortar_gunner(ents, sq)?;
        let Order::FireMission { target, rounds, m } = sq.order else {
            return None;
        };
        if sq.nav.phase != NavPhase::Holding || rounds == 0 {
            return None;
        }
        let wi = ents.kit[gunner.index()].weapon;
        let w = &setup.weapons[wi as usize];
        let i = gunner.index();
        let pos = ents.transform[i].pos;
        let d = (target - pos.xy()).length();
        let (min, max): (Fx, Fx) = (w.range_min.into(), w.range_max.into());
        if d < min || d > max {
            // Holding out of range (the gunner fell and the next man stands
            // elsewhere, or the walk ended short): walk to 90 % of the range
            // again, unless the last walk already went for that spot; then
            // it cannot be reached and the order ends.
            let facing = (target - pos.xy()).normalize_or_zero();
            let spot = terrain.clamp(target - facing * max.mul_int(9).div_int(10));
            let tried = (spot - sq.nav.goal).length_sq_raw()
                <= range_sq(Fx::from_int(mortar.barrage_retry_m as i32));
            if d < min || tried {
                self.end_mission(id, ents, tick);
                return None;
            }
            return Some(spot);
        }
        let fm = setup.rules.fire_mission.clone();
        let mut m = m;
        let mut obs_mode = None;
        if let Some(fm) = &fm {
            if tick < m.ready_at {
                return None;
            }
            if m.wait_burst {
                if tick < m.burst_by {
                    return None;
                }
                // The adjusting round never burst (off the map, expired).
                m.wait_burst = false;
                m.ready_at = tick + fm.adjust_wait_s as u64 * hz;
                self.set_mission(id, m);
                return None;
            }
            if ents.weapon[i].cooldown > 0 || (ents.combat[i].still as u32) < w.setup_ticks {
                return None;
            }
            let (new, obs) = self.mode_for(ents, terrain, id, pos.xy(), target, tick);
            let counters = &mut self.players[sq.owner.0 as usize].fm;
            if m.phase == phase::LAYING {
                // The mode at order time gave the start error; an observer
                // lost (or gained) while laying counts as a change.
                if m.mode != mode::MAP && new == mode::MAP {
                    counters.downgrades += 1;
                } else if m.mode == mode::MAP && new != mode::MAP {
                    counters.upgrades += 1;
                }
                m.phase = if new == mode::MAP
                    || (m.ranged && m.offset.length() <= Fx::from_int(fm.ffe_error_m as i32))
                {
                    phase::EFFECT
                } else {
                    phase::ADJUST
                };
            } else if m.mode == mode::MAP && new != mode::MAP {
                // The point came into a linked observer's view: range in
                // from the map-fire offset.
                m.phase = phase::ADJUST;
                m.adjust = 0;
                counters.upgrades += 1;
            } else if m.mode != mode::MAP && new == mode::MAP {
                // The observer is lost: fire on the last data.
                m.phase = phase::EFFECT;
                counters.downgrades += 1;
            }
            // Fire for effect once an observer saw a round land close
            // enough, or after the most adjusting rounds (an observer who
            // never sees one land never calls it on the error alone).
            if m.phase == phase::ADJUST
                && m.adjust > 0
                && ((m.seen > 0 && m.offset.length() <= Fx::from_int(fm.ffe_error_m as i32))
                    || m.adjust as u32 >= fm.adjust_rounds_max)
            {
                m.phase = phase::EFFECT;
            }
            m.mode = new;
            m.observer = obs;
            obs_mode = Some(new);
        } else if ents.weapon[i].cooldown > 0 || (ents.combat[i].still as u32) < w.setup_ticks {
            return None;
        }
        // Aim: the mission's offset, then the precision spread on top.
        let c = &ents.combat[i];
        let mut rng = RngStream::new(seed, tick, gunner, Purpose::SHELL_AIM);
        let pct = 100 + (c.suppression / 1000) as i64 * per_point / 100;
        // S15 X2: no own bomb left, a foreign one flies at `spread_pct`.
        let foreign = w.foreign_feed.filter(|_| {
            !crate::supply::own_bomb_left(&self.setup, ents, &sq.members, sq.type_idx, gunner, wi)
        });
        let pct = foreign.map_or(pct, |f| pct * f.spread_pct as i64 / 100);
        let sp = d.mul(w.spread.into()).raw() as i64 * pct / 100;
        let sp = Fx::from_raw(sp.min(i32::MAX as i64) as i32);
        let aim_xy =
            terrain.clamp(target + m.offset + FxVec2::new(tri(&mut rng, sp), tri(&mut rng, sp)));
        let from = FxVec3::new(
            pos.x,
            pos.y,
            pos.z + Fx::from_milli(mortar.muzzle_mm as i32),
        );
        let (vel, flight, charge) = match &w.indirect {
            Some(ind) => {
                let to = aim_xy.extend(terrain.height_at(aim_xy));
                let Some(shot) = crate::indirect::solve(ind, from, to) else {
                    // No charge reaches from here: the mission ends.
                    self.players[sq.owner.0 as usize].fm.no_solution += 1;
                    self.end_mission(id, ents, tick);
                    return None;
                };
                (shot.vel, shot.flight, shot.charge)
            }
            None => {
                let dxy = aim_xy - from.xy();
                let flight = dxy
                    .length()
                    .mul(Fx::from_milli(mortar.flight_milli as i32))
                    .sqrt()
                    .max(Fx::from_int(mortar.min_flight_s as i32));
                let rise = terrain.height_at(aim_xy) - from.z;
                let vz = (rise + GRAVITY.mul(flight).mul(flight).div_int(2)).div(flight);
                (
                    FxVec3::new(dxy.x.div(flight), dxy.y.div(flight), vz),
                    flight,
                    0,
                )
            }
        };
        // S5a: each bomb from the gunner's, then his crew's (within
        // `crew_feed_m`); none left: the mission ends.
        let owner = sq.owner;
        let (members, type_idx) = (sq.members.clone(), sq.type_idx);
        if foreign.is_some() {
            if !crate::supply::take_foreign(&self.setup, ents, &members, gunner) {
                self.end_mission(id, ents, tick);
                return None;
            }
            let c = &mut self.players[owner.0 as usize].s15;
            c.foreign_fired = c.foreign_fired.saturating_add(1);
        } else if !crate::supply::take_bomb(&self.setup, ents, &members, type_idx, gunner, wi) {
            self.end_mission(id, ents, tick);
            return None;
        }
        // S15 Fix (review 9): the bomb may come from a crew giver's kit in
        // another hash chunk than the gunner's.
        for g in &members {
            hash.mark_entity_chunk(g.chunk());
        }
        let ttl = (flight + Fx::from_int(4)).mul_int(SUBSTEP_HZ).floor_int();
        out.push(FireRequest {
            shooter: gunner,
            seq: 0,
            pos: from,
            vel,
            weapon: wi,
            player: owner.0,
            ttl: ttl.clamp(2, u16::MAX as i32) as u16,
            he: true,
            ammo: crate::projectile::NO_AMMO,
            mission: m.id,
            flame: false,
        });
        let w = &self.setup.weapons[wi as usize];
        let ws = &mut ents.weapon[i];
        ws.shots = ws.shots.wrapping_add(1);
        ws.cooldown = interval_ceil(w).max(w.reload_ticks).sat_u16();
        ents.combat[i].since_shot = 0;
        hash.mark_entity_chunk(gunner.chunk());
        let flight_ticks = flight.mul_int(hz as i32).round_int().max(0) as u64;
        if let (Some(md), Some(_)) = (obs_mode, &fm) {
            m.fired = m.fired.saturating_add(1);
            m.charge = charge;
            m.flight = flight_ticks.min(u16::MAX as u64) as u16;
            let c = &mut self.players[owner.0 as usize].fm;
            c.bombs[md as usize] += 1;
            c.miss_mm[md as usize] += ((aim_xy - target).length().raw().max(0) as u64 * 1000) >> 16;
            c.flight_ticks += flight_ticks;
            if crate::supply::in_own_base(&self.setup, owner, pos.xy()) {
                c.base_bombs[md as usize] += 1;
            }
            if m.phase == phase::ADJUST {
                m.wait_burst = true;
                m.burst_by = tick + flight_ticks + 4 * hz;
                m.adjust = m.adjust.saturating_add(1);
                c.adjust += 1;
            }
        }
        let left = rounds - 1;
        let sq = self.squads.get_mut(&id).expect("live");
        if let Order::FireMission { rounds, m: sm, .. } = &mut sq.order {
            *rounds = left;
            *sm = m;
        }
        if left == 0 {
            self.end_mission(id, ents, tick);
        }
        None
    }

    /// Stores a squad's mission state.
    pub(crate) fn set_mission(&mut self, id: SquadId, m: crate::fire_mission::Mission) {
        if let Some(sq) = self.squads.get_mut(&id)
            && let Order::FireMission { m: sm, .. } = &mut sq.order
        {
            *sm = m;
        }
    }

    /// Ends a squad's mission (`Idle`); an observed or direct mission with
    /// a seen round leaves its final offset in the ranging memory.
    pub(crate) fn end_mission(&mut self, id: SquadId, ents: &Entities, tick: u64) {
        let gunner = self.squads.get(&id).and_then(|sq| self.tube_pos(ents, sq));
        let fm = self.setup.rules.fire_mission.clone();
        let Some(sq) = self.squads.get_mut(&id) else {
            return;
        };
        if let (Order::FireMission { target, m, .. }, Some(fm), Some(g)) = (&sq.order, &fm, gunner)
            && m.seen > 0
            && m.mode != crate::fire_mission::mode::MAP
        {
            let (t, o, n) = (*target, m.offset, m.seen);
            crate::fire_mission::remember(&mut sq.ranging, fm, t, o, n, tick, g);
        }
        sq.order = Order::Idle;
    }
}
