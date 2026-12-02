//! Combat (S1 "Combat", "Suppression", "HE"; §5.7, §5.8, §5.10.4).
//!
//! Match-mode work per tick, in `World::step` stage order (spotting is in
//! `crate::spotting`):
//!
//! * **Weapons** (stage 4).
//!   1. *Marks:* a serial pass lists every live soldier with his feet, aim
//!      point and `seen_by` bits, so the parallel part reads no column it
//!      also writes.
//!   2. *Squad focus* (serial, ascending squad id): each squad that may
//!      engage keeps its focus target while it stays seen and in range of
//!      the leader, else takes the nearest such enemy.
//!   3. *Aim and fire* (per entity chunk, in parallel): a soldier may engage
//!      by his squad's order (`Idle` and `AttackMove` always; `Move` and `Dig`
//!      only while he stands still; `Retreat` and mortar crews never). He
//!      drops a target that is dead, unseen or out of range, and searches
//!      again when he has none or once a second: the squad focus first, then
//!      the nearest seen enemies in range, at most [`LOS_TRIES`] LOS rays
//!      from his firing muzzle (a ray through smoke counts as blocked,
//!      `crate::items`). A man winding up a throw does not fire. Opening
//!      fire costs half a second of aiming. S8a (6.4): a man whose weapon
//!      has a penetration table may instead pick a nearer seen enemy vehicle
//!      ([`vehicle_aim`]: an exposed crewman's head, else a plate in the
//!      load-time reach table); such rounds take the plate rule in the
//!      Damage stage (`crate::damage`), the rest stop on any plate.
//!      When his cooldown is up and his weapon is set up (MG: still for
//!      `setup_ticks`), he fires a real round at the target's aim point,
//!      compensated for drop, with angular error from the weapon spread
//!      scaled by movement, suppression or pin, and range.
//!      MGs ignore the focus and pick among the four nearest (seeded), so
//!      their bursts sweep and suppress a whole squad; set up, they lie
//!      prone.
//!   4. *Mortars* (serial): a squad on a FireMission order, holding, set up
//!      and in range fires one shell per interval (S5b: after laying, the
//!      adjusting rounds one at a time, then fire for effect; the mode per
//!      round, `crate::fire_mission`) at the target plus the mission's aim
//!      offset, scattered by the precision spread, on the high-angle arc of
//!      the lowest charge that reaches (`crate::indirect`; legacy weapons:
//!      flight time growing with range, about 60°). The order ends with its
//!      last round or bomb. Holding out of range, the team
//!      walks to 90 % of its range again, or drops the order when it already
//!      tried that spot (unreachable) or the target is inside the minimum.
//!   5. Requests are spawned in sorted order, HE shells first; small arms
//!      may not take the pool's last `SHELL_RESERVE` slots. Dropped rounds are
//!      counted (`Stats::shots_dropped`).
//! * **Ballistics** (stage 5, per projectile chunk): each 1/60 s substep of
//!   a small-arms round tests the swept segment against the hit capsules of
//!   enemy soldiers near it (spatial hash), then the terrain up to the
//!   nearest capsule hit, so earth (a parapet, a trench lip) blocks first.
//!   Enemies within `near_miss` of the segment (or of a ground impact) are
//!   near-missed. Shells only test terrain and burst where they land.
//! * **Damage** (stage 6, serial, in projectile slot order): hits take hit
//!   points and add suppression; near misses add the weapon's suppression
//!   (`combat.suppression.covered_near_miss_pct` of it for a man crouched
//!   below cover). A burst (S3b, physical-contact rule) deals its full
//!   damage as overpressure to soldiers within `blast_radius` whose body
//!   point is in clear line from the blast point (+`combat.blast.lift_mm`),
//!   then throws `frag_count` fragment rays that strike the first man,
//!   vehicle, wreck or earth in their way (`MatchState::fragments`; S8a:
//!   a fragment pierces a plate thinner than its `frag_pen_mm` there);
//!   it suppresses to the suppression radius (scaled by
//!   `combat.suppression.blast_behind_cover_pct` behind earth) and
//!   carves a crater. Thrown frags and satchels that go off this tick burst
//!   the same way with their own damage, suppression and crater (a satchel's
//!   levels trenches), after the projectile events, in item id order; smoke
//!   items start their cloud. Soldiers at 0 HP die in ascending id: they become
//!   corpses, leave their squad (squads left empty are deleted) and count
//!   as a loss and a kill.
//! * **Status** (stage 7, per entity chunk): suppression decays; stance is
//!   set (pinned → prone; in a trench → crouched below the lip, or lying
//!   on the floor when ordered prone, standing on the fire step while
//!   aiming or winding up a throw; elsewhere by the man's stance order (S1b): `Auto` → a set-up
//!   MG prone, suppressed crouched, else standing; `Stand` → standing,
//!   crouched when suppressed; `Crouch` and `Prone` as ordered) with
//!   the matching capsule heights; the stillness and shot timers advance;
//!   corpses count down and are removed.
//!
//! Detached men (S1b, `crate::unit`) engage by their own order (`Idle` and
//! `AttackMove` always, `Move` and `Dig` while still, `Retreat` never) and
//! ignore the squad focus; focus and mortar fire use the formation leader.
//!
//! **Launchers (S3).** An AT team ([`crate::game::Launcher`]) has one
//! launcher, carried by its first man; the others use the squad type's
//! sidearm (as do men past `weapon_men` in other squads, [`weapon_of`]),
//! and the squad focus uses the sidearm's range. After the soldiers' aim
//! and fire, serially in ascending squad id, the carrier
//! ([`MatchState::fire_launchers`]) engages only enemy vehicles he sees,
//! within the weapon's `engage_still` (or `engage_moving` for a vehicle
//! faster than the rules' moving speed): the `AttackUnit` vehicle first,
//! then the nearest, at most [`LOS_TRIES`] tried for a clear line of fire to
//! the centre of its visible mass, else its turret (S3b,
//! `crate::gunnery::aim_choice`). Opening fire costs half a second
//! of aiming (up on the fire step in a trench, as for any aiming man); the
//! rocket leads the target by his estimate of its averaged velocity
//! (`crate::gunnery::lead_estimate`), gets the weapon's
//! spread scaled as for small arms, and takes a shell slot. The next one
//! comes after the weapon's reload, twice that with no second man left.
//! When the carrier falls, the launcher waits `handover` and the first
//! living man takes it up. Rockets come back one per `items.resupply` while
//! the carrier stands in the own base. Firing reveals a man by his weapon's
//! `fire_reveal_pct` for `fire_reveal_ticks` (`crate::spotting`).
//!
//! No friendly fire in S1: rounds and blasts ignore the firing player's own
//! soldiers. Rounds have no drag, so the drop compensation is exact.

use frontline_content::setup::{CombatSetup, HeSetup, WeaponSetup};
use frontline_content::tuning::BodyTuning;
use frontline_content::vehicle::{AmmoMechanism, AmmoSetup};
use frontline_content::{ComponentKind, ItemKind, MatchSetup, WeaponClass};

use crate::armour::{self, ArmourHit, ArmourTables};
use crate::damage::{ArmourEv, Dealt, FireRolls, Inner};
use crate::ecs::{
    Combat, Entities, EntityKind, PlayerId, SimId, Stance, Transform, Velocity, Weapon,
};
use crate::fx::{Fx, FxVec2, FxVec3};
use crate::game::{MatchState, NavPhase, Order, PathReq, Squad, SquadId, kill_class};
use crate::hash::HashCache;
use crate::items::{BlastKind, Kit, Thrown};
use crate::projectile::{NO_AMMO, Projectile, ProjectileEnd, SUBSTEP_HZ, advance, finish};
use crate::rng::{Purpose, RngStream};
use crate::spatial::SpatialHash;
use crate::systems::FireRequest;
use crate::teams::Teams;
use crate::terrain::Heightfield;
use crate::unit::{FireMode, StanceOrder, Unit, UnitOrder};
use crate::vehicle::{VehicleDerived, VehicleFrame};
use crate::world::Stats;

mod ballistics;
mod blast;
mod casualty;
mod fire;
mod hits;
mod launcher;
mod mortar;
mod status;
#[cfg(test)]
mod tests;

pub(crate) use self::ballistics::*;
pub use self::blast::*;
pub(crate) use self::fire::*;
pub(crate) use self::status::*;

// S3b: body geometry (`[combat.body]`), mortar laying (`[combat.mortar]`),
// bursts (`[combat.blast]`) and suppression details
// (`[combat.suppression]`) are rules data (`frontline_content::tuning`).

/// Most LOS rays per target search.
pub const LOS_TRIES: usize = 2;
/// MGs sweep: each search picks among this many nearest enemies (seeded),
/// ignoring the squad focus, so their fire suppresses a whole squad.
const SWEEP_POOL: usize = 4;
/// 9.81 m/s².
const GRAVITY: Fx = Fx::from_ratio(981, 100);

/// Whether a squad's order lets its men open fire.
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub(crate) enum Engage {
    Never,
    /// Only men standing still.
    Still,
    Always,
}

pub(crate) fn engage(order: &Order) -> Engage {
    match order {
        Order::Retreat | Order::FireMission { .. } => Engage::Never,
        Order::Move { .. } | Order::Dig { .. } => Engage::Still,
        Order::Idle | Order::AttackMove { .. } | Order::Follow { .. } => Engage::Always,
        // S3c: walking to an abandoned vehicle and climbing in; S8a: to a
        // transport's door (riders never fire, `fire_chunk`).
        Order::Recrew { .. } | Order::Embark { .. } => Engage::Still,
        // Holding; area fire replaces target search (`aim_and_fire`).
        Order::Suppress { .. } => Engage::Still,
        // S10a: building or cutting, as digging.
        Order::Fortify { .. }
        | Order::CutWire { .. }
        | Order::ClearMines { .. }
        | Order::Demolish { .. } => Engage::Still,
    }
}

/// Engage rule of a soldier: his own order if detached, else his squad's.
pub(crate) fn engage_of(squad: &Order, u: &Unit) -> Engage {
    if !u.detached {
        return engage(squad);
    }
    match u.order {
        UnitOrder::Retreat => Engage::Never,
        UnitOrder::Move { .. } | UnitOrder::Dig { .. } => Engage::Still,
        UnitOrder::Idle | UnitOrder::AttackMove { .. } | UnitOrder::Follow { .. } => Engage::Always,
        UnitOrder::Suppress { .. } => Engage::Still,
    }
}

/// S3b: the line a soldier on a Suppress order fires at (his own order if
/// detached, else his squad's).
pub(crate) fn suppress_of(squad: &Order, u: &Unit) -> Option<[FxVec2; 2]> {
    match (u.detached, squad, &u.order) {
        (false, Order::Suppress { line }, _) | (true, _, UnitOrder::Suppress { line }) => {
            Some(*line)
        }
        _ => None,
    }
}

/// S3b: a suppression threshold (points) scaled by the squad type's
/// `steadiness_pct`.
#[inline]
pub(crate) fn steady(points: u32, steadiness_pct: u32) -> u32 {
    (points as u64 * steadiness_pct as u64 / 100).min(u32::MAX as u64) as u32
}

/// S3b Suppress: the aim point of a shot at `line` (a point on it at
/// fraction `t` of its length, `aim_cm` above the higher of the ground
/// and the undug surface there, so a trench line is aimed at over its
/// parapet), and the probe point `clear_cm` short of it toward `from`
/// (lifted as high above the ground there) that the line of fire must
/// reach. `None` beyond `range`.
pub(crate) fn suppress_aim(
    terrain: &Heightfield,
    rules: &CombatSetup,
    line: &[FxVec2; 2],
    t: Fx,
    from: FxVec3,
    range: Fx,
) -> Option<(FxVec3, FxVec3)> {
    suppress_aim_at(terrain, rules, line, t, from, range, rules.suppress.aim_cm)
}

/// [`suppress_aim`] with the aim height `aim_cm` given (a vehicle's HE).
pub(crate) fn suppress_aim_at(
    terrain: &Heightfield,
    rules: &CombatSetup,
    line: &[FxVec2; 2],
    t: Fx,
    from: FxVec3,
    range: Fx,
    aim_cm: u32,
) -> Option<(FxVec3, FxVec3)> {
    let s = &rules.suppress;
    let p = line[0] + (line[1] - line[0]) * t;
    let lift = Fx::from_ratio(aim_cm as i64, 100);
    let ground = |q: FxVec2| terrain.height_at(q).max(terrain.base_height_at(q));
    let aim = FxVec3::new(p.x, p.y, ground(p) + lift);
    if (aim.xy() - from.xy()).length_sq_raw() > range_sq(range) {
        return None;
    }
    let back = (from.xy() - p).normalize_or_zero() * Fx::from_ratio(s.clear_cm as i64, 100);
    let q = terrain.clamp(p + back);
    let probe = FxVec3::new(q.x, q.y, aim.z.max(ground(q) + lift));
    Some((aim, probe))
}

/// The squad's small-arms weapon (focus range; S4: the squad type's
/// `small_arms`, its longest-reaching non-crew weapon).
pub(crate) fn small_arms_of(setup: &MatchSetup, sq: &Squad) -> u16 {
    setup.squad_types[sq.type_idx as usize].small_arms
}

/// A live soldier as other soldiers see him this tick.
#[derive(Copy, Clone, Debug)]
pub(crate) struct Mark {
    pub id: SimId,
    pub owner: u8,
    pub pos: FxVec3,
    pub aim: FxVec3,
    pub seen_by: u16,
}

/// Where shooters aim: the middle of the upper body, the head and
/// shoulders of a man on a fire step, the middle of a prone man.
pub(crate) fn aim_point(pos: FxVec3, c: &Combat, body: &BodyTuning) -> FxVec3 {
    let dz = match c.stance {
        Stance::Prone => c.height.div_int(2),
        _ if c.in_trench => c.height - Fx::from_milli(body.head_aim_mm as i32),
        _ => c.height.mul_int(3).div_int(5),
    };
    FxVec3::new(pos.x, pos.y, pos.z + dz)
}

/// Middle of the body (blast damage target).
fn body_point(pos: FxVec3, c: &Combat) -> FxVec3 {
    FxVec3::new(pos.x, pos.y, pos.z + c.height.div_int(2))
}

/// S8a: a live vehicle as soldiers see it this tick (small arms against
/// thin armour and exposed crews, vehicles.md 6.4).
#[derive(Copy, Clone, Debug)]
pub(crate) struct VMark {
    pub id: SimId,
    pub owner: u8,
    pub seen_by: u16,
}

/// Lists live (manned, not abandoned) vehicles, ascending id.
pub(crate) fn build_vmarks(ents: &Entities, out: &mut Vec<VMark>) {
    out.clear();
    for i in 0..ents.len() {
        if ents.kind[i] == EntityKind::Vehicle {
            out.push(VMark {
                id: SimId(i as u32),
                owner: ents.owner[i].0,
                seen_by: ents.combat[i].seen_by,
            });
        }
    }
}

/// S8a: where soldier fire from `from` (player `owner`, weapon `wi`, which
/// must have a penetration table, S8a-18) aims at vehicle mark `m` within
/// `r` (range², Q32), if it may: (a) the head of a living crewman whose
/// seat rises over an open box's rim (S7-7), then (S8a-9) of a passenger
/// whose slot does, else (b)
/// the centre of the facing plate of the box whose plate the weapon beats
/// at this range (the load-time reach table: one comparison).
pub(crate) fn vehicle_aim(
    game: &MatchState,
    owner: u8,
    from: FxVec3,
    wi: u16,
    m: &VMark,
    r: u64,
) -> Option<FxVec3> {
    // S8a-18: only a weapon with a penetration table picks vehicles.
    let reach_tab = game.armour.reach.get(wi as usize)?;
    if reach_tab.is_empty() || !game.teams.enemy_seen(owner, m.owner, m.seen_by) {
        return None;
    }
    let f = game.vderived.frame(m.id)?;
    let d_sq = (f.hull.center.xy() - from.xy()).length_sq_raw();
    if d_sq > r {
        return None;
    }
    let vs = game.vehicles.get(&m.id)?;
    let plates = game.armour.vehicles.get(vs.type_idx as usize)?;
    for e in plates.exposed.iter().filter(|e| e.above_rim) {
        if vs.seats.get(e.seat as usize).is_some_and(|s| s.hp > 0) {
            let sb = crate::damage::part_box(f, &e.part);
            return Some(sb.center + sb.axes.z * (sb.half.z - Fx::from_ratio(15, 100)));
        }
    }
    // S8a-9: then a passenger whose slot rises over the rim.
    if let Some(geo) = game.vderived.geo.get(vs.type_idx as usize) {
        for n in 0..f.n_riders as usize {
            let k = f.rider_slot[n] as u32;
            if k < 16 && geo.slots_above_rim & (1 << k) != 0 {
                let sb = &f.riders[n];
                return Some(sb.center + sb.axes.z * (sb.half.z - Fx::from_ratio(15, 100)));
            }
        }
    }
    let reach = reach_tab.get(vs.type_idx as usize)?;
    let mut best: Option<(Fx, FxVec3)> = None;
    for (k, b) in f.armour_boxes().iter().enumerate() {
        let l = armour::to_local(b, from - b.center);
        let face = if l.x.abs() >= l.y.abs() {
            if l.x >= Fx::ZERO {
                armour::Face::Front
            } else {
                armour::Face::Rear
            }
        } else if l.y >= Fx::ZERO {
            armour::Face::Left
        } else {
            armour::Face::Right
        };
        let z = face.zone(armour::BoxPart(k as u8));
        let rz = reach.get(z as usize).copied().unwrap_or(Fx::ZERO);
        if rz <= Fx::ZERO || range_sq(rz) < d_sq {
            continue;
        }
        let n = match face {
            armour::Face::Front => b.axes.x * b.half.x,
            armour::Face::Rear => -(b.axes.x * b.half.x),
            armour::Face::Left => b.axes.y * b.half.y,
            _ => -(b.axes.y * b.half.y),
        };
        if best.is_none_or(|(br, _)| rz > br) {
            best = Some((rz, b.center + n));
        }
    }
    best.map(|(_, p)| p)
}

/// Lists live soldiers (`marks`, ascending id) and indexes them by id
/// (`mark_of`, `u32::MAX` for others).
pub(crate) fn build_marks(
    ents: &Entities,
    marks: &mut Vec<Mark>,
    mark_of: &mut Vec<u32>,
    body: &BodyTuning,
) {
    marks.clear();
    mark_of.clear();
    mark_of.resize(ents.len(), u32::MAX);
    for id in ents.soldiers() {
        let i = id.index();
        // S8a: passengers are struck through their vehicle (slot boxes),
        // never aimed at as men.
        if ents.unit[i].riding.is_some() {
            continue;
        }
        let c = &ents.combat[i];
        let pos = ents.transform[i].pos;
        mark_of[i] = marks.len() as u32;
        marks.push(Mark {
            id,
            owner: ents.owner[i].0,
            pos,
            aim: aim_point(pos, c, body),
            seen_by: c.seen_by,
        });
    }
}

#[inline]
pub(crate) fn range_sq(range: Fx) -> u64 {
    let r = range.raw().max(0) as u64;
    r * r
}

/// The mark of `t` if it is an enemy of `owner` that `owner` sees within
/// `range_sq` (Q32) of `from` (S17a: hostile, seen by `owner`'s team).
fn valid_target<'a>(
    teams: &Teams,
    marks: &'a [Mark],
    mark_of: &[u32],
    t: SimId,
    owner: u8,
    from: FxVec2,
    range_sq: u64,
) -> Option<&'a Mark> {
    let k = *mark_of.get(t.index())?;
    let m = marks.get(k as usize)?;
    (teams.enemy_seen(owner, m.owner, m.seen_by) && (m.pos.xy() - from).length_sq_raw() <= range_sq)
        .then_some(m)
}

// ---------------------------------------------------------------- focus --

impl MatchState {
    /// Updates every squad's focus target (see the module docs).
    pub(crate) fn update_focus(&mut self, ents: &Entities, marks: &[Mark], mark_of: &[u32]) {
        let setup = &self.setup;
        let teams = self.teams;
        for sq in self.squads.values_mut() {
            let ty = &setup.squad_types[sq.type_idx as usize];
            let w = &setup.weapons[small_arms_of(setup, sq) as usize];
            // Vehicles aim through their own gunnery (S3).
            if sq.members.is_empty()
                || ty.vehicle.is_some()
                || w.he.is_some()
                || engage(&sq.order) == Engage::Never
            {
                sq.focus = None;
                continue;
            }
            let lead = ents.transform[sq.lead(ents).index()].pos.xy();
            let owner = sq.owner.0;
            let r = range_sq(w.range_max.into());
            if sq
                .focus
                .is_some_and(|f| valid_target(&teams, marks, mark_of, f, owner, lead, r).is_some())
            {
                continue;
            }
            sq.focus = marks
                .iter()
                .filter(|m| teams.enemy_seen(owner, m.owner, m.seen_by))
                .map(|m| ((m.pos.xy() - lead).length_sq_raw(), m.id))
                .filter(|(d, _)| *d <= r)
                .min()
                .map(|(_, id)| id);
        }
    }
}
