//! Combat, hits: round classes, event blasts and applying blows.

use super::*;

impl MatchState {
    /// The `game::kill_class` of a round (S3 report): its ammo for main-gun
    /// shells and rockets, else its weapon class; an MG fired by a vehicle
    /// is a vehicle MG.
    pub(crate) fn round_class(
        &self,
        ents: &Entities,
        weapon: u16,
        ammo: u16,
        shooter: SimId,
    ) -> u16 {
        let base = self.base_class(ents, weapon, ammo, shooter);
        // S7: a round from a vehicle (alive, wreck or abandoned since)
        // carries its type, for the per-type report.
        match self.vehicles.get(&shooter) {
            Some(vs)
                if matches!(
                    ents.kind.get(shooter.index()),
                    Some(EntityKind::Vehicle | EntityKind::Wreck | EntityKind::Abandoned)
                ) =>
            {
                kill_class::with_vehicle(base, vs.type_idx)
            }
            _ => base,
        }
    }

    /// [`MatchState::round_class`] without the shooting vehicle's type.
    fn base_class(&self, ents: &Entities, weapon: u16, ammo: u16, shooter: SimId) -> u16 {
        let class = self.setup.weapons.get(weapon as usize).map(|w| w.class);
        if class == Some(WeaponClass::Launcher) {
            // S11b G4: a launcher round whose ammo is HE is a rifle
            // grenade; HEAT stays a rocket.
            let he = self
                .setup
                .ammo
                .get(ammo as usize)
                .is_some_and(|a| a.mechanism == AmmoMechanism::He);
            return if he {
                kill_class::RIFLE_GRENADE
            } else {
                kill_class::ROCKET
            };
        }
        if let Some(a) = self.setup.ammo.get(ammo as usize) {
            return match a.mechanism {
                AmmoMechanism::He => kill_class::TANK_HE,
                _ => kill_class::TANK_AP,
            };
        }
        match class {
            Some(WeaponClass::Rifle) => kill_class::RIFLE,
            // S3c: a crew's pistol counts with the SMGs (close range).
            Some(WeaponClass::Smg | WeaponClass::Pistol) => kill_class::SMG,
            Some(WeaponClass::Mg) => {
                if matches!(
                    ents.kind.get(shooter.index()),
                    Some(EntityKind::Vehicle | EntityKind::Wreck | EntityKind::Abandoned)
                ) {
                    kill_class::VEHICLE_MG
                } else {
                    kill_class::MG
                }
            }
            Some(WeaponClass::Mortar) => kill_class::MORTAR,
            Some(WeaponClass::Cannon) => kill_class::TANK_AP,
            // S14 F8.
            Some(WeaponClass::Flame) => kill_class::FLAME,
            _ => kill_class::OTHER,
        }
    }

    /// The blast a bursting event sets off, if any: mortar shells burst by
    /// their weapon's HE, main-gun HE and rockets by their round's blast
    /// (`(he, damage, suppression)`).
    fn event_blast(&self, e: &BallisticEvent) -> Option<(HeSetup, u32, u32)> {
        match self.setup.ammo.get(e.ammo as usize) {
            Some(a) => a
                .blast
                .as_ref()
                .map(|b| (b.blast.clone(), b.damage, b.suppression)),
            None => {
                let w = self.setup.weapons.get(e.weapon as usize)?;
                w.he.clone().map(|h| (h, w.damage, w.suppression))
            }
        }
    }

    /// Applies this tick's ballistic events in order, then the thrown items
    /// that go off now (`crate::items`, in id order: blasts, smoke), then
    /// kills soldiers left at 0 HP (see the module docs). Bursts are
    /// reported in `explosions`; `fused` is scratch.
    pub(crate) fn apply_blows(
        &mut self,
        ctx: &mut DamageCtx,
        events: &[BallisticEvent],
        explosions: &mut Vec<Explosion>,
        fused: &mut Vec<Thrown>,
        armour_events: &mut Vec<ArmourEv>,
    ) {
        let rules = self.setup.rules.combat.clone();
        // S12: wound states with `[wounds] enabled` (else a man at 0 HP dies).
        ctx.wounds =
            (self.setup.rules.wounds.enabled != 0).then(|| self.setup.rules.wounds.clone());
        // (victim, killer, class, hit) in the order they fell.
        let mut dead: Vec<Fallen> = Vec::new();
        let mut fires = FireRolls::default();
        // S5b: bursts of fire-mission rounds, for the observers.
        let mut mbursts: Vec<crate::fire_mission::MissionBurst> = Vec::new();
        self.take_fused(fused);
        // S10b: (burst key, piece) of the demolition charges due now.
        let mut demo: Vec<(u32, u32)> = Vec::new();
        // S10a: Bangalore charges due now burst as items (rule 6).
        if !self.fort_off {
            self.take_charges(ctx.terrain, ctx.tick, fused, &mut demo);
            // S10b: mines set off now burst the same way (R3-R7).
            self.take_mines(ctx.ents, ctx.spatial, ctx.terrain, ctx.tick, fused);
        }
        // S10b: men a mine burst dropped (`men_lost_to_mines`).
        let mut mine_dead: Vec<SimId> = Vec::new();
        // S3b: the fragment budget, shared by this tick's bursts in
        // proportion to what each asks for.
        let requested: u64 = events
            .iter()
            .filter(|e| matches!(e.blow, Blow::Burst(_) | Blow::Armour { .. }))
            .filter_map(|e| self.event_blast(e))
            .map(|(h, _, _)| h.frag_count as u64)
            .chain(fused.iter().filter_map(|t| {
                self.setup.items[t.item as usize]
                    .he
                    .as_ref()
                    .map(|h| h.blast.frag_count as u64)
            }))
            .sum();
        for (k, e) in events.iter().enumerate() {
            let burst_at = match e.blow {
                Blow::Hit(id, zone) => {
                    let kind = ctx.ents.kind[id.index()];
                    if kind != EntityKind::Soldier && kind != EntityKind::Downed {
                        continue;
                    }
                    let w = &self.setup.weapons[e.weapon as usize];
                    ctx.stats.soldier_hits += 1;
                    add_suppression(
                        &mut ctx.ents.combat[id.index()],
                        rules.hit_suppression * 1000,
                    );
                    let class = self.round_class(ctx.ents, e.weapon, e.ammo, e.shooter);
                    // S15 P1-P3, P5: a bullet (not a flame particle) at a
                    // plated man's front.
                    let mut dmg = w.damage;
                    if let Some(o) = e.origin
                        && w.class != frontline_content::WeaponClass::Flame
                    {
                        let at = ctx.ents.transform[id.index()].pos.xy();
                        let flown = (at - o.xy()).length();
                        dmg = self.plate_damage(
                            ctx.ents,
                            id,
                            o.xy(),
                            zone,
                            crate::s15::PlateBlow::Bullet(e.weapon, flown),
                            dmg,
                        );
                    }
                    hurt(
                        ctx.ents,
                        ctx.hash,
                        &mut dead,
                        id,
                        dmg,
                        (e.player, class),
                        (zone, false),
                        ctx.wounds.as_ref(),
                    );
                    // S12: hits on standing men by zone, trench / open.
                    if ctx.wounds.is_some() && kind == EntityKind::Soldier {
                        let c = &ctx.ents.combat[id.index()];
                        let k = (!c.in_trench) as usize;
                        if let Some(p) = self.players.get_mut(ctx.ents.owner[id.index()].0 as usize)
                        {
                            let z = &mut p.s12;
                            let n = match zone {
                                crate::wounds::ZONE_HEAD => &mut z.head_hits[k],
                                crate::wounds::ZONE_LEGS => &mut z.leg_hits[k],
                                _ => &mut z.torso_hits[k],
                            };
                            *n = n.saturating_add(1);
                        }
                    }
                    None
                }
                Blow::NearMiss(id) => {
                    let w = &self.setup.weapons[e.weapon as usize];
                    let c = &mut ctx.ents.combat[id.index()];
                    if ctx.ents.kind[id.index()] != EntityKind::Soldier || c.hp == 0 {
                        continue;
                    }
                    ctx.stats.near_misses += 1;
                    let mut add = w.suppression * 1000;
                    if covered(c) {
                        add = (add as u64 * rules.suppression.covered_near_miss_pct as u64 / 100)
                            as u32;
                    }
                    add_suppression(c, add);
                    ctx.hash.mark_entity_chunk(id.chunk());
                    None
                }
                Blow::Burn { id, dmg, by, supp } => {
                    let i = id.index();
                    let kind = ctx.ents.kind[i];
                    if kind != EntityKind::Soldier && kind != EntityKind::Downed {
                        continue;
                    }
                    add_suppression(&mut ctx.ents.combat[i], supp * 1000);
                    // S14 Fix 7: a 0 HP pulse is suppression only (no
                    // `hurt`: it would kill a downed man and reset his care).
                    if dmg == 0 {
                        ctx.hash.mark_entity_chunk(id.chunk());
                        continue;
                    }
                    let fell = hurt(
                        ctx.ents,
                        ctx.hash,
                        &mut dead,
                        id,
                        dmg,
                        by,
                        (crate::wounds::ZONE_NONE, false),
                        ctx.wounds.as_ref(),
                    );
                    // S14 F5 (S14-1 (A)): an own burn is own fire, not a
                    // kill (the S11a2 own-fire list, as an own burst's);
                    // S17a T3: so is an ally's.
                    let own = ctx.teams.allied(by.0, ctx.ents.owner[i].0);
                    if fell && own {
                        ctx.ff_dead.push(id);
                    }
                    // S14 F8: enemy men fire downed or killed (own burns
                    // are own fire, not kills).
                    if fell && !own {
                        let s14 = &mut self.players[by.0 as usize].s14;
                        if kind == EntityKind::Soldier && ctx.wounds.is_some() {
                            s14.burn_downs += 1;
                        } else {
                            s14.burn_kills += 1;
                        }
                    }
                    ctx.hash.mark_entity_chunk(id.chunk());
                    None
                }
                Blow::Stopped(v) => {
                    ctx.stats.rounds_stopped += 1;
                    self.suppress_riders(ctx, v, e.weapon, &rules);
                    None
                }
                Blow::Static(k, range) => {
                    ctx.stats.rounds_stopped += 1;
                    let sp = self.setup.rules.supply.as_ref();
                    let piece = self
                        .statics
                        .0
                        .get(k as usize)
                        .filter(|sb| {
                            !self.fort_off
                                && matches!(sb.of, crate::structures::StaticRef::Piece(_))
                        })
                        .map(|sb| sb.armour_mm);
                    let dmg = match piece {
                        // S10a: a bullet damages a piece only when its pen
                        // at that range beats the piece's armour; a solid
                        // main-gun round takes `shot_piece_damage`.
                        Some(armour) if e.ammo == NO_AMMO => {
                            let w = &self.setup.weapons[e.weapon as usize];
                            let reach =
                                armour::small_reach(w, Fx::from_int(armour as i32), Fx::ONE);
                            if reach > Fx::ZERO && range <= reach {
                                sp.map_or(0, |s| s.bullet_box_damage)
                            } else {
                                0
                            }
                        }
                        Some(_) => self
                            .setup
                            .rules
                            .fortify
                            .as_ref()
                            .map_or(0, |f| f.shot_piece_damage),
                        None if e.ammo == NO_AMMO => sp.map_or(0, |s| s.bullet_box_damage),
                        None => sp.map_or(0, |s| s.shell_box_damage),
                    };
                    self.hit_static(k as usize, dmg, None, ctx.tick);
                    None
                }
                Blow::Burst(pos) => Some(pos),
                Blow::Armour { vehicle, .. } => {
                    if e.ammo == NO_AMMO {
                        self.suppress_riders(ctx, vehicle, e.weapon, &rules);
                    }
                    self.armour_blow(ctx, e, &mut fires, armour_events)
                }
            };
            let struck = match e.blow {
                Blow::Armour { vehicle, .. } => Some(vehicle),
                _ => None,
            };
            let Some(pos) = burst_at else { continue };
            if e.mission != 0 {
                mbursts.push(crate::fire_mission::MissionBurst {
                    mission: e.mission,
                    pos,
                    player: e.player,
                });
            }
            let Some((he, damage, suppression)) = self.event_blast(e) else {
                continue;
            };
            ctx.stats.explosions += 1;
            explosions.push(Explosion {
                pos,
                weapon: e.weapon,
                kind: BlastKind::Shell,
            });
            let b = Burst {
                pos,
                player: e.player,
                he: &he,
                damage,
                suppression,
                cut: false,
                key: (SimId(k as u32), Purpose::CRATER),
                class: self.round_class(ctx.ents, e.weapon, e.ammo, e.shooter),
                piece: None,
                inside: None,
                // S11a2 F1: a fire-mission round (mortar or gun, any mode).
                ff: e.mission != 0
                    && self
                        .setup
                        .rules
                        .fire_mission
                        .as_ref()
                        .is_some_and(|f| f.friendly_fire != 0),
            };
            let rays = frag_share(he.frag_count, requested);
            ctx.stats.frag_rays_capped += (he.frag_count - rays) as u64;
            self.burst(
                ctx,
                &b,
                rays,
                struck,
                &rules,
                &mut dead,
                &mut fires,
                armour_events,
            );
            self.blast_tracks(
                ctx,
                pos,
                &he,
                damage,
                e.player,
                struck,
                e.ammo,
                &mut fires,
                armour_events,
            );
        }
        // S6: cook-off bursts due now (ascending cook-off id).
        for (id, pos, player, class, ammo) in self.due_cookoffs(ctx.tick) {
            let Some(bl) = self
                .setup
                .ammo
                .get(ammo as usize)
                .and_then(|a| a.blast.clone())
            else {
                continue;
            };
            ctx.stats.explosions += 1;
            explosions.push(Explosion {
                pos,
                weapon: u16::MAX,
                kind: BlastKind::Shell,
            });
            let b = Burst {
                pos,
                player,
                he: &bl.blast,
                damage: bl.damage,
                suppression: bl.suppression,
                cut: false,
                key: (SimId(id), Purpose::COOKOFF_CRATER),
                class,
                inside: None,
                piece: None,
                ff: false,
            };
            let rays = frag_share(bl.blast.frag_count, requested);
            self.burst(
                ctx,
                &b,
                rays,
                None,
                &rules,
                &mut dead,
                &mut fires,
                armour_events,
            );
        }
        for t in fused.iter() {
            let it = &self.setup.items[t.item as usize];
            let mine = it.kind == frontline_content::ItemKind::Mine;
            // S10b: a demolition charge's target piece (never a mine's
            // burst, which shares the u32::MAX thrower; review R3).
            let demo_piece = (t.thrower == SimId(u32::MAX) && !mine)
                .then(|| demo.iter().find(|d| d.0 == t.id).map(|d| d.1))
                .flatten();
            if let Some(h) = it.he.clone() {
                ctx.stats.explosions += 1;
                let kind = if h.cuts_trenches {
                    BlastKind::Satchel
                } else {
                    BlastKind::Frag
                };
                explosions.push(Explosion {
                    pos: t.pos,
                    weapon: t.item,
                    kind,
                });
                let b = Burst {
                    pos: t.pos,
                    player: t.owner.0,
                    he: &h.blast,
                    damage: h.damage,
                    suppression: h.suppression,
                    cut: h.cuts_trenches,
                    key: (
                        SimId(t.id),
                        if it.kind == frontline_content::ItemKind::Bangalore {
                            Purpose::CHARGE_CRATER
                        } else if demo_piece.is_some() {
                            Purpose::DEMO_CRATER
                        } else {
                            Purpose::ITEM_CRATER
                        },
                    ),
                    class: if h.cuts_trenches {
                        kill_class::SATCHEL
                    } else {
                        kill_class::FRAG
                    },
                    inside: t
                        .inside
                        .filter(|i| self.vderived.frame(i.vehicle).is_some())
                        .map(|i| (i.vehicle, i.part)),
                    piece: demo_piece,
                    ff: false,
                };
                // S7: inside an open box, its inner rays first.
                if b.inside.is_some() {
                    self.inside_item(ctx, t, &b, &mut fires, armour_events);
                }
                let rays = frag_share(h.blast.frag_count, requested);
                ctx.stats.frag_rays_capped += (h.blast.frag_count - rays) as u64;
                let before = dead.len();
                self.burst(
                    ctx,
                    &b,
                    rays,
                    None,
                    &rules,
                    &mut dead,
                    &mut fires,
                    armour_events,
                );
                if mine {
                    mine_dead.extend(dead[before..].iter().map(|f| f.0));
                }
                if b.inside.is_some() {
                    continue;
                }
                // S10b: vehicles this mine immobilises (`vehicles_mined`).
                let mobile: Vec<SimId> = if mine {
                    self.vehicles
                        .iter()
                        .filter(|(_, vs)| {
                            !vs.immobilised(&self.setup.vehicles[vs.type_idx as usize])
                        })
                        .map(|(&id, _)| id)
                        .collect()
                } else {
                    Vec::new()
                };
                self.blast_tracks(
                    ctx,
                    t.pos,
                    &h.blast,
                    h.damage,
                    t.owner.0,
                    None,
                    NO_AMMO,
                    &mut fires,
                    armour_events,
                );
                let mined = mobile
                    .iter()
                    .filter(|id| {
                        self.vehicles.get(id).is_some_and(|vs| {
                            vs.immobilised(&self.setup.vehicles[vs.type_idx as usize])
                        })
                    })
                    .count() as u32;
                if mined > 0
                    && let Some(a) = self.fort.accounts.get_mut(t.owner.0 as usize)
                {
                    a.vehicles_mined = a.vehicles_mined.saturating_add(mined);
                }
            }
        }
        for t in fused.iter() {
            if self.setup.items[t.item as usize].smoke.is_some() {
                self.start_smoke(t.item, t.pos);
            }
        }
        // S14 M1, M4: strikes, after every blow of this tick.
        if !ctx.strikes.is_empty() {
            let strikes = ctx.strikes;
            self.resolve_strikes(ctx, strikes, &mut dead);
        }
        dead.append(&mut ctx.fallen);
        ctx.ff_dead.sort_unstable();
        if let Some(w) = ctx.wounds.clone() {
            // S12 W3, W5: each man's hits in event order (a stable sort).
            dead.sort_by_key(|f| f.0);
            self.resolve_falls(ctx, &dead, &mine_dead, &w, rules.corpse_ticks);
        } else {
            dead.sort_unstable();
            for (id, by, class, _) in dead {
                self.mine_loss(ctx.ents, &mine_dead, id);
                let ff = !ctx.ff_dead.is_empty() && ctx.ff_dead.binary_search(&id).is_ok();
                self.fall(ctx, id, (by, class), ff, rules.corpse_ticks);
            }
        }
        self.sweep_vehicle_refs(ctx.ents);
        if !mbursts.is_empty() {
            self.observe_bursts(ctx.ents, ctx.terrain, &mbursts, ctx.tick);
        }
    }

    /// S8a: a small-arms round striking transport `v` is a near miss for
    /// its passengers (covered: `covered_near_miss_pct`).
    fn suppress_riders(&self, ctx: &mut DamageCtx, v: SimId, weapon: u16, rules: &CombatSetup) {
        let Some(vs) = self.vehicles.get(&v) else {
            return;
        };
        if vs.riders.iter().all(|r| r.is_none()) {
            return;
        }
        let Some(w) = self.setup.weapons.get(weapon as usize) else {
            return;
        };
        let add = (w.suppression as u64 * 1000 * rules.suppression.covered_near_miss_pct as u64
            / 100)
            .min(u32::MAX as u64) as u32;
        for m in vs.riders.iter().flatten() {
            add_suppression(&mut ctx.ents.combat[m.index()], add);
            ctx.hash.mark_entity_chunk(m.chunk());
        }
    }
}
