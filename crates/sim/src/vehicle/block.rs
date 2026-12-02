//! Vehicles, block layer: where vehicles cannot go, footprints and obstacles.

use super::*;

// ---------------------------------------------------------- block layer --

/// Where vehicles cannot go (see the module docs). A bit per grid node,
/// dilated by one node. Derived; never saved.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BlockLayer {
    dim: u32,
    /// Ditch depth that blocks, in decimetres: the smallest `ditch_block`
    /// of the match's vehicle types (`u16::MAX`: none).
    pub(super) ditch_dm: u16,
    raw: Vec<bool>,
    /// Nodes of an AT ditch dug trench-deep (within 2 m of a line, `dug`
    /// at least `TRENCH_NAV_DM`): infantry path costs and cover (S3).
    ditch: Vec<bool>,
    blocked: Vec<bool>,
    /// Blocked dilated once more: the clearance band a hull turning on a
    /// node there could clip (paths avoid it, smoothing never enters it).
    margin: Vec<bool>,
    /// S10b-ai E3: the blocked nodes that only obstacle pieces block (box,
    /// bridge or one-node gap): a path may not start through them.
    piece: Vec<bool>,
    /// Node rectangles `[x0, y0, x1, y1]` (inclusive) to recompute.
    pending: Vec<[u32; 4]>,
    /// S8b: the wheeled layer: any ground dug `ditch_dm` deep blocks, on a
    /// ditch line or not, on the raw nodes only (S8b-16: no dilation, or a
    /// truck parked by a new trench would read as standing on blocked
    /// ground and a 10 m gap would be closed; the dilation is its margin).
    any_dug: bool,
}

/// S10b-ai E3: the half extents (along, across) of the box around an
/// obstacle piece whose grid nodes it blocks: its own, at least half a grid
/// step (so a row or line of pieces closes the grid whatever its offset),
/// no pad. Path layer and movement read the same nodes.
pub(crate) fn piece_half(f: &Footprint) -> (Fx, Fx) {
    let min = Fx::from_int(SPACING_M).div_int(2);
    (f.half_x.max(min), f.half_y.max(min))
}

/// S10b-ai E3: two obstacle pieces whose centres are at most this far apart
/// (m) close the ground between them for vehicles (a band half a grid step
/// either side of the line between the centres): one piece gone from a 4 m
/// row (8 m) stays closed, two gone (12 m) open, on a curve too.
pub(crate) const PIECE_BRIDGE_M: i32 = 10;

/// The bridges of [`PIECE_BRIDGE_M`] between `pieces` (centre pairs).
pub(crate) fn piece_bridges(pieces: &[Footprint]) -> Vec<(FxVec2, FxVec2)> {
    let lim = FxVec2::from_int(PIECE_BRIDGE_M, 0).length_sq_raw();
    let mut out = Vec::new();
    for (i, a) in pieces.iter().enumerate() {
        for b in &pieces[i + 1..] {
            if (b.center - a.center).length_sq_raw() <= lim {
                out.push((a.center, b.center));
            }
        }
    }
    out
}

/// Whether `p` lies in a piece's [`piece_half`] box or within half a grid
/// step of a bridge (the nodes the vehicle layers block for pieces).
pub(crate) fn piece_blocks(pieces: &[Footprint], bridges: &[(FxVec2, FxVec2)], p: FxVec2) -> bool {
    let half = Fx::from_int(SPACING_M).div_int(2);
    pieces.iter().any(|w| {
        let (hx, hy) = piece_half(w);
        let d = p - w.center;
        d.dot(w.fwd).abs() <= hx && d.det(w.fwd).abs() <= hy
    }) || bridges.iter().any(|&(a, b)| {
        let ab = b - a;
        let len = ab.length();
        if len == Fx::ZERO {
            return false;
        }
        let u = ab.normalize_or_zero();
        let d = p - a;
        let along = d.dot(u);
        along >= Fx::ZERO && along <= len && d.det(u).abs() <= half
    })
}

/// A wreck's (or S10b obstacle piece's) footprint for the block layer.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct Footprint {
    pub center: FxVec2,
    pub fwd: FxVec2,
    pub half_x: Fx,
    pub half_y: Fx,
}

impl BlockLayer {
    pub fn new(dim: u32, ditch_dm: u16) -> BlockLayer {
        let n = (dim * dim) as usize;
        BlockLayer {
            dim,
            ditch_dm,
            raw: vec![false; n],
            ditch: vec![false; n],
            blocked: vec![false; n],
            margin: vec![false; n],
            piece: vec![false; n],
            pending: Vec::new(),
            any_dug: false,
        }
    }

    /// S8b: the wheeled layer (see `any_dug`).
    pub fn new_wheeled(dim: u32, dug_dm: u16) -> BlockLayer {
        BlockLayer {
            any_dug: true,
            ..BlockLayer::new(dim, dug_dm)
        }
    }

    /// `v`'s blocking depth, in decimetres.
    fn dm_of(v: &VehicleSetup) -> u16 {
        let raw = Fx::from(v.mobility.ditch_block).raw() as i64;
        ((raw * 10 + (1 << (Fx::FRAC_BITS - 1))) >> Fx::FRAC_BITS).clamp(0, 255) as u16
    }

    /// The setup's ditch depth that blocks, in decimetres. S8b: not the
    /// wheeled defs' (10 dm would make every AT ditch dug 1 m a wall for
    /// tanks); they have their own layer.
    pub fn ditch_dm_of(setup: &MatchSetup) -> u16 {
        setup
            .vehicles
            .iter()
            .filter(|v| !matches!(v.mobility.kind, MobilityKind::Wheeled | MobilityKind::Towed))
            .map(Self::dm_of)
            .min()
            .unwrap_or(u16::MAX)
    }

    /// S8b: the shallowest dug ground that blocks a wheeled def, in
    /// decimetres (`None`: the setup has no wheeled vehicle).
    pub fn wheeled_dm_of(setup: &MatchSetup) -> Option<u16> {
        setup
            .vehicles
            .iter()
            .filter(|v| v.mobility.kind == MobilityKind::Wheeled)
            .map(Self::dm_of)
            .min()
    }

    #[inline]
    pub fn is_blocked(&self, node: u32) -> bool {
        self.blocked.get(node as usize).copied().unwrap_or(false)
    }

    /// S10b-ai E3: whether `node` is blocked by obstacle pieces only.
    pub fn is_piece(&self, node: u32) -> bool {
        self.piece.get(node as usize).copied().unwrap_or(false)
    }

    /// Whether `node` lies in an AT ditch (infantry: dear, no trench
    /// discount, no cover spot).
    #[inline]
    pub fn is_ditch(&self, node: u32) -> bool {
        self.ditch.get(node as usize).copied().unwrap_or(false)
    }

    /// Whether `node` is blocked or next to a blocked node.
    #[inline]
    pub fn is_margin(&self, node: u32) -> bool {
        self.margin.get(node as usize).copied().unwrap_or(false)
    }

    /// Whether the node nearest `p` is blocked.
    #[inline]
    pub fn blocked_at(&self, terrain: &Heightfield, p: FxVec2) -> bool {
        self.is_blocked(node_at(terrain, p))
    }

    /// Number of blocked nodes (tests and reports).
    pub fn blocked_count(&self) -> usize {
        self.blocked.iter().filter(|b| **b).count()
    }

    /// Whether the straight segment `a → b`, sampled every 2 m, touches a
    /// blocked node.
    pub fn segment_blocked(&self, terrain: &Heightfield, a: FxVec2, b: FxVec2) -> bool {
        segment_any(terrain, a, b, |n| self.is_blocked(n))
    }

    /// Whether the segment touches the clearance band (path smoothing).
    pub fn segment_in_margin(&self, terrain: &Heightfield, a: FxVec2, b: FxVec2) -> bool {
        segment_any(terrain, a, b, |n| self.is_margin(n))
    }

    /// S10c-ai C5: a copy of this layer with the nodes nearest `pts`
    /// blocked as obstacle pieces, and their margin band: the own route's
    /// search with a belt that does not stand yet. The copy is read only
    /// (no `update`).
    pub(crate) fn with_pieces_at(&self, terrain: &Heightfield, pts: &[FxVec2]) -> BlockLayer {
        let mut b = self.clone();
        let dim = b.dim;
        let max = dim.saturating_sub(1);
        if dim == 0 || b.blocked.len() != (dim * dim) as usize {
            return b;
        }
        for &p in pts {
            let k = node_at(terrain, p).min(dim * dim - 1);
            b.blocked[k as usize] = true;
            b.piece[k as usize] = true;
            let (gx, gy) = (k % dim, k / dim);
            for ny in gy.saturating_sub(1)..=(gy + 1).min(max) {
                for nx in gx.saturating_sub(1)..=(gx + 1).min(max) {
                    b.margin[(ny * dim + nx) as usize] = true;
                }
            }
        }
        b
    }

    /// Marks the nodes around the world rectangle `lo..hi` for recompute.
    pub(crate) fn mark_rect(&mut self, lo: FxVec2, hi: FxVec2) {
        if self.dim == 0 {
            return;
        }
        let max = self.dim as i32 - 1;
        let node = |v: Fx, up: bool| -> u32 {
            let n = v.raw() as i64 / ((SPACING_M as i64) << Fx::FRAC_BITS);
            let n = if up { n + 2 } else { n - 1 };
            n.clamp(0, max as i64) as u32
        };
        self.pending.push([
            node(lo.x, false),
            node(lo.y, false),
            node(hi.x, true),
            node(hi.y, true),
        ]);
    }

    /// Marks the nodes of changed terrain detail tiles (16 m) for recompute.
    pub(crate) fn mark_tiles(&mut self, tiles: &[(u16, u16)]) {
        if self.dim == 0 {
            return;
        }
        let per = (crate::terrain::TILE_M / SPACING_M) as u32;
        let max = self.dim - 1;
        for &(x, y) in tiles {
            let (x, y) = (x as u32 * per, y as u32 * per);
            self.pending.push([
                x.saturating_sub(1),
                y.saturating_sub(1),
                (x + per + 1).min(max),
                (y + per + 1).min(max),
            ]);
        }
    }

    pub(crate) fn mark_all(&mut self) {
        if self.dim > 0 {
            self.pending.push([0, 0, self.dim - 1, self.dim - 1]);
        }
    }

    /// Recomputes the marked rectangles from the terrain, the AT-ditch
    /// lines, the wreck footprints and the S10b obstacle pieces.
    /// `path` gives the ditch reach and wreck pad (`[vehicles.path]`).
    /// S10b-ai E3: a piece blocks the nodes within [`piece_half`] of it
    /// directly, without the wreck pad or the dilation, so a tank fits a
    /// gap of two pieces in a 4 m row (12 m between standing centres).
    pub(crate) fn update(
        &mut self,
        terrain: &Heightfield,
        ditches: &[Vec<FxVec2>],
        wrecks: &[Footprint],
        pieces: &[Footprint],
        path: &VehiclePathTuning,
    ) {
        if self.pending.is_empty() {
            return;
        }
        let pending = std::mem::take(&mut self.pending);
        let dim = self.dim;
        let reach_sq = FxVec2::from_int(path.ditch_reach_m as i32, 0).length_sq_raw();
        let pad = Fx::from_int(path.wreck_pad_m as i32);
        for r in &pending {
            for gy in r[1]..=r[3] {
                for gx in r[0]..=r[2] {
                    let p = FxVec2::from_int(gx as i32 * SPACING_M, gy as i32 * SPACING_M);
                    let dug = terrain.dug_dm(gx, gy);
                    let near = !self.any_dug
                        && (dug >= TRENCH_NAV_DM || dug as u16 >= self.ditch_dm)
                        && ditches.iter().any(|l| near_line(l, p, reach_sq));
                    self.ditch[(gy * dim + gx) as usize] = near && dug >= TRENCH_NAV_DM;
                    let ditch = if self.any_dug {
                        dug as u16 >= self.ditch_dm
                    } else {
                        near && dug as u16 >= self.ditch_dm
                    };
                    let wreck = !ditch
                        && wrecks.iter().any(|w| {
                            let d = p - w.center;
                            d.dot(w.fwd).abs() <= w.half_x + pad
                                && d.det(w.fwd).abs() <= w.half_y + pad
                        });
                    self.raw[(gy * dim + gx) as usize] = ditch || wreck;
                }
            }
        }
        let max = dim - 1;
        let bridges = piece_bridges(pieces);
        let piece_at = |gx: u32, gy: u32| {
            let p = FxVec2::from_int(gx as i32 * SPACING_M, gy as i32 * SPACING_M);
            piece_blocks(pieces, &bridges, p)
        };
        // S10b-ai E3: a free node between two piece nodes on a straight or
        // diagonal grid line (a one-node gap) is blocked
        // too: a tank needs two free node columns to drive a gap.
        let pinched = |gx: u32, gy: u32| {
            let (x, y) = (gx as i32, gy as i32);
            let on = |nx: i32, ny: i32| {
                nx >= 0 && ny >= 0 && nx <= max as i32 && ny <= max as i32 && {
                    piece_at(nx as u32, ny as u32)
                }
            };
            [(1, 0), (0, 1), (1, 1), (1, -1)]
                .iter()
                .any(|&(dx, dy)| on(x + dx, y + dy) && on(x - dx, y - dy))
        };
        // Two dilations: raw → blocked (rect + 1) → margin (rect + 2).
        let dilate = |from: &[bool], gx: u32, gy: u32| {
            (gy.saturating_sub(1)..=(gy + 1).min(max)).any(|ny| {
                (gx.saturating_sub(1)..=(gx + 1).min(max)).any(|nx| from[(ny * dim + nx) as usize])
            })
        };
        for (grow, pass) in [(1u32, 0), (2, 1)] {
            for r in &pending {
                for gy in r[1].saturating_sub(grow)..=(r[3] + grow).min(max) {
                    for gx in r[0].saturating_sub(grow)..=(r[2] + grow).min(max) {
                        let k = (gy * dim + gx) as usize;
                        if pass == 0 {
                            // S8b: a car is far narrower than a grid cell,
                            // so the wheeled layer blocks the raw nodes
                            // only; the dilation is its margin (a 10 m gap
                            // in a trench stays a way through).
                            let other = if self.any_dug {
                                self.raw[k]
                            } else {
                                dilate(&self.raw, gx, gy)
                            };
                            let piece = !other
                                && !pieces.is_empty()
                                && (piece_at(gx, gy) || pinched(gx, gy));
                            self.blocked[k] = other || piece;
                            self.piece[k] = piece;
                        } else {
                            self.margin[k] = dilate(&self.blocked, gx, gy);
                        }
                    }
                }
            }
        }
    }
}

/// Whether any 2 m sample of the segment `a → b` (ends included) has a
/// nearest grid node passing `hit`.
fn segment_any(terrain: &Heightfield, a: FxVec2, b: FxVec2, hit: impl Fn(u32) -> bool) -> bool {
    let d = b - a;
    let steps = (d.length().raw() >> (Fx::FRAC_BITS + 1)).max(1);
    (0..=steps).any(|k| {
        let p = a + FxVec2::new(d.x.mul_int(k).div_int(steps), d.y.mul_int(k).div_int(steps));
        hit(node_at(terrain, p))
    })
}

/// Whether `p` is within `reach_sq` (raw Q32.32 squared metres) of the
/// polyline `line`.
pub(super) fn near_line(line: &[FxVec2], p: FxVec2, reach_sq: u64) -> bool {
    line.windows(2).any(|w| {
        let (a, b) = (w[0], w[1]);
        let ab = b - a;
        let ap = p - a;
        let len_sq = ab.length_sq_raw() as i128;
        let t = ap.dot_raw(ab) as i128;
        let closest = if len_sq == 0 || t <= 0 {
            a
        } else if t >= len_sq {
            b
        } else {
            // a + ab · t / len², per axis in i128.
            let f = |o: Fx, d: Fx| {
                Fx::from_raw((o.raw() as i128 + d.raw() as i128 * t / len_sq) as i32)
            };
            FxVec2::new(f(a.x, ab.x), f(a.y, ab.y))
        };
        (p - closest).length_sq_raw() <= reach_sq
    })
}

// -------------------------------------------------------------- derived --

/// Derived vehicle data (see the module docs). Not saved and not part of
/// match-state equality.
#[derive(Clone, Debug, Default)]
pub struct VehicleDerived {
    /// Vehicles and wrecks at their hull origins.
    pub index: SpatialHash,
    /// Frames of every vehicle and wreck, ascending id.
    pub frames: Vec<VehicleFrame>,
    /// Per vehicle type.
    pub geo: Vec<Geo>,
    /// The largest [`Geo::reach`]: index queries pad by it.
    pub max_reach: Fx,
    pub block: BlockLayer,
    /// S8b: where wheeled vehicles cannot go (`None`: no wheeled def in the
    /// setup, nothing to keep up to date).
    pub wheel_block: Option<BlockLayer>,
    /// S10b R16: the `blocks_vehicles` piece footprints the layers were
    /// last updated with (ascending piece id). `update_block` compares the
    /// standing pieces with it and marks the changed ones
    /// (`mark_piece_block`), so every way a piece comes or goes is seen.
    pub(crate) piece_feet: Vec<(u32, Footprint)>,
}

impl PartialEq for VehicleDerived {
    /// Derived data is rebuilt from the state; it never decides equality.
    fn eq(&self, _: &VehicleDerived) -> bool {
        true
    }
}
impl Eq for VehicleDerived {}

impl VehicleDerived {
    /// Empty derived data sized for `setup` (call `rebuild` before use).
    pub fn new(setup: &MatchSetup, grid_dim: u32) -> VehicleDerived {
        let drv = &setup.rules.vehicles.driving;
        let geo: Vec<Geo> = setup.vehicles.iter().map(|v| Geo::of(v, drv)).collect();
        let max_reach = geo.iter().map(|g| g.reach).max().unwrap_or(Fx::ZERO);
        VehicleDerived {
            index: SpatialHash::new(setup.map.size_m),
            frames: Vec::new(),
            geo,
            max_reach,
            block: BlockLayer::new(grid_dim, BlockLayer::ditch_dm_of(setup)),
            wheel_block: BlockLayer::wheeled_dm_of(setup)
                .map(|dm| BlockLayer::new_wheeled(grid_dim, dm)),
            piece_feet: Vec::new(),
        }
    }

    /// S8b: the block layer vehicle type `v` obeys.
    #[inline]
    pub fn block_of(&self, v: &VehicleSetup) -> &BlockLayer {
        match &self.wheel_block {
            Some(w) if matches!(v.mobility.kind, MobilityKind::Wheeled | MobilityKind::Towed) => w,
            _ => &self.block,
        }
    }

    /// The frame of vehicle or wreck `id`, if indexed.
    pub fn frame(&self, id: SimId) -> Option<&VehicleFrame> {
        self.frames
            .binary_search_by_key(&id, |f| f.id)
            .ok()
            .map(|k| &self.frames[k])
    }
}

/// Avoidance obstacles for the soldiers' ORCA (Movement stage): read only.
#[derive(Copy, Clone)]
pub(crate) struct Obstacles<'a> {
    pub derived: &'a VehicleDerived,
    pub velocity: &'a [Velocity],
    /// A man this close to a circle's rim, heading into it, slides round
    /// it (the rules' `movement.formation.slide_gap_mm`).
    pub slide_gap: Fx,
}

impl Obstacles<'_> {
    /// Up to [`MAX_VEHICLE_CIRCLES`] vehicle circles nearest `pos` within
    /// `dist` of their rim: `(centre, radius, velocity)`, nearest first
    /// (ties by id, then circle).
    pub fn near(
        &self,
        pos: FxVec2,
        dist: Fx,
        out: &mut [(FxVec2, Fx, FxVec2); MAX_VEHICLE_CIRCLES],
    ) -> usize {
        let d = self.derived;
        let mut best: [(u64, SimId, u8); MAX_VEHICLE_CIRCLES] =
            [(u64::MAX, SimId(u32::MAX), 0); MAX_VEHICLE_CIRCLES];
        let mut n = 0usize;
        d.index.for_each_near(pos, dist + d.max_reach, |id| {
            let Some(f) = d.frame(id) else { return };
            let Some(geo) = d.geo.get(f.type_idx as usize) else {
                return;
            };
            let (cs, r) = f.circles(geo);
            let reach = (dist + r).raw() as u64;
            for (k, c) in cs.iter().enumerate() {
                let dsq = (*c - pos).length_sq_raw();
                if dsq >= reach * reach {
                    continue;
                }
                let key = (dsq, id, k as u8);
                if n < MAX_VEHICLE_CIRCLES {
                    best[n] = key;
                    n += 1;
                } else if key < best[MAX_VEHICLE_CIRCLES - 1] {
                    best[MAX_VEHICLE_CIRCLES - 1] = key;
                } else {
                    continue;
                }
                let mut j = n - 1;
                while j > 0 && best[j] < best[j - 1] {
                    best.swap(j, j - 1);
                    j -= 1;
                }
            }
        });
        for (o, &(_, id, k)) in out.iter_mut().zip(&best[..n]) {
            let f = d.frame(id).expect("indexed");
            let (cs, r) = f.circles(&d.geo[f.type_idx as usize]);
            *o = (cs[k as usize], r, self.velocity[id.index()].lin);
        }
        n
    }
}
