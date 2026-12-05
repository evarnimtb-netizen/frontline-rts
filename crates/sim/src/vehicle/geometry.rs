//! Vehicles, geometry: hull frames, armour boxes, ground sampling and pose.

use super::*;

// ------------------------------------------------------------- geometry --

pub(crate) fn v3(f: FixedVec3) -> FxVec3 {
    FxVec3::new(f.x.into(), f.y.into(), f.z.into())
}

/// Unit vector of heading `yaw`.
#[inline]
pub fn yaw_dir(yaw: Fx) -> FxVec2 {
    let (s, c) = yaw.sin_cos();
    FxVec2::new(c, s)
}

/// S8a: one MG shield's geometry ([`Geo::shields`]).
pub type ShieldGeo = (Option<(u8, FxVec3)>, FxVec3, FxVec3);

/// S8a: the armour box (hull frame) a passenger slot sits in: the first
/// open box holding its centre, else the first box holding it, else the
/// last box.
fn slot_box(v: &VehicleSetup, sl: &frontline_content::vehicle::BoxSetup) -> u8 {
    let c = v3(sl.center);
    let inside = |b: &&frontline_content::vehicle::ArmourBoxSetup| {
        let (bc, bh) = (v3(b.bounds.center), v3(b.bounds.half));
        b.frame == Frame::Hull
            && (c.x - bc.x).abs() <= bh.x
            && (c.y - bc.y).abs() <= bh.y
            && (c.z - bc.z).abs() <= bh.z
    };
    let n = v.boxes.len().clamp(1, MAX_ARMOUR_BOXES);
    let boxes = &v.boxes[..n];
    boxes
        .iter()
        .position(|b| b.open != 0 && inside(&b))
        .or_else(|| boxes.iter().position(|b| inside(&b)))
        .unwrap_or(n - 1) as u8
}

/// Geometry of a vehicle type in sim units, derived from its setup.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct Geo {
    /// Hull box in the hull frame (x forward, y left, z up from the
    /// ground under the hull's centre).
    pub hull_center: FxVec3,
    pub hull_half: FxVec3,
    /// Turret pivot in the hull frame; turret box in the turret frame.
    pub pivot: FxVec3,
    pub turret_center: FxVec3,
    pub turret_half: FxVec3,
    /// Track centrelines at ±`track_y`.
    pub track_y: Fx,
    /// Avoidance circle radius (half the hull width plus the rules'
    /// `circle_pad_mm`).
    pub circle_r: Fx,
    /// Hull pitch and roll limit (the rules' `max_tilt_deg`).
    pub max_tilt: Fx,
    /// Horizontal radius around the hull origin covering hull, turret and
    /// gun in any pose.
    pub reach: Fx,
    /// Commander's eye above the hull origin.
    pub eye: Fx,
    /// S3b barrel box: the main gun's trunnion (`(0, muzzle.y, muzzle.z)`
    /// in the turret frame), the muzzle's distance along the gun, and the
    /// box's half extents (half the barrel length, its radius twice).
    pub trunnion: FxVec3,
    pub muzzle_x: Fx,
    pub barrel_half: FxVec3,
    /// S7: the armour boxes (frame, centre, half extents; hull frame from
    /// the origin, turret frame from the pivot), `n_boxes` in use; box 0
    /// is `hull_*`, a turret box equals `turret_*`.
    pub boxes: [(Frame, FxVec3, FxVec3); MAX_ARMOUR_BOXES],
    pub n_boxes: u8,
    /// [`VehicleSetup::upper_box`].
    pub upper: u8,
    /// S13 review V3a: [`VehicleSetup::glacis_box`], the hull body's top
    /// box (0 before S13; an S13 superstructure).
    pub body_top: u8,
    /// S8a MG shields: (index into `VehicleState::mgs` of the pintle it
    /// turns with, that pintle's pivot), centre, half extents (from the
    /// pivot in the MG's frame, or the hull frame); `n_shields` in use.
    pub shields: [ShieldGeo; MAX_SHIELDS],
    pub n_shields: u8,
    /// S8a transports: passenger slot boxes (hull frame centre, half
    /// extents, the open armour box holding it), `n_slots` in use; bit
    /// `k` of `slots_above_rim` set when slot `k`'s top rises over that
    /// box's rim (S8a-9); a man going over the side is raised `exit_raise`.
    pub slots: [(FxVec3, FxVec3, u8); MAX_PASSENGERS],
    pub n_slots: u8,
    pub slots_above_rim: u16,
    pub exit_raise: Fx,
}

impl Geo {
    pub fn of(v: &VehicleSetup, drv: &DrivingTuning) -> Geo {
        let hull_center = v3(v.hull.center);
        let hull_half = v3(v.hull.half);
        let pivot = v3(v.turret_pivot);
        let turret_center = v3(v.turret.center);
        let turret_half = v3(v.turret.half);
        let track_y = v
            .components
            .iter()
            .find(|c| {
                // S8b: the first running gear the def has (an absent
                // part has no anchors).
                matches!(
                    c.kind,
                    ComponentKind::TrackLeft | ComponentKind::WheelsFront
                ) && !c.anchors.is_empty()
            })
            .and_then(|c| c.anchors.first())
            .map(|a| Fx::from(a.pos.y).abs())
            .filter(|y| *y > Fx::ZERO && *y <= hull_half.y)
            .unwrap_or_else(|| hull_half.y.mul_int(85).div_int(100));
        let hull_r = FxVec2::new(hull_center.x.abs() + hull_half.x, hull_half.y).length();
        let turret_r = pivot.xy().length()
            + FxVec2::new(turret_center.x.abs() + turret_half.x, turret_half.y).length();
        let main = v.main_gun();
        let main_muzzle = main.map_or(FxVec3::ZERO, |m| v3(m.muzzle));
        let gun_r = if main.is_some() {
            pivot.xy().length() + main_muzzle.xy().length()
        } else {
            Fx::ZERO
        };
        // S8a: pintle MGs (pivot plus muzzle) and shields reach out too.
        let pintle_r = v
            .mounts
            .iter()
            .filter(|m| m.kind == MountKind::Pintle)
            .map(|m| v3(m.pivot).xy().length() + v3(m.muzzle).xy().length())
            .fold(Fx::ZERO, Fx::max);
        let shield_r = v
            .shields
            .iter()
            .map(|sh| {
                let base = sh
                    .mount
                    .and_then(|k| v.mounts.get(k as usize))
                    .map_or(Fx::ZERO, |m| v3(m.pivot).xy().length());
                let (c, h) = (v3(sh.bounds.center), v3(sh.bounds.half));
                base + FxVec2::new(c.x.abs() + h.x, c.y.abs() + h.y).length()
            })
            .fold(Fx::ZERO, Fx::max);
        // S7: every armour box (hull frame: its corner from the origin;
        // turret frame: as the turret). The two S3 boxes add nothing new.
        let mut boxes = [(Frame::Hull, FxVec3::ZERO, FxVec3::ZERO); MAX_ARMOUR_BOXES];
        let mut box_r = Fx::ZERO;
        for (k, b) in v.boxes.iter().take(MAX_ARMOUR_BOXES).enumerate() {
            let (c, h) = (v3(b.bounds.center), v3(b.bounds.half));
            boxes[k] = (b.frame, c, h);
            let r = FxVec2::new(c.x.abs() + h.x, c.y.abs() + h.y).length();
            box_r = box_r.max(match b.frame {
                Frame::Hull => r,
                Frame::Turret => pivot.xy().length() + r,
            });
        }
        Geo {
            hull_center,
            hull_half,
            pivot,
            turret_center,
            turret_half,
            track_y,
            circle_r: hull_half.y + Fx::from_milli(drv.circle_pad_mm as i32),
            max_tilt: deg(drv.max_tilt_deg as i32),
            reach: hull_r
                .max(turret_r)
                .max(gun_r)
                .max(box_r)
                .max(pintle_r)
                .max(shield_r),
            eye: v.eye_height.into(),
            trunnion: FxVec3::new(Fx::ZERO, main_muzzle.y, main_muzzle.z),
            muzzle_x: main_muzzle.x,
            barrel_half: main.map_or(FxVec3::ZERO, |m| {
                let r: Fx = m.barrel_radius.into();
                FxVec3::new(Fx::from(m.barrel_length).div_int(2), r, r)
            }),
            boxes,
            n_boxes: v.boxes.len().clamp(1, MAX_ARMOUR_BOXES) as u8,
            upper: v.upper_box() as u8,
            body_top: v.glacis_box().min(MAX_ARMOUR_BOXES - 1) as u8,
            shields: {
                let first_mg = v.mounts.len() - v.mg_mounts().len();
                let mut out = [(None, FxVec3::ZERO, FxVec3::ZERO); MAX_SHIELDS];
                for (o, sh) in out.iter_mut().zip(&v.shields) {
                    let turn = sh.mount.and_then(|k| {
                        let m = v.mounts.get(k as usize)?;
                        let mg = (k as usize).checked_sub(first_mg)?;
                        Some((mg as u8, v3(m.pivot)))
                    });
                    *o = (turn, v3(sh.bounds.center), v3(sh.bounds.half));
                }
                out
            },
            n_shields: v.shields.len().min(MAX_SHIELDS) as u8,
            slots: {
                let mut out = [(FxVec3::ZERO, FxVec3::ZERO, 0u8); MAX_PASSENGERS];
                if let Some(t) = &v.transport {
                    for (o, sl) in out.iter_mut().zip(&t.slots) {
                        *o = (v3(sl.center), v3(sl.half), slot_box(v, sl));
                    }
                }
                out
            },
            n_slots: v
                .transport
                .as_ref()
                .map_or(0, |t| t.slots.len().min(MAX_PASSENGERS)) as u8,
            slots_above_rim: v.transport.as_ref().map_or(0, |t| {
                let mut bits = 0u16;
                for (k, sl) in t.slots.iter().enumerate().take(MAX_PASSENGERS) {
                    let b = &v.boxes[slot_box(v, sl) as usize];
                    let top = |c: Fx, h: Fx| c + h;
                    // S15 R4: a rider on the deck is outside every plate.
                    if t.exposed
                        || b.open != 0
                            && top(v3(sl.center).z, v3(sl.half).z)
                                > top(v3(b.bounds.center).z, v3(b.bounds.half).z)
                    {
                        bits |= 1 << k;
                    }
                }
                bits
            }),
            exit_raise: v
                .transport
                .as_ref()
                .map_or(Fx::ZERO, |t| t.exit_raise.into()),
        }
    }

    /// Track sample `k`'s x in the hull frame: rear to front of the hull.
    #[inline]
    fn sample_x(&self, k: usize) -> Fx {
        self.hull_center.x + self.hull_half.x.mul_int(k as i32 - 2).div_int(2)
    }
}

/// An orthonormal basis: forward (x), left (y), up (z).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct Basis {
    pub x: FxVec3,
    pub y: FxVec3,
    pub z: FxVec3,
}

impl Basis {
    /// The hull's rotation `Rz(yaw) · Ry(−pitch) · Rx(roll)`.
    pub fn hull(yaw: Fx, pitch: Fx, roll: Fx) -> Basis {
        let (sy, cy) = yaw.sin_cos();
        let (sp, cp) = pitch.sin_cos();
        let (sr, cr) = roll.sin_cos();
        Basis {
            x: FxVec3::new(cy * cp, sy * cp, sp),
            y: FxVec3::new(
                -(cy * sp * sr) - sy * cr,
                -(sy * sp * sr) + cy * cr,
                cp * sr,
            ),
            z: FxVec3::new(
                -(cy * sp * cr) + sy * sr,
                -(sy * sp * cr) - cy * sr,
                cp * cr,
            ),
        }
    }

    /// This basis turned by `a` about its own up axis (counter-clockwise
    /// seen from above): the turret's.
    pub fn turned(&self, a: Fx) -> Basis {
        let (s, c) = a.sin_cos();
        Basis {
            x: self.x * c + self.y * s,
            y: self.y * c - self.x * s,
            z: self.z,
        }
    }

    /// A local vector in world axes.
    #[inline]
    pub fn apply(&self, v: FxVec3) -> FxVec3 {
        self.x * v.x + self.y * v.y + self.z * v.z
    }
}

/// An oriented box in world space.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct BoxFrame {
    pub center: FxVec3,
    pub axes: Basis,
    pub half: FxVec3,
}

/// World-space frames of one vehicle or wreck (derived, once per tick).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct VehicleFrame {
    pub id: SimId,
    pub owner: PlayerId,
    pub wreck: bool,
    /// Index into `MatchSetup::vehicles`.
    pub type_idx: u16,
    /// Hull origin (on the ground under the hull's centre) and heading.
    pub origin: FxVec3,
    pub yaw: Fx,
    /// Box 0 (the running-gear hull).
    pub hull: BoxFrame,
    /// The gun frame's pivot in world space (turret or, S7, casemate gun).
    pub pivot: FxVec3,
    /// The turret box; S7: a zero box at the pivot for a casemate gun (the
    /// gun frame: its axes are the gun's yaw).
    pub turret: BoxFrame,
    /// S7: the armour boxes in world space (`n_boxes` in use; box 0 is
    /// `hull`, a turret box equals `turret`), and the upper box's index.
    pub boxes: [BoxFrame; MAX_ARMOUR_BOXES],
    pub n_boxes: u8,
    pub upper: u8,
    /// [`Geo::body_top`].
    pub body_top: u8,
    /// S3b: the main gun's exposed barrel, turning and elevating with the
    /// gun (zero half extents: none).
    pub barrel: BoxFrame,
    /// [`Geo::reach`].
    pub reach: Fx,
    /// S8a: MG shields in world space (`n_shields` in use).
    pub shields: [BoxFrame; MAX_SHIELDS],
    pub n_shields: u8,
    /// S8a: the occupied passenger slots' boxes in world space
    /// (`n_riders` in use, ascending slot): the men's hit volumes; each
    /// with its slot index and the armour box holding it.
    pub riders: [BoxFrame; MAX_PASSENGERS],
    pub rider_slot: [u8; MAX_PASSENGERS],
    pub rider_box: [u8; MAX_PASSENGERS],
    pub n_riders: u8,
}

impl VehicleFrame {
    /// The two avoidance circle centres along the hull axis and their
    /// radius.
    pub fn circles(&self, geo: &Geo) -> ([FxVec2; 2], Fx) {
        let c = self.hull.center.xy();
        let a = self.hull.axes.x.xy() * self.hull.half.x.div_int(2);
        ([c + a, c - a], geo.circle_r)
    }

    /// The armour boxes in use.
    #[inline]
    pub fn armour_boxes(&self) -> &[BoxFrame] {
        &self.boxes[..(self.n_boxes as usize).min(MAX_ARMOUR_BOXES)]
    }

    /// S7: the upper box (turret, casemate; S3's turret).
    #[inline]
    pub fn upper_box(&self) -> &BoxFrame {
        &self.boxes[(self.upper as usize).min(MAX_ARMOUR_BOXES - 1)]
    }

    /// Spotting check points: the upper box's top (S3: the turret; S7: a
    /// casemate), then the hull top centre, each `drop_mm` below the box
    /// top (the rules' `spot_drop_mm`). S13 review V3a: the hull point is
    /// on the hull body's top box ([`Geo::body_top`]: box 0 before S13, an
    /// S13 superstructure), not on the lower hull.
    pub fn spot_points(&self, drop_mm: u32) -> [FxVec3; 2] {
        let drop = Fx::from_milli(drop_mm as i32);
        let t = self.upper_box();
        let h = match self.body_top {
            0 => &self.hull,
            k => &self.boxes[(k as usize).min(MAX_ARMOUR_BOXES - 1)],
        };
        [
            t.center + t.axes.z * (t.half.z - drop),
            h.center + h.axes.z * (h.half.z - drop),
        ]
    }
}

/// The frames of a vehicle in pose `t`, `vs`.
pub fn frame_of(
    id: SimId,
    owner: PlayerId,
    t: &Transform,
    vs: &VehicleState,
    geo: &Geo,
) -> VehicleFrame {
    let hull_axes = Basis::hull(t.yaw, vs.pitch, vs.roll);
    let origin = t.pos;
    let pivot = origin + hull_axes.apply(geo.pivot);
    let turret_axes = hull_axes.turned(vs.turret_yaw);
    // The gun's axes: the turret's turned up by the gun's pitch about its
    // y axis (`gunnery::main_muzzle` points along the same x).
    let (sp, cp) = vs.gun_pitch.sin_cos();
    let gun_axes = Basis {
        x: turret_axes.x * cp + turret_axes.z * sp,
        y: turret_axes.y,
        z: turret_axes.z * cp - turret_axes.x * sp,
    };
    let trunnion = pivot + turret_axes.apply(geo.trunnion);
    let mut boxes = [BoxFrame::default(); MAX_ARMOUR_BOXES];
    for (b, &(frame, c, h)) in boxes.iter_mut().zip(&geo.boxes[..geo.n_boxes as usize]) {
        *b = match frame {
            Frame::Hull => BoxFrame {
                center: origin + hull_axes.apply(c),
                axes: hull_axes,
                half: h,
            },
            Frame::Turret => BoxFrame {
                center: pivot + turret_axes.apply(c),
                axes: turret_axes,
                half: h,
            },
        };
    }
    // S8a: occupied passenger slots (the man getting out over the side
    // stands `exit_raise` higher for his exit time).
    let mut rboxes = [BoxFrame::default(); MAX_PASSENGERS];
    let mut rider_slot = [0u8; MAX_PASSENGERS];
    let mut rider_box = [0u8; MAX_PASSENGERS];
    let mut n_riders = 0u8;
    let raised = crate::transport::exiting_over_side(vs);
    for (k, r) in vs.riders.iter().enumerate().take(geo.n_slots as usize) {
        if r.is_none() {
            continue;
        }
        let (mut c, h, b) = geo.slots[k];
        if raised == Some(k) {
            c.z += geo.exit_raise;
        }
        let n = n_riders as usize;
        rboxes[n] = BoxFrame {
            center: origin + hull_axes.apply(c),
            axes: hull_axes,
            half: h,
        };
        rider_slot[n] = k as u8;
        rider_box[n] = b;
        n_riders += 1;
    }
    VehicleFrame {
        id,
        owner,
        // S3c: an abandoned vehicle is an obstacle for everyone, as a wreck.
        wreck: vs.wreck_tick.is_some() || vs.abandoned.is_some(),
        type_idx: vs.type_idx,
        origin,
        yaw: t.yaw,
        hull: BoxFrame {
            center: origin + hull_axes.apply(geo.hull_center),
            axes: hull_axes,
            half: geo.hull_half,
        },
        pivot,
        turret: BoxFrame {
            center: pivot + turret_axes.apply(geo.turret_center),
            axes: turret_axes,
            half: geo.turret_half,
        },
        barrel: BoxFrame {
            center: trunnion + gun_axes.x * (geo.muzzle_x - geo.barrel_half.x),
            axes: gun_axes,
            half: geo.barrel_half,
        },
        boxes,
        n_boxes: geo.n_boxes,
        upper: geo.upper,
        body_top: geo.body_top,
        reach: geo.reach,
        shields: {
            let mut out = [BoxFrame::default(); MAX_SHIELDS];
            for (o, &(turn, c, h)) in out.iter_mut().zip(&geo.shields[..geo.n_shields as usize]) {
                *o = match turn {
                    Some((mg, pv)) => {
                        let yaw = vs.mgs.get(mg as usize).map_or(Fx::ZERO, |m| m.yaw);
                        let axes = hull_axes.turned(yaw);
                        BoxFrame {
                            center: origin + hull_axes.apply(pv) + axes.apply(c),
                            axes,
                            half: h,
                        }
                    }
                    None => BoxFrame {
                        center: origin + hull_axes.apply(c),
                        axes: hull_axes,
                        half: h,
                    },
                };
            }
            out
        },
        n_shields: geo.n_shields,
        riders: rboxes,
        rider_slot,
        rider_box,
        n_riders,
    }
}

/// Ground under the tracks: per track (0 left, 1 right) and sample (rear
/// to front), the surface height, the depth below the base surface, and
/// the position.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct Ground {
    pub h: [[Fx; TRACK_SAMPLES]; 2],
    pub depth: [[Fx; TRACK_SAMPLES]; 2],
    pub xy: [[FxVec2; TRACK_SAMPLES]; 2],
}

/// Samples the ground under both tracks of a hull at `xy` heading `yaw`
/// (10 height samples; the depth comes from the detail tier).
pub fn sample_ground(terrain: &Heightfield, xy: FxVec2, yaw: Fx, geo: &Geo) -> Ground {
    let f = yaw_dir(yaw);
    let l = f.perp();
    let mut g = Ground::default();
    for t in 0..2 {
        let y = if t == 0 { geo.track_y } else { -geo.track_y };
        for k in 0..TRACK_SAMPLES {
            let p = terrain.clamp(xy + f * geo.sample_x(k) + l * y);
            let h = terrain.height_at(p);
            g.xy[t][k] = p;
            g.h[t][k] = h;
            g.depth[t][k] = (terrain.base_height_at(p) - h).max(Fx::ZERO);
        }
    }
    g
}

/// The hull pose the ground gives: origin height, pitch and roll (clamped
/// to ±`vehicles.driving.max_tilt_deg`).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct GroundPose {
    pub z: Fx,
    pub pitch: Fx,
    pub roll: Fx,
}

pub fn ground_pose(g: &Ground, geo: &Geo) -> GroundPose {
    let mut slope = [Fx::ZERO; 2];
    let mut mid = [Fx::ZERO; 2];
    for t in 0..2 {
        let h = &g.h[t];
        // Supports: the higher sample of each pair; ties go to the outer.
        let (xr, hr) = if h[0] >= h[1] {
            (geo.sample_x(0), h[0])
        } else {
            (geo.sample_x(1), h[1])
        };
        let (xf, hf) = if h[4] >= h[3] {
            (geo.sample_x(4), h[4])
        } else {
            (geo.sample_x(3), h[3])
        };
        // xf − xr is at least half the hull length.
        slope[t] = (hf - hr) / (xf - xr);
        mid[t] = hr - slope[t] * xr;
    }
    let tilt = geo.max_tilt;
    let s = (slope[0] + slope[1]).div_int(2);
    GroundPose {
        z: (mid[0] + mid[1]).div_int(2),
        pitch: Fx::atan2(s, Fx::ONE).clamp(-tilt, tilt),
        roll: Fx::atan2(mid[0] - mid[1], geo.track_y.mul_int(2)).clamp(-tilt, tilt),
    }
}

/// Grade of a pitch in percent (|tan|·100).
pub(super) fn grade_pct(pitch: Fx) -> u32 {
    let (s, c) = pitch.sin_cos();
    if c <= Fx::ZERO {
        return u32::MAX;
    }
    (((s.abs() / c).raw() as i64 * 100) >> Fx::FRAC_BITS).clamp(0, u32::MAX as i64) as u32
}

/// Moves `cur` toward `target` by at most `step`.
pub(super) fn approach(cur: Fx, target: Fx, step: Fx) -> Fx {
    if target > cur {
        (cur + step).min(target)
    } else {
        (cur - step).max(target)
    }
}

/// Grid node index of the node nearest `p`.
#[inline]
pub fn node_at(terrain: &Heightfield, p: FxVec2) -> u32 {
    let (gx, gy) = terrain.nearest_grid(p);
    gy * terrain.dim() + gx
}
