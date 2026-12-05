//! Vehicles, upkeep: counting, indexing, wreck and piece blocks, derived state.

use super::*;

impl MatchState {
    /// Vehicles of `player` alive (the limit's count; S3b: a bought
    /// vehicle is alive at once, nothing waits in a queue).
    pub fn vehicles_counted(&self, ents: &Entities, player: PlayerId) -> u32 {
        // S8a-5: transports do not count against the limit; S8b-1: recon
        // cars and trucks neither.
        self.vehicles
            .iter()
            .filter(|(id, vs)| {
                ents.kind[id.index()] == EntityKind::Vehicle
                    && ents.owner[id.index()] == player
                    && !self.setup.vehicles[vs.type_idx as usize]
                        .role
                        .outside_limit()
            })
            .count() as u32
    }

    /// Whether `id` is a vehicle squad.
    pub fn is_vehicle_squad(&self, id: SquadId) -> bool {
        self.squads.get(&id).is_some_and(|sq| {
            self.setup.squad_types[sq.type_idx as usize]
                .vehicle
                .is_some()
        })
    }

    /// Rebuilds the vehicle index and frames from the current poses.
    pub(crate) fn rebuild_vehicle_index(&mut self, ents: &Entities) {
        let d = &mut self.vderived;
        d.index.rebuild_kinds(ents, |k| {
            matches!(
                k,
                EntityKind::Vehicle | EntityKind::Wreck | EntityKind::Abandoned
            )
        });
        d.frames.clear();
        for (&id, vs) in &self.vehicles {
            let Some(geo) = d.geo.get(vs.type_idx as usize) else {
                continue;
            };
            let i = id.index();
            d.frames
                .push(frame_of(id, ents.owner[i], &ents.transform[i], vs, geo));
        }
    }

    /// Wreck footprints for the block layer.
    fn wreck_footprints(&self, ents: &Entities) -> Vec<Footprint> {
        self.vehicles
            .iter()
            .filter(|(_, vs)| vs.wreck_tick.is_some() || vs.abandoned.is_some())
            .filter_map(|(id, vs)| {
                let geo = self.vderived.geo.get(vs.type_idx as usize)?;
                let t = &ents.transform[id.index()];
                let fwd = yaw_dir(t.yaw);
                Some(Footprint {
                    center: t.pos.xy() + fwd * geo.hull_center.x,
                    fwd,
                    half_x: geo.hull_half.x,
                    half_y: geo.hull_half.y,
                })
            })
            .collect()
    }

    /// Marks the block layer around a wreck footprint (added or removed).
    pub(crate) fn mark_wreck_block(&mut self, ents: &Entities, id: SimId) {
        let Some(vs) = self.vehicles.get(&id) else {
            return;
        };
        let Some(geo) = self.vderived.geo.get(vs.type_idx as usize) else {
            return;
        };
        let c = ents.transform[id.index()].pos.xy();
        let r = geo.reach + Fx::from_int(self.setup.rules.vehicles.path.wreck_pad_m as i32);
        let rv = FxVec2::new(r, r);
        self.vderived.block.mark_rect(c - rv, c + rv);
        if let Some(w) = &mut self.vderived.wheel_block {
            w.mark_rect(c - rv, c + rv);
        }
    }

    /// S10b R16: footprints of the standing `blocks_vehicles` pieces
    /// (box half extents and yaw; the pad is added by the layer), in
    /// ascending piece id. Empty at once without pieces.
    pub(crate) fn piece_footprints(&self) -> Vec<(u32, Footprint)> {
        if self.fort.pieces.is_empty() {
            return Vec::new();
        }
        self.fort
            .pieces
            .iter()
            .filter_map(|(&id, q)| {
                let d = self.setup.forts.get(q.fort as usize)?;
                if !d.blocks_vehicles {
                    return None;
                }
                let b = d.pieces.get(q.part as usize)?;
                Some((
                    id,
                    Footprint {
                        center: q.pos,
                        fwd: yaw_dir(q.yaw),
                        half_x: b.half[0].into(),
                        half_y: b.half[1].into(),
                    },
                ))
            })
            .collect()
    }

    /// S10b R16: marks both block layers around obstacle footprint `f`
    /// (a `blocks_vehicles` piece added or removed).
    pub(crate) fn mark_piece_block(&mut self, f: &Footprint) {
        let (hx, hy) = piece_half(f);
        // Its bridges reach PIECE_BRIDGE_M (+ the band) from its centre.
        let r = FxVec2::new(hx, hy)
            .length()
            .max(Fx::from_int(PIECE_BRIDGE_M + SPACING_M / 2));
        let rv = FxVec2::new(r, r);
        self.vderived.block.mark_rect(f.center - rv, f.center + rv);
        if let Some(w) = &mut self.vderived.wheel_block {
            w.mark_rect(f.center - rv, f.center + rv);
        }
    }

    /// S10b: marks the pieces that came or went since the last update
    /// (`piece_feet`) and returns the standing ones. Nothing to do (no
    /// list built) without pieces now or before.
    fn sync_piece_blocks(&mut self) -> Vec<Footprint> {
        if self.fort.pieces.is_empty() && self.vderived.piece_feet.is_empty() {
            return Vec::new();
        }
        let now = self.piece_footprints();
        if now != self.vderived.piece_feet {
            let before = std::mem::take(&mut self.vderived.piece_feet);
            for f in before.iter().filter(|x| !now.contains(x)) {
                self.mark_piece_block(&f.1);
            }
            for f in now.iter().filter(|x| !before.contains(x)) {
                self.mark_piece_block(&f.1);
            }
            self.vderived.piece_feet = now.clone();
        }
        now.into_iter().map(|(_, f)| f).collect()
    }

    /// Marks the block layer around an AT-ditch line.
    pub(crate) fn mark_ditch_block(&mut self, line: &[FxVec2]) {
        let Some(&first) = line.first() else { return };
        let (mut lo, mut hi) = (first, first);
        for q in line {
            lo = FxVec2::new(lo.x.min(q.x), lo.y.min(q.y));
            hi = FxVec2::new(hi.x.max(q.x), hi.y.max(q.y));
        }
        let reach = self.setup.rules.vehicles.path.ditch_reach_m as i32;
        let pad = FxVec2::from_int(reach, reach);
        self.vderived.block.mark_rect(lo - pad, hi + pad);
        if let Some(w) = &mut self.vderived.wheel_block {
            w.mark_rect(lo - pad, hi + pad);
        }
    }

    /// Brings the block layer up to date: the terrain tiles changed this
    /// tick plus the rectangles marked since (end of tick, and setup tools).
    pub(crate) fn update_block(
        &mut self,
        ents: &Entities,
        terrain: &Heightfield,
        tiles: &[(u16, u16)],
    ) {
        self.vderived.block.mark_tiles(tiles);
        if let Some(w) = &mut self.vderived.wheel_block {
            w.mark_tiles(tiles);
        }
        let wrecks = self.wreck_footprints(ents);
        // S10b R16: obstacle pieces (ascending piece id), their own rule.
        let pieces = self.sync_piece_blocks();
        let MatchState {
            setup,
            vderived,
            at_ditches,
            ..
        } = self;
        vderived.block.update(
            terrain,
            at_ditches,
            &wrecks,
            &pieces,
            &setup.rules.vehicles.path,
        );
        if let Some(w) = &mut vderived.wheel_block {
            w.update(
                terrain,
                at_ditches,
                &wrecks,
                &pieces,
                &setup.rules.vehicles.path,
            );
        }
    }

    /// Rebuilds every derived vehicle structure from the state (load, new
    /// match).
    pub(crate) fn rebuild_vehicle_derived(&mut self, ents: &Entities, terrain: &Heightfield) {
        self.vderived = VehicleDerived::new(&self.setup, terrain.dim());
        self.rebuild_vehicle_index(ents);
        self.vderived.block.mark_all();
        if let Some(w) = &mut self.vderived.wheel_block {
            w.mark_all();
        }
        self.update_block(ents, terrain, &[]);
    }

    /// Turns vehicle `id` into a wreck at `tick` (knock-out): no squad, no
    /// crew, stopped, seen by everyone, blocking vehicles. Over the rules'
    /// `wreck_cap` the oldest wreck is removed and its id freed. Returns
    /// the removed wreck's id, if any. Followers, targets and the knock-out
    /// bookkeeping are the Damage stage's (S3 stage 4).
    pub(crate) fn make_wreck(
        &mut self,
        ents: &mut Entities,
        hash: &mut HashCache,
        id: SimId,
        tick: u64,
    ) -> Option<SimId> {
        let i = id.index();
        if !matches!(
            ents.kind.get(i),
            Some(EntityKind::Vehicle | EntityKind::Abandoned)
        ) {
            return None;
        }
        if let Some(sid) = ents.squad[i].take() {
            self.lose_squad_kg(sid);
            self.squads.remove(&sid);
        }
        ents.kind[i] = EntityKind::Wreck;
        ents.velocity[i] = Velocity::default();
        ents.combat[i].seen_by = ((1u32 << self.players.len()) - 1) as u16;
        hash.mark_entity_chunk(id.chunk());
        if let Some(vs) = self.vehicles.get_mut(&id) {
            vs.wreck_tick = Some(tick);
            // S10a: a wreck's construction material is lost (S10a-ai:
            // counted for its owner).
            if vs.material_g > 0
                && let Some(a) = self.fort.accounts.get_mut(ents.owner[i].0 as usize)
            {
                a.materials_lost_g = a.materials_lost_g.saturating_add(vs.material_g as u64);
            }
            vs.material_g = 0;
            vs.speed = Fx::ZERO;
            vs.avg_vel = FxVec2::ZERO;
            vs.reverse = false;
            vs.target = None;
            vs.attack = None;
            vs.ranging = 0;
            for m in &mut vs.mgs {
                *m = MgState::default();
            }
            vs.repairing = None;
            vs.repair_progress = 0;
            vs.burn = 0;
            vs.ammo_fire = 0;
            vs.base_ticks = 0;
            // S12b Build C fix (found by the shipped-switch save round
            // trip): no rearm step stays due on a wreck (the load check
            // wants `supply_due` 0 with `base_ticks` 0; the supply pass
            // skips wrecks and never clears it).
            vs.supply_due = 0;
            vs.followers.clear();
            vs.face = None;
            vs.lay_turn = None;
            vs.suppress = None;
            vs.reload = 0;
            vs.loaded = None;
            vs.bog = 0;
            for s in &mut vs.seats {
                *s = Seat::default();
            }
            // S3c: an abandoned vehicle burnt out or blown up.
            vs.abandoned = None;
            vs.abandon_cause = 0;
            vs.exit.iter_mut().for_each(|e| *e = 0);
            vs.crew_squad = None;
            vs.board = None;
            vs.bail_order = false;
        }
        self.mark_wreck_block(ents, id);
        let cap = self.setup.rules.vehicles.wreck_cap as usize;
        let wrecks: Vec<(u64, SimId)> = self
            .vehicles
            .iter()
            .filter_map(|(&w, vs)| vs.wreck_tick.map(|t| (t, w)))
            .collect();
        if wrecks.len() <= cap {
            return None;
        }
        let (_, oldest) = *wrecks.iter().min().expect("over the cap");
        self.mark_wreck_block(ents, oldest);
        self.vehicles.remove(&oldest);
        ents.despawn(oldest);
        hash.mark_entity_chunk(oldest.chunk());
        Some(oldest)
    }
}
