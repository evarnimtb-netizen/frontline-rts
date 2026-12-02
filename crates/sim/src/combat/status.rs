//! Combat, status: the status stage.

use super::*;

// ---------------------------------------------------------------- status --

/// Read-only inputs of [`status`].
pub(crate) struct StatusCtx<'a> {
    pub kind: &'a [EntityKind],
    pub transform: &'a [Transform],
    pub velocity: &'a [Velocity],
    pub weapon: &'a [Weapon],
    pub squad: &'a [Option<SquadId>],
    pub unit: &'a [Unit],
    pub kit: &'a [Kit],
    pub game: &'a MatchState,
    pub terrain: &'a Heightfield,
}

/// Suppression decay, stance and timers for one entity chunk; corpses that
/// ran out go to `gone` (see the module docs).
pub(crate) fn status(
    chunk: usize,
    ctx: &StatusCtx,
    combat: &mut [Combat],
    gone: &mut Vec<SimId>,
) -> bool {
    let base = chunk * crate::ecs::CHUNK_SIZE;
    let setup = ctx.game.setup();
    let rules = &setup.rules.combat;
    let body = &rules.body;
    let aim_ticks = (setup.tick_hz / 2) as u16;
    let parapet: Fx = setup.rules.dig.parapet_height.into();
    let exposure: Fx = rules.fire_exposure.into();
    let mut changed = false;
    for (j, c) in combat.iter_mut().enumerate() {
        let i = base + j;
        match ctx.kind[i] {
            EntityKind::Corpse => {
                changed = true;
                c.corpse = c.corpse.saturating_sub(1);
                if c.corpse == 0 {
                    gone.push(SimId(i as u32));
                }
                continue;
            }
            EntityKind::Soldier => {}
            // S12: a downed man's timers run in `crate::wounds`.
            EntityKind::Vacant
            | EntityKind::Vehicle
            | EntityKind::Wreck
            | EntityKind::Abandoned
            | EntityKind::Downed => continue,
        }
        changed = true;
        let sq = ctx.squad[i].and_then(|s| ctx.game.squad(s));
        // S4: training scales the decay and the steadiness.
        let tr = sq.map(|s| training_of(setup, s));
        // S3b: a ducked man's meter decays slower (`duck_decay_pct`).
        let decay = if c.ducked {
            (rules.suppression_decay_milli as u64 * rules.suppression.duck_decay_pct as u64 / 100)
                as u32
        } else {
            rules.suppression_decay_milli
        };
        let decay = tr.map_or(decay, |t| pct_of(decay, t.suppression_decay_pct));
        let u = &ctx.unit[i];
        let retreating = if u.detached {
            u.order == UnitOrder::Retreat
        } else {
            sq.is_some_and(|s| s.order == Order::Retreat)
        };
        let weapon = sq.map(|_| &setup.weapons[ctx.kit[i].weapon as usize]);
        c.suppression = c.suppression.saturating_sub(decay);
        let points = c.suppression / 1000;
        // S3b: the squad type's steadiness scales the pin and duck
        // thresholds (the veterancy hook).
        let steadiness = sq.map_or(100, |s| {
            pct_of(
                setup.squad_types[s.type_idx as usize].steadiness_pct,
                training_of(setup, s).steadiness_pct,
            )
        });
        c.pinned = points >= steady(rules.pin_suppression, steadiness) && !retreating;
        let pos = ctx.transform[i].pos;
        let base_z = if ctx.terrain.has_detail_at(pos.xy()) {
            ctx.terrain.base_height_at(pos.xy())
        } else {
            pos.z
        };
        c.in_trench = base_z - pos.z >= Fx::from_milli(body.trench_depth_mm as i32);
        // S3b duck state (docs/slices/S3b-balance.md B1): in a trench, at
        // the duck threshold, until below the release threshold.
        let sup = &rules.suppression;
        let duck_at = if c.ducked {
            sup.duck_release_points
        } else {
            sup.duck_points
        };
        c.ducked = c.in_trench && !c.pinned && points >= steady(duck_at, steadiness);
        let suppressing = sq.is_some_and(|s| suppress_of(&s.order, u).is_some());
        if is_still(&ctx.velocity[i], body) {
            c.still = c.still.saturating_add(1);
        } else {
            c.still = 0;
        }
        c.since_shot = c.since_shot.saturating_add(1);
        // Winding up a throw counts as aiming: up on the fire step.
        let aiming = ((c.target.is_some() || suppressing)
            && (ctx.weapon[i].cooldown <= aim_ticks || c.since_shot < aim_ticks))
            || ctx.kit[i].windup.is_some();
        let crouched = points >= rules.crouch_suppression;
        let (stand, crouch, prone) = (
            Fx::from_milli(body.stand_mm as i32),
            Fx::from_milli(body.crouch_mm as i32),
            Fx::from_milli(body.prone_mm as i32),
        );
        let step = (base_z + parapet + exposure - pos.z).max(stand);
        // Suppression only ever lowers the ordered stance.
        (c.stance, c.height, c.fire_height) = if c.pinned {
            (Stance::Prone, prone, prone)
        } else if c.in_trench {
            if aiming && !c.ducked {
                (Stance::Stand, step, step)
            } else if u.stance == StanceOrder::Prone {
                (Stance::Prone, prone, step)
            } else {
                (Stance::Crouch, crouch, step)
            }
        } else {
            match u.stance {
                StanceOrder::Auto
                    if weapon.is_some_and(|w| {
                        w.class == WeaponClass::Mg && c.still as u32 >= w.setup_ticks
                    }) =>
                {
                    // A set-up MG fires lying down.
                    (Stance::Prone, prone, prone)
                }
                StanceOrder::Auto | StanceOrder::Stand if !crouched => {
                    (Stance::Stand, stand, stand)
                }
                StanceOrder::Auto | StanceOrder::Stand | StanceOrder::Crouch => {
                    (Stance::Crouch, crouch, crouch)
                }
                StanceOrder::Prone => (Stance::Prone, prone, prone),
            }
        };
    }
    changed
}

/// Fresh combat state for a soldier of squad type `ty` (match spawns).
pub(crate) fn spawn_combat(hp: u32, w: &WeaponSetup, body: &BodyTuning) -> Combat {
    let stand = Fx::from_milli(body.stand_mm as i32);
    Combat {
        hp: hp.sat_u16_min1(),
        height: stand,
        fire_height: stand,
        mag: w.magazine.sat_u16_min1(),
        since_shot: u16::MAX,
        ..Combat::default()
    }
}
