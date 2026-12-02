//! Vehicles (S3, `docs/slices/S3-armour.md` "Vehicle model", "Movement and
//! terrain", "Sim structure"): per-vehicle state, the pose from track
//! samples, `drive`, the RTS path follower, push-out, and the derived
//! vehicle index, box frames and block layer.
//!
//! **Entity and squad.** A vehicle is an entity of kind
//! [`EntityKind::Vehicle`] and a squad of one: its squad's only member,
//! with a [`VehicleState`] in `MatchState::vehicles`. A knocked-out
//! vehicle keeps its id as [`EntityKind::Wreck`] with `wreck_tick` set and
//! no squad. Squad orders reach a vehicle through its squad; its path goes
//! through the shared queue as [`crate::game::PathReq::Vehicle`].
//!
//! **Pose.** Each track samples the combined surface at five points, rear
//! (0) to front (4). Rear support is the higher of samples 0–1, front
//! support the higher of 3–4, each at its own position, so a ditch
//! narrower than about half the track is bridged and a crest never gives
//! a zero lever arm. The track lines give the pitch (their mean slope),
//! the roll (left against right at the hull centre) and the height of the
//! hull origin. Pitch and roll are clamped to ±30° and move at most 20°/s.
//! The rotation is `Rz(yaw) · Ry(−pitch) · Rx(roll)` ([`Basis::hull`]),
//! the snapshot's convention.
//!
//! **Driving** ([`drive`]) takes the §5.12.3 inputs, an `i8` throttle and
//! steer, so direct control (M5) can drive the same code. It accelerates
//! at `accel`, brakes at `brake`, turns at the hull rate (on the spot when
//! slow), and caps speed by slope (linear to 30 % at `max_slope_pct`),
//! woods (50 %), a trench crossing (1 m/s) and crew and engine damage. It
//! refuses a step that would put a track sample on a vehicle-blocked node
//! or onto a slope steeper than `max_slope_pct`; a vehicle whose footprint
//! ends up on blocked ground (a ditch dug under it) is immobile (shown as
//! bogged) until the ground opens again. A new trench crossing (a track
//! sample over ground dug 1 m or more after 2 s with none) rolls `bog_pct`
//! once (RNG `BOG`, keyed by the crossing count).
//!
//! **Orders (S3, `crate::orders`).** A holding vehicle with a `FaceUnits`
//! point pivots until its front is within 2° of it. A vehicle with escort
//! followers drives no faster than the slowest of them walks.
//!
//! **Path follower** ([`MatchState::move_vehicles`], Movement stage,
//! serial in ascending id after the soldiers): turns the squad's path into
//! throttle and steer, halts on an attack-move while its main gun has a
//! target it can fire at (S3 gunnery), pivots when the heading error is over 60° at low
//! speed, reverses for a `Move` whose target was behind and within 40 m,
//! yields to vehicles and wrecks in a box at least 1.5 hull lengths ahead
//! (between two crossing vehicles the higher id yields; two meeting
//! head-on both brake and keep right), slows to walking pace with a
//! friendly soldier within 4 m ahead, re-checks the segments ahead against
//! the block layer every 0.5 s, and re-paths with an avoided node after 5
//! s with under 1 m of progress (at most one re-path per 2 s). After each
//! vehicle's step, soldiers inside its footprint are pushed out sideways,
//! never into deeper dug ground, and never a man whose capsule top is below
//! the hull's belly (in a trench under a crossing tank).
//!
//! **Derived** ([`VehicleDerived`], not saved): the vehicle index (a second
//! [`SpatialHash`] of vehicles and wrecks at their hull origins; queries
//! pad by [`VehicleDerived::max_reach`]) and the world-space box frames are
//! rebuilt at the start of Movement (soldiers plan against them) and after
//! the vehicles drive, and on load. The block layer is a bit per grid node:
//! blocked within 2 m of an AT-ditch line where the node's `dug` depth is
//! at least the vehicles' `ditch_block`, or under a wreck's footprint
//! (padded 2 m), dilated by one node; one more dilation is a clearance band
//! that paths pay ×4 to enter and smoothing never cuts into, because a
//! hull pivoting there could put a sample on a blocked node. It is updated
//! at the end of each tick
//! from the terrain's dirty tiles and from rectangles marked when a ditch
//! line or a wreck is added or removed, and rebuilt on load; readers during
//! a tick see the layer as of the end of the previous tick.

use frontline_content::setup::VehicleRulesSetup;
use frontline_content::tuning::{DrivingTuning, VehiclePathTuning};
use frontline_content::vehicle::{FixedVec3, VehicleSetup};
use frontline_content::vehicle::{MAX_PASSENGERS, MAX_SHIELDS};
use frontline_content::{
    COMPONENTS, ComponentKind, Frame, MAX_ARMOUR_BOXES, MatchSetup, MobilityKind, MountKind,
    SeatRole,
};
use serde::{Deserialize, Serialize};

use crate::armour::deg;
use crate::combat::SatU16;
use crate::damage::ArmourEv;
use crate::ecs::{Entities, EntityKind, PlayerId, SimId, Transform, Velocity};
use crate::fx::{Fx, FxVec2, FxVec3};
use crate::game::{MatchState, Nav, NavPhase, Order, PathQueue, PathReq, Squad, SquadId};
use crate::hash::HashCache;
use crate::rng::{Purpose, RngStream};
use crate::snapshot::{ArmourEventKind, NONE_U8};
use crate::spatial::SpatialHash;
use crate::terrain::{Heightfield, SPACING_M, TRENCH_NAV_DM};

mod block;
mod drive;
mod follow;
mod geometry;
#[cfg(test)]
mod tests;
mod upkeep;

pub use self::block::*;
pub use self::drive::*;
pub(crate) use self::follow::*;
pub use self::geometry::*;

/// Height samples per track, rear (0) to front (4).
pub const TRACK_SAMPLES: usize = 5;
/// Vehicle circles a soldier avoids at most, on top of his neighbours.
pub const MAX_VEHICLE_CIRCLES: usize = 4;
// S3b: the driving, yielding, path-cost and pose values are rules data
// (`[vehicles.driving]` and `[vehicles.path]`, `frontline_content::tuning`).

/// Main-gun ammo choice (`SetAmmo`; S3 stage 4 acts on it).
#[derive(
    Copy, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Default, Serialize, Deserialize,
)]
#[repr(u8)]
pub enum AmmoChoice {
    #[default]
    Auto = 0,
    Ap = 1,
    He = 2,
    /// S3b: the special penetrator (PzGr 40 APCR); the standard one on a
    /// gun without it.
    Apcr = 3,
}

/// One crew seat, in the def's seat order.
#[derive(Copy, Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub struct Seat {
    /// 0: nobody in it (the crewman died or moved to another seat).
    pub hp: u16,
    /// Ticks left of a crewman moving in (0: none). The seat and the one he
    /// left both count as empty meanwhile.
    pub swap: u16,
    /// The seat index he comes from while `swap > 0`.
    pub swap_from: u8,
    /// S3c: an infantryman who re-crewed the vehicle, not a trained crewman
    /// (`[vehicles.recrew]` untrained penalties).
    pub untrained: bool,
}

/// S9: a served gun's mode (`docs/slices/S9-at-guns.md` 6).
#[derive(Copy, Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[repr(u8)]
pub enum GunState {
    Limbered = 0,
    #[default]
    Emplaced = 1,
    Emplacing = 2,
    Packing = 3,
    Pushing = 4,
    Hitched = 5,
    Hitching = 6,
    Unhitching = 7,
}

/// S9: one service slot's occupant.
#[derive(Copy, Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub struct Slot {
    /// The man at this slot (his `Unit::serving` names it back).
    pub man: Option<SimId>,
    /// Ticks left of a man moving in after a swap (0: none).
    pub swap: u16,
}

/// S9: a served gun's crew and mode (`crate::guns`). The men are ordinary
/// soldiers; each tick the slots are mirrored into `VehicleState::seats`
/// so gunnery and spotting read them like a tank's crew.
#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub struct Served {
    /// The crew's soldier squad (its members serve the slots).
    pub crew: Option<SquadId>,
    /// In `VehicleSetup::service` order.
    pub slots: Vec<Slot>,
    pub state: GunState,
    /// Ticks left of the current state change (Build B).
    pub timer: u16,
    /// The tow it is hitched to (Build B).
    pub hitched: Option<SimId>,
    /// Hold fire until a target is within this (m; 0: off).
    pub hold_fire_m: u16,
    /// Ticks with no man of the owner near (Build B).
    pub abandon_ticks: u16,
    /// Ticks left of a trail re-lay (Build B).
    pub relay_ticks: u16,
    /// The yaw an emplacing or re-laying gun is turning to.
    pub relay_to: Option<Fx>,
}

/// One vehicle MG (coax or hull), in mount order after the main gun.
#[derive(Copy, Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub struct MgState {
    /// The soldier it engages.
    pub target: Option<SimId>,
    /// Ticks until the next round.
    pub cooldown: u16,
    /// Rounds fired (the fire-interval spread, as a soldier's `shots`).
    pub shots: u32,
    /// Rounds fired from the current belt.
    pub belt: u16,
    /// S3b Fix: rounds spent from the mount's stowage (`MountSetup::rounds`;
    /// stays 0 on an unlimited mount). Refilled a belt per base rearm step.
    pub spent: u32,
    /// S8a pintle mounts: the MG's yaw from the hull front (radians,
    /// positive left), within the mount's arc; 0 on other kinds.
    pub yaw: Fx,
}

/// S8b: a truck's `DropCrates` in progress.
#[derive(Copy, Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct CrateDrop {
    /// Where it drives to and drops.
    pub point: FxVec2,
    /// Crates still to drop.
    pub count: u8,
    pub kind: frontline_content::setup::SupplyKind,
    /// The first tick the next crate may go down.
    pub next_tick: u64,
}

/// Per-vehicle state (`MatchState::vehicles`), saved and hashed through
/// postcard bytes. Fields the later S3 stages act on (gunnery, damage,
/// repair, escort) are here from the start so the save shape is stable.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct VehicleState {
    /// Index into `MatchSetup::vehicles`.
    pub type_idx: u16,
    /// Hull pitch (positive: nose up) and roll (positive: left side up),
    /// radians, within ±`vehicles.driving.max_tilt_deg`.
    pub pitch: Fx,
    pub roll: Fx,
    /// Hull-relative turret yaw and gun pitch (radians).
    pub turret_yaw: Fx,
    pub gun_pitch: Fx,
    /// Signed speed along the hull's forward axis (m/s).
    pub speed: Fx,
    /// Planar velocity averaged over about 1 s (gunnery lead).
    pub avg_vel: FxVec2,
    /// Following its path backwards (a short `Move` to a point behind).
    pub reverse: bool,
    /// In the def's seat order.
    pub seats: Vec<Seat>,
    /// HP by `ComponentKind::index`.
    pub components: [u16; COMPONENTS],
    /// Main-gun rounds left, per entry of the main gun's ammo list
    /// (penetrator first, then HE).
    pub ammo: Vec<u16>,
    /// The ammo-list entry in the breech, if loaded.
    pub loaded: Option<u8>,
    pub ammo_choice: AmmoChoice,
    /// Main-gun reload ticks left.
    pub reload: u16,
    /// The main gun's target: an enemy vehicle (`AttackUnit` or auto, AP)
    /// or an enemy soldier (HE at the best infantry group).
    pub target: Option<SimId>,
    /// `AttackUnit`'s vehicle: the main gun focuses it while it is seen.
    pub attack: Option<SimId>,
    /// Against a vehicle target: aim at its turret, not its hull (chosen at
    /// each re-target, `crate::gunnery::aim_choice`).
    pub aim_turret: bool,
    /// Coax and hull MGs, in mount order after the main gun.
    pub mgs: Vec<MgState>,
    /// Shots already fired at `target` (ranging in).
    pub ranging: u8,
    /// Ticks since the main gun fired, saturating (`u16::MAX`: never).
    pub since_fire: u16,
    /// S8b (6.9): ticks at speed zero, saturating (recon optics).
    pub still_ticks: u16,
    /// S8b (section 7): a supply truck's stock in grams, by
    /// `SupplyKind::index` (0 on every other vehicle).
    pub cargo_g: [u32; 3],
    /// S10a: a truck's construction material in grams (outside `cargo_g`;
    /// `cargo_g` plus this stays within `cap_kg_total`).
    pub material_g: u32,
    /// S8b: `DropCrates` in progress (only on a truck).
    pub drop: Option<CrateDrop>,
    /// Ticks the engine fire has burned (0: not burning).
    pub burn: u16,
    /// S3b: ticks the ammo fire has burned (0: none); it knocks the
    /// vehicle out after the rules' `damage.ammo_fire_s`.
    pub ammo_fire: u16,
    /// Component index being field-repaired.
    pub repairing: Option<u8>,
    /// Field-repair progress of `repairing`, in HP × ticks (the def's rate
    /// spread over ticks).
    pub repair_progress: u32,
    /// Ticks in a row inside the own base (base repair, rearm and crew).
    pub base_ticks: u32,
    /// S5a: priced base rearm steps due and not yet paid
    /// (`crate::supply::DUE_*` bits; 0 outside the base).
    pub supply_due: u8,
    /// The player whose round last hit it (credited for crew that die in a
    /// fire or with the vehicle).
    pub last_attacker: Option<u8>,
    /// Ticks left bogged in a trench crossing.
    pub bog: u32,
    /// A track sample is on a vehicle-blocked node (immobile, shown as
    /// bogged, until the ground opens).
    pub on_blocked: bool,
    /// A track sample is over ground dug at least `crossing_dug`.
    pub crossing: bool,
    /// Trench crossings started (the bog roll's key).
    pub crossings: u32,
    /// Ticks in a row with no track sample over dug ground, saturating.
    pub clear_ticks: u16,
    /// Stuck check: where the last metre of progress was measured, and the
    /// ticks since.
    pub progress_at: FxVec2,
    pub progress_ticks: u16,
    /// Tick of the last follower re-path (stuck or newly blocked).
    pub repath_tick: Option<u64>,
    /// S8b, wheeled: where the current series of stuck re-paths began, and
    /// its length (`wheeled_stuck_repaths`).
    pub stuck_at: FxVec2,
    pub stuck_repaths: u8,
    /// Soldiers escorting it (`FollowUnits`), ascending; listed afresh
    /// every Intent stage (`crate::orders`).
    pub followers: Vec<SimId>,
    /// Set when knocked out (the entity is then a `Wreck`).
    pub wreck_tick: Option<u64>,
    /// S9 (`docs/slices/S9-at-guns.md` 3, 4): a served gun's state.
    pub served: Option<Served>,
    /// S9: the gun this tow has hitched (Build B).
    pub towing: Option<SimId>,
    /// `FaceUnits`: the point the hull front turns to while holding.
    pub face: Option<FxVec2>,
    /// S7 casemate gunnery: the world yaw the gunner wants the hull turned
    /// to (the target's bearing lies outside the gun's arc); the driver
    /// pivots toward it while holding (after a followed path and a
    /// `FaceUnits` turn), `crate::gunnery` sets and clears it.
    pub lay_turn: Option<Fx>,
    /// S3b `SuppressUnits`: the line (both ends equal for a point) the MGs
    /// and, every `combat.suppress.tank_he_s`, the main gun's HE fire at
    /// while holding (`crate::gunnery`).
    pub suppress: Option<[FxVec2; 2]>,
    /// S3c (`crate::bail`): abandoned since this tick (the entity is then
    /// `EntityKind::Abandoned`), and why (`bail::AB_*`; 0 while not).
    pub abandoned: Option<u64>,
    pub abandon_cause: u8,
    /// S3c: per seat, ticks left of its man getting out (0: not leaving).
    pub exit: Vec<u16>,
    /// S3c: the crew squad its crew became (while abandoned).
    pub crew_squad: Option<SquadId>,
    /// S3c: planar direction of travel of the last round that struck it
    /// (zero: none); bailing men get out on the side it goes to.
    pub last_hit_dir: FxVec2,
    /// S3c: ticks of the last and the previous penetration.
    pub last_pen: Option<u64>,
    pub prev_pen: Option<u64>,
    /// S3c: the squad boarding it (`Recrew`) and its boarding ticks so far.
    pub board: Option<(SquadId, u16)>,
    /// S3c: the owner ordered the crew out (`Abandon`); acted on in the
    /// Status stage.
    pub bail_order: bool,
    /// S8a transports (`crate::transport`): the soldier in each passenger
    /// slot (empty for other vehicles).
    pub riders: Vec<Option<SimId>>,
    /// S8a: ticks until the door takes the next man in or out.
    pub door_ticks: u16,
    /// S8a: `Disembark` under way (one man out per door or side time).
    pub unload: Option<Unload>,
    /// S8a: the loaded trip under way, from the first man aboard to the
    /// last man out (report counters only).
    pub trip: Option<Trip>,
    /// S15 R3: its riders are getting off by themselves (all slots at once
    /// when the timer runs out); only on a vehicle with rider slots.
    pub rider_off: Option<crate::s15::RiderOff>,
}

/// S8a: an unload under way (`crate::transport`).
#[derive(Copy, Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub struct Unload {
    /// Over the sides (faster, raised) instead of the door.
    pub over_sides: bool,
    /// Ordered while under fire (report counter).
    pub under_fire: bool,
}

/// S8a: a loaded trip (`crate::transport`; report counters only).
#[derive(Copy, Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub struct Trip {
    /// Where the first man boarded, and when.
    pub from: FxVec2,
    pub since: u64,
    /// Squads that boarded on this trip (saturating).
    pub squads: u8,
    /// Walking speed of the first squad aboard (mm/s).
    pub walk_mm_s: u32,
}

impl VehicleState {
    /// A fresh, full vehicle of type `type_idx` (crew at full HP, every
    /// component whole, full ammo).
    pub fn new(type_idx: u16, v: &VehicleSetup, rules: &VehicleRulesSetup) -> VehicleState {
        let crew = rules.crew_hp.sat_u16();
        let mut components = [0u16; COMPONENTS];
        for c in &v.components {
            components[c.kind.index()] = c.hp.sat_u16();
        }
        VehicleState {
            type_idx,
            pitch: Fx::ZERO,
            roll: Fx::ZERO,
            turret_yaw: Fx::ZERO,
            gun_pitch: Fx::ZERO,
            speed: Fx::ZERO,
            avg_vel: FxVec2::ZERO,
            reverse: false,
            seats: v
                .seats
                .iter()
                .map(|_| Seat {
                    hp: crew,
                    ..Seat::default()
                })
                .collect(),
            components,
            ammo: v
                .main_gun()
                .map_or_else(Vec::new, |g| g.ammo.iter().map(|a| a.count).collect()),
            loaded: None,
            ammo_choice: AmmoChoice::Auto,
            reload: 0,
            target: None,
            attack: None,
            aim_turret: false,
            mgs: v
                .mg_mounts()
                .iter()
                .map(|m| MgState {
                    yaw: crate::gunnery::pintle_rest(m),
                    ..MgState::default()
                })
                .collect(),
            ranging: 0,
            since_fire: u16::MAX,
            still_ticks: 0,
            cargo_g: [0; 3],
            material_g: 0,
            drop: None,
            burn: 0,
            ammo_fire: 0,
            repairing: None,
            repair_progress: 0,
            base_ticks: 0,
            supply_due: 0,
            last_attacker: None,
            bog: 0,
            on_blocked: false,
            crossing: false,
            crossings: 0,
            clear_ticks: u16::MAX,
            progress_at: FxVec2::ZERO,
            progress_ticks: 0,
            repath_tick: None,
            stuck_at: FxVec2::ZERO,
            stuck_repaths: 0,
            followers: Vec::new(),
            wreck_tick: None,
            served: v.served().then(|| Served {
                crew: None,
                slots: vec![Slot::default(); v.service.len()],
                state: GunState::Emplaced,
                timer: 0,
                hitched: None,
                hold_fire_m: 0,
                abandon_ticks: 0,
                relay_ticks: 0,
                relay_to: None,
            }),
            towing: None,
            face: None,
            lay_turn: None,
            suppress: None,
            abandoned: None,
            abandon_cause: 0,
            exit: vec![0; v.seats.len()],
            crew_squad: None,
            last_hit_dir: FxVec2::ZERO,
            last_pen: None,
            prev_pen: None,
            board: None,
            bail_order: false,
            riders: vec![None; v.transport.as_ref().map_or(0, |t| t.slots.len())],
            door_ticks: 0,
            unload: None,
            trip: None,
            rider_off: None,
        }
    }

    /// A new move, stop or retreat order ends an `AttackUnit` focus, a
    /// `FaceUnits` turn, a `SuppressUnits` line and a field repair
    /// (`crate::orders`).
    pub fn clear_orders(&mut self) {
        self.attack = None;
        self.face = None;
        self.lay_turn = None;
        self.suppress = None;
        self.repairing = None;
        self.repair_progress = 0;
        self.drop = None;
    }

    /// The seat of `role`, if the vehicle has one.
    pub fn seat(&self, v: &VehicleSetup, role: SeatRole) -> Option<&Seat> {
        v.seats
            .iter()
            .position(|s| s.role == role)
            .and_then(|k| self.seats.get(k))
    }

    /// Whether `role`'s seat is manned and not mid-swap.
    pub fn manned(&self, v: &VehicleSetup, role: SeatRole) -> bool {
        self.seat(v, role).is_some_and(|s| s.hp > 0 && s.swap == 0)
    }

    #[inline]
    pub fn component(&self, k: ComponentKind) -> u16 {
        self.components[k.index()]
    }

    /// Whether its armament is out (bail-out "useless" and "under fire"
    /// triggers, AI): the main gun destroyed; S8a-1: without a main gun,
    /// every MG dry or without its crewman.
    pub fn gun_out(&self, v: &VehicleSetup) -> bool {
        if v.main_gun().is_some() {
            return self.component(ComponentKind::Gun) == 0;
        }
        // S8b: a truck has no armament to be out of (`all` on nothing
        // would read true and bail its crew at once).
        if v.mounts.is_empty() {
            return false;
        }
        v.mg_mounts()
            .iter()
            .zip(&self.mgs)
            .all(|(m, st)| m.rounds.is_some_and(|n| st.spent >= n) || !self.manned(v, m.seat))
    }

    /// Cannot move at all: no driver, engine or a track destroyed, bogged,
    /// on blocked ground, under repair, or a wreck.
    pub fn immobile(&self, v: &VehicleSetup) -> bool {
        self.wreck_tick.is_some()
            || self.abandoned.is_some()
            || self.bog > 0
            || self.on_blocked
            || self.repairing.is_some()
            || self.immobilised(v)
    }

    /// S9: a served gun may fire only emplaced and not re-laying (every
    /// other vehicle may).
    pub fn gun_ready(&self) -> bool {
        self.served
            .as_ref()
            .is_none_or(|s| s.state == GunState::Emplaced && s.relay_ticks == 0)
    }

    /// Mechanically unable to move (`vehicle_flags::IMMOBILISED`): no
    /// driver, engine, a track or wheel axle (S8b) or (S3b) the
    /// transmission destroyed.
    pub fn immobilised(&self, v: &VehicleSetup) -> bool {
        // S9: a served gun has no driver; its wheels decide (Build B).
        (!v.served() && !self.manned(v, SeatRole::Driver)) || self.mobility_part_out(v)
    }

    /// Whether any mobility part the def has (engine, transmission, tracks
    /// or wheels) is at 0 HP. S8b: a part the def lacks reads 0 HP and
    /// does not count.
    pub fn mobility_part_out(&self, v: &VehicleSetup) -> bool {
        ComponentKind::ALL.iter().any(|&k| {
            (k.is_running_gear()
                || matches!(k, ComponentKind::Engine | ComponentKind::Transmission))
                && v.has_part(k)
                && self.component(k) == 0
        })
    }

    /// Checks a loaded state against its def (untrusted saves): counts
    /// match, values in range. References are checked by the caller.
    pub(crate) fn validate(&self, s: &MatchSetup, map: Fx, tick: u64) -> Result<(), &'static str> {
        let Some(v) = s.vehicles.get(self.type_idx as usize) else {
            return Err("vehicle type out of range");
        };
        let r = &s.rules.vehicles;
        let tilt = deg(r.driving.max_tilt_deg as i32) + Fx::from_milli(1);
        let top = Fx::from(v.mobility.speed).max(Fx::from(v.mobility.reverse));
        // S9: a served gun's mirrored seats carry the slot swap.
        let swap_max = r
            .seat_swap_ticks
            .max(r.guns.slot_swap_s * s.tick_hz)
            .sat_u16();
        let main_ammo: &[_] = v.main_gun().map_or(&[], |g| &g.ammo);
        let bad = self.seats.len() != v.seats.len()
            || self.seats.iter().any(|st| {
                st.hp as u32 > r.crew_hp
                    || st.swap > swap_max
                    || (st.swap > 0 && st.swap_from as usize >= v.seats.len())
            })
            || v.components
                .iter()
                .any(|c| self.components[c.kind.index()] as u32 > c.hp)
            || self.ammo.len() != main_ammo.len()
            || self.ammo.iter().zip(main_ammo).any(|(n, a)| *n > a.count)
            || self.loaded.is_some_and(|l| l as usize >= self.ammo.len())
            || self
                .ammo
                .iter()
                .zip(main_ammo)
                .enumerate()
                .any(|(k, (n, a))| {
                    *n as u32 + (self.loaded == Some(k as u8)) as u32 > a.count as u32
                })
            || self.reload as u32
                > v.main_gun()
                    .map_or(0, |g| s.weapons[g.weapon as usize].reload_ticks * 2)
            || self.mgs.len() != v.mg_mounts().len()
            || self.mgs.iter().zip(v.mg_mounts()).any(|(m, mt)| {
                let w = &s.weapons[mt.weapon as usize];
                m.belt as u32 >= w.magazine.max(1)
                    || m.spent > mt.rounds.unwrap_or(0)
                    || m.cooldown as u32
                        > w.reload_ticks.max(w.interval_milli.div_ceil(1000)).max(1)
                    || !crate::gunnery::pintle_yaw_ok(mt, m.yaw)
            })
            || self.burn as u32 > r.fire_burnout_ticks
            || self.ammo_fire as u32 > r.damage.ammo_fire_s * s.tick_hz.max(1)
            || self.repairing.is_some_and(|k| {
                v.components
                    .iter()
                    .find(|c| c.kind.index() == k as usize)
                    .and_then(|c| c.repair.as_ref())
                    .is_none_or(|rep| self.repair_progress >= rep.ticks.max(1))
            })
            || (self.repairing.is_none() && self.repair_progress != 0)
            || self
                .last_attacker
                .is_some_and(|p| p as usize >= s.players.len())
            // S5a: due rearm steps only in the base, only when priced.
            || self.supply_due & !7 != 0
            || (self.supply_due != 0 && (self.base_ticks == 0 || s.rules.supply.is_none()))
            || self.pitch.abs() > tilt
            || self.roll.abs() > tilt
            || self.turret_yaw.abs() > Fx::PI
            || self.gun_pitch.abs() > Fx::FRAC_PI_2
            || self.speed.abs() > top.mul_int(2) + Fx::ONE
            || self.avg_vel.x.abs() > Fx::from_int(100)
            || self.avg_vel.y.abs() > Fx::from_int(100)
            || self.bog > v.mobility.unbog_ticks[1]
            || self.repairing.is_some_and(|k| k as usize >= COMPONENTS)
            || !(Fx::ZERO..=map).contains(&self.progress_at.x)
            || !(Fx::ZERO..=map).contains(&self.progress_at.y)
            || !(Fx::ZERO..=map).contains(&self.stuck_at.x)
            || !(Fx::ZERO..=map).contains(&self.stuck_at.y)
            || self.repath_tick.is_some_and(|t| t > tick)
            || self.wreck_tick.is_some_and(|t| t > tick)
            || self.followers.len() > crate::unit::MAX_UNITS
            || !self.followers.windows(2).all(|w| w[0] < w[1])
            || self.face.is_some_and(|f| {
                !(Fx::ZERO..=map).contains(&f.x) || !(Fx::ZERO..=map).contains(&f.y)
            })
            || (self.wreck_tick.is_some() && self.face.is_some())
            // S7: only a casemate gun asks for a hull turn, within ±π.
            || self.lay_turn.is_some_and(|y| {
                y.abs() > Fx::PI
                    || s.vehicles
                        .get(self.type_idx as usize)
                        .is_none_or(|v| v.gun_arc_deg.is_none())
            })
            || ((self.wreck_tick.is_some() || self.abandoned.is_some()) && self.lay_turn.is_some())
            || self.suppress.is_some_and(|l| {
                l.iter()
                    .any(|p| !(Fx::ZERO..=map).contains(&p.x) || !(Fx::ZERO..=map).contains(&p.y))
            })
            || (self.wreck_tick.is_some() && self.suppress.is_some())
            // S3b Fix: a knock-out puts both fires out (`knock_out`).
            || (self.wreck_tick.is_some() && (self.ammo_fire != 0 || self.burn != 0))
            // S3c: exits only out of an abandoned vehicle, each within its
            // hatch queue's time; nothing else of a live crew while abandoned.
            || self.exit.len() != self.seats.len()
            || self.abandoned.is_some_and(|t| t > tick)
            || (self.abandoned.is_some() != (self.abandon_cause != 0))
            || self.abandon_cause > crate::bail::AB_GUN
            || (self.abandoned.is_some() && self.wreck_tick.is_some())
            || self.exit.iter().zip(&self.seats).any(|(&e, st)| {
                e != 0 && (self.abandoned.is_none() || st.hp == 0)
            })
            || self.exit.iter().any(|&e| e as u32 > crate::bail::exit_max(v, s))
            // A boarding squad on a live vehicle only on a served gun (S9:
            // an own gun with no crew is boarded without being abandoned,
            // bail.rs `own_gun_unserved`; fuzz finding G1).
            || (self.abandoned.is_none()
                && (self.crew_squad.is_some() || (self.board.is_some() && self.served.is_none())))
            || (self.abandoned.is_some()
                && (self.target.is_some()
                    || self.attack.is_some()
                    || !self.followers.is_empty()
                    || self.face.is_some()
                    || self.suppress.is_some()
                    || self.repairing.is_some()
                    || self.bail_order))
            || self.board.is_some_and(|(_, t)| t as u32 > crate::bail::board_max(v, s))
            || self.last_pen.is_some_and(|t| t > tick)
            || self.prev_pen.is_some_and(|t| self.last_pen.is_none_or(|l| t > l))
            || self.last_hit_dir.x.abs() > Fx::from_int(2)
            || self.last_hit_dir.y.abs() > Fx::from_int(2)
            || (self.wreck_tick.is_some() && self.bail_order)
            // S8b: cargo only on a truck, within its cap; a wreck holds none.
            || self.cargo_g.iter().any(|&g| g > v.supply.map_or(0, |t| t.cap_g))
            || (self.wreck_tick.is_some() && self.cargo_g != [0; 3])
            // S10a: material only on a truck, cargo plus material within its cap.
            || self.cargo_g.iter().map(|&g| g as u64).sum::<u64>() + self.material_g as u64
                > v.supply.map_or(0, |t| t.cap_g) as u64
                && self.material_g > 0
            || (self.wreck_tick.is_some() && self.material_g != 0)
            || self.drop.is_some_and(|d| {
                v.supply.is_none()
                    || self.wreck_tick.is_some()
                    || d.count == 0
                    || d.count > crate::structures::MAX_DROP
                    || !(Fx::ZERO..=map).contains(&d.point.x)
                    || !(Fx::ZERO..=map).contains(&d.point.y)
            })
            // S15 R3: a timer running, a reason of R3a-c, on a vehicle with
            // rider slots (an exposed deck, S15 Fix review 8: `riders_jump`
            // counts no other down) that is not a wreck.
            || self.rider_off.is_some_and(|r| {
                v.transport.as_ref().is_none_or(|t| !t.exposed)
                    || r.ticks == 0
                    || r.ticks as u64
                        > (s.rules.riders.exit_ms as u64 * s.tick_hz as u64).div_ceil(1000)
                    || !(crate::s15::rider_exit::SUPPRESSED..=crate::s15::rider_exit::GUN_FIRED)
                        .contains(&r.why)
                    || self.riders.is_empty()
                    || self.wreck_tick.is_some()
            });
        if bad {
            return Err("vehicle state is out of range");
        }
        Ok(())
    }
}
