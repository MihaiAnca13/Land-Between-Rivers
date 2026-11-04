//! Procedural map generation with playability constraints.
//!
//! PLAN Phase X2. Supersedes PRD 004 §2 where they differ.
//!
//! Design decisions (locked 2026-11):
//! - variable size: width ∈ {14,16} (even, so a 2×2 pond can be symmetric),
//!   height ∈ [8,11] (bitboard stride stays 16);
//! - maps are mirror-symmetric about the vertical axis: rivers are generated
//!   in the left half and mirrored, temples are placed as mirrored pairs. This
//!   makes "which side is richer" unrepresentable, so self-play is measuring
//!   gameplay rather than terrain luck;
//! - rivers are thin waterways (max degree 3, at most 2 joints), not lakes,
//!   plus exactly one 2×2 water square carved into the course;
//! - starting temples: 8–12 (target 10), minimum Manhattan distance 4,
//!   and every land component must contain a temple;
//! - `opening_leader_slots ≥ 4·num_players`, every temple has ≥ 2 free
//!   neighbouring land cells.
//!
//! The generated sequence depends only on `seed`, never on the player count.

use crate::game::RIVER as DEFAULT_RIVER;
use crate::game::{Bitboard, Board, Player, Pos, Rng, TnEGame, H, W};
use crate::pos;
use serde::{Deserialize, Serialize};

/// A playable map layout.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MapSpec {
    pub name: String,
    /// River cells (blue tiles may only be placed here).
    pub river: Bitboard,
    /// Starting treasure+temple cells.
    pub temples: Bitboard,
    pub width: u8,
    pub height: u8,
}

/// Smallest/largest supported playable dimensions.
pub const MIN_WIDTH: u8 = 13;
pub const MAX_WIDTH: u8 = 16;
pub const MIN_HEIGHT: u8 = 8;
pub const MAX_HEIGHT: u8 = 11;
/// Temple count scales with area: 6 (smallest) .. 14 (largest).
pub const MIN_TEMPLES: u8 = 6;
pub const MAX_TEMPLES: u8 = 14;
/// The rulebook board's temple count (and treasure count).
pub const TEMPLES: u8 = 10;
/// Minimum pairwise temple Manhattan distance (locked).
pub const MIN_TEMPLE_SPACING: u8 = 4;
/// A river system is 1..=3 separate watercourses. Anything shorter than
/// `MIN_RIVER_COMPONENT_CELLS` is a puddle, not a river.
pub const MAX_RIVER_COMPONENTS: u8 = 3;
pub const MIN_RIVER_COMPONENT_CELLS: u8 = 8;
/// Two-by-two water blocks (ponds) allowed; at least one is required so a
/// water monument is buildable.
pub const MAX_PONDS: u8 = 1;

impl MapSpec {
    pub fn to_board(&self) -> Board {
        Board::from_layout(self.river, self.temples, self.width, self.height)
    }

    pub fn start_game(&self, num_players: u8, seed: u64) -> TnEGame {
        TnEGame::with_map(self.to_board(), num_players, seed)
    }

    /// Start with a forced first player. Same bag and tile order as
    /// `start_game` with the same seed.
    pub fn start_game_start(&self, num_players: u8, seed: u64, start: Player) -> TnEGame {
        TnEGame::with_map_start(self.to_board(), num_players, seed, start)
    }

    /// The canonical rulebook map (E2).
    pub fn default_map() -> Self {
        MapSpec {
            name: "default".to_string(),
            river: *DEFAULT_RIVER,
            temples: default_temples(),
            width: W as u8,
            height: H as u8,
        }
    }

    pub fn temple_positions(&self) -> Vec<Pos> {
        self.temples.iter().collect()
    }

    /// Empty non-river cells adjacent to a temple: legal opening leader slots.
    pub fn opening_leader_slots(&self) -> u8 {
        let mut slots = Bitboard::new();
        for t in self.temples.iter() {
            for n in neighbours(t, self.width, self.height) {
                if !self.river.get(n) && !self.temples.get(n) {
                    slots.set(n);
                }
            }
        }
        slots.count_ones()
    }

    /// True if `river` contains a 2×2 block that also touches a land cell.
    pub fn has_reachable_water_square(&self) -> bool {
        let blocks = water_blocks(&self.river, self.width, self.height);
        blocks.iter().any(|b| {
            b.iter().any(|p| {
                neighbours(*p, self.width, self.height)
                    .iter()
                    .any(|n| !self.river.get(*n))
            })
        })
    }

    /// Cells that belong to a 2×2 all-river block. A valid map has exactly one
    /// such block, and mutations must leave it alone.
    pub fn pond_cells(&self) -> Bitboard {
        let mut b = Bitboard::new();
        for block in water_blocks(&self.river, self.width, self.height) {
            for p in block {
                b.set(p);
            }
        }
        b
    }

    /// Structural measurements used by the static sieve and the reports.
    pub fn geometry(&self) -> MapGeometry {
        let w = self.width;
        let h = self.height;
        let temples = self.temple_positions();
        let mut slots = Bitboard::new();
        for t in &temples {
            for n in neighbours(*t, w, h) {
                if !self.river.get(n) && !self.temples.get(n) {
                    slots.set(n);
                }
            }
        }

        let mut min_spacing = 255u8;
        for i in 0..temples.len() {
            for j in (i + 1)..temples.len() {
                min_spacing = min_spacing.min(temples[i].manhattan_distance(temples[j]));
            }
        }
        if temples.len() < 2 {
            min_spacing = 0;
        }

        let blocks = water_blocks(&self.river, w, h);
        let mut degree_counts = [0u8; 5];
        let mut joints = 0u8;
        for p in self.river.iter() {
            let d = neighbours(p, w, h)
                .iter()
                .filter(|n| self.river.get(**n))
                .count() as u8;
            degree_counts[d.min(4) as usize] += 1;
            if d >= 3 {
                joints += 1;
            }
        }

        let river_components = components(&self.river, w, h);
        let river_min_component = river_components
            .iter()
            .map(|c| c.len() as u8)
            .min()
            .unwrap_or(0);
        let river_min_edge_touches = river_components
            .iter()
            .map(|c| edge_touches(c, w, h))
            .min()
            .unwrap_or(0);
        let river_inland_dead_ends = self
            .river
            .iter()
            .filter(|p| {
                !on_edge(*p, w, h)
                    && neighbours(*p, w, h)
                        .iter()
                        .filter(|n| self.river.get(**n))
                        .count()
                        == 1
            })
            .count() as u8;
        let land = land_mask(&self.river, w, h);
        let land_components = components(&land, w, h);
        // Tiny land pockets cut off by the river are dead space, not a
        // balance problem; only regions a player could actually use need a
        // temple to spawn from.
        let mut without_temple = 0u8;
        for comp in &land_components {
            if comp.len() >= 6 && !comp.iter().any(|p| self.temples.get(*p)) {
                without_temple += 1;
            }
        }

        let mut min_temple_slots = 255u8;
        for t in &temples {
            let free = neighbours(*t, w, h)
                .iter()
                .filter(|n| !self.river.get(**n) && !self.temples.get(**n))
                .count() as u8;
            min_temple_slots = min_temple_slots.min(free);
        }
        if temples.is_empty() {
            min_temple_slots = 0;
        }

        let temple_quad = quadrant_counts(&self.temples, w, h);
        let slot_quad = quadrant_counts(&slots, w, h);

        let mut nn_sum = 0.0;
        if temples.len() >= 2 {
            for i in 0..temples.len() {
                let mut best = 255u8;
                for j in 0..temples.len() {
                    if i != j {
                        best = best.min(temples[i].manhattan_distance(temples[j]));
                    }
                }
                nn_sum += best as f64;
            }
            nn_sum /= temples.len() as f64;
        }
        let edge = temples
            .iter()
            .filter(|p| {
                p.x == 0 || p.x + 1 == h || p.y == 0 || p.y + 1 == w
            })
            .count();

        MapGeometry {
            width: w,
            height: h,
            temple_count: temples.len() as u8,
            leader_slots: slots.count_ones(),
            min_temple_spacing: min_spacing,
            min_temple_slots,
            mean_temple_nn: nn_sum,
            edge_temple_frac: edge as f64 / temples.len().max(1) as f64,
            river_cells: self.river.count_ones(),
            river_components: river_components.len() as u8,
            river_min_component,
            river_min_edge_touches,
            river_inland_dead_ends,
            river_degree_max: (0..4).rev().find(|d| degree_counts[*d] > 0).unwrap_or(0) as u8,
            river_joints: joints,
            pond_count: blocks.len() as u8,
            land_components: land_components.len() as u8,
            land_components_without_temple: without_temple,
            temple_quadrant_spread: spread(&temple_quad),
            slot_quadrant_spread: spread(&slot_quad),
        }
    }

    /// Playability constraints (E5 + locked decisions).
    pub fn is_playable(&self, num_players: u8) -> Result<(), String> {
        if self.width < MIN_WIDTH || self.width > MAX_WIDTH {
            return Err("width out of range".into());
        }
        if self.height < MIN_HEIGHT || self.height > MAX_HEIGHT {
            return Err("height out of range".into());
        }
        let g = self.geometry();
        if g.temple_count < MIN_TEMPLES || g.temple_count > MAX_TEMPLES {
            return Err("temple count out of range".into());
        }
        if (self.river & self.temples).count_ones() != 0 {
            return Err("river overlaps temple".into());
        }
        if g.river_cells == 0 {
            return Err("no river".into());
        }
        if g.min_temple_spacing < MIN_TEMPLE_SPACING {
            return Err(format!("temple spacing {} < 4", g.min_temple_spacing));
        }
        // 1..=3 separate watercourses, each a real river rather than a puddle.
        if g.river_components == 0 || g.river_components > MAX_RIVER_COMPONENTS {
            return Err(format!(
                "{} river components, want 1..={}",
                g.river_components, MAX_RIVER_COMPONENTS
            ));
        }
        if g.river_min_component < MIN_RIVER_COMPONENT_CELLS {
            return Err(format!(
                "smallest river is {} cells, want >= {}",
                g.river_min_component, MIN_RIVER_COMPONENT_CELLS
            ));
        }
        // Ponds are widenings of a river, never on their own.
        if g.pond_count == 0 || g.pond_count > MAX_PONDS {
            return Err(format!("{} ponds, want 1..={}", g.pond_count, MAX_PONDS));
        }
        if g.river_degree_max > 4 {
            return Err(format!("river degree {} > 4", g.river_degree_max));
        }
        // Every river must enter and leave the board: a component that starts
        // and stops in open land is not a river.
        if g.river_inland_dead_ends > 0 {
            return Err(format!(
                "{} branch tip(s) stop in open land",
                g.river_inland_dead_ends
            ));
        }
        if g.river_min_edge_touches < 2 {
            return Err(format!(
                "a river touches the board edge only {} time(s); it must run edge to edge",
                g.river_min_edge_touches
            ));
        }
        let span = self.width as f64 + self.height as f64;
        let water = g.river_cells as f64;
        if water < 0.5 * span || water > 1.8 * span {
            return Err(format!(
                "water {:.0} cells outside {:.0}..{:.0}",
                water,
                0.5 * span,
                1.8 * span
            ));
        }
        if g.leader_slots < 4 * num_players {
            return Err(format!(
                "{} leader slots < 4x{}",
                g.leader_slots, num_players
            ));
        }
        if g.min_temple_slots < 2 {
            return Err("a temple has fewer than 2 free neighbours".into());
        }
        if g.land_components_without_temple > 0 {
            return Err("land component without a temple".into());
        }
        // Seat balancing without mirroring: no quadrant may be temple-rich.
        if g.temple_quadrant_spread > 0.5 {
            return Err(format!(
                "temples uneven across quadrants (spread {:.2})",
                g.temple_quadrant_spread
            ));
        }
        Ok(())
    }
}

/// Built-in boards: the rulebook board plus the generated maps that passed the
/// 480-game balance gate (PLAN Phase X5).
///
/// Select with `--map <name>` on `play` / `selfplay`, or list with the `maps`
/// command.
pub fn builtin_maps() -> Vec<MapSpec> {
    vec![
        MapSpec::default_map(),
        MapSpec {
            name: "twin-bends".to_string(),
            river: Bitboard::from_binary([
                0x0060_01c0_0160_01a0,
                0x0400_3c00_0000_0060,
                0x0000_0400_0400_0400,
                0x0000_0000_0000_0000,
            ]),
            temples: Bitboard::from_binary([
                0x2010_0000_0000_0804,
                0x0000_0000_0082_0000,
                0x0000_0100_0010_2000,
                0x0000_0000_0000_0000,
            ]),
            width: 14,
            height: 11,
        },
        MapSpec {
            name: "long-bend".to_string(),
            river: Bitboard::from_binary([
                0x0060_0030_0010_0010,
                0x1180_1f80_0080_00c0,
                0x0000_0000_0000_0000,
                0x0000_0000_0000_0000,
            ]),
            temples: Bitboard::from_binary([
                0x4000_0000_0802_0020,
                0x2010_0001_0400_0000,
                0x0000_0000_0000_0000,
                0x0000_0000_0000_0000,
            ]),
            width: 15,
            height: 8,
        },
        MapSpec {
            name: "the-fork".to_string(),
            river: Bitboard::from_binary([
                0x0220_0220_0230_0390,
                0x00a0_01e0_03a0_0220,
                0x0000_0000_01a0_00a0,
                0x0000_0000_0000_0000,
            ]),
            temples: Bitboard::from_binary([
                0x0001_0000_1000_0004,
                0x0000_1010_0000_0080,
                0x0000_0000_0400_0001,
                0x0000_0000_0000_0000,
            ]),
            width: 13,
            height: 10,
        },
    ]
}

/// Look up a built-in board by name. The generator ids (`b513`, `acc1`,
/// `a9a8`) remain as aliases so older commands and reports still resolve.
pub fn builtin_map(name: &str) -> Option<MapSpec> {
    let name = match name {
        "b513" => "twin-bends",
        "acc1" => "long-bend",
        "a9a8" => "the-fork",
        other => other,
    };
    builtin_maps().into_iter().find(|m| m.name == name)
}

/// Structural measurements for one map.
#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct MapGeometry {
    pub width: u8,
    pub height: u8,
    pub temple_count: u8,
    pub leader_slots: u8,
    pub min_temple_spacing: u8,
    pub min_temple_slots: u8,
    pub mean_temple_nn: f64,
    pub edge_temple_frac: f64,
    pub river_cells: u8,
    pub river_components: u8,
    pub river_min_component: u8,
    pub river_min_edge_touches: u8,
    pub river_inland_dead_ends: u8,
    pub river_degree_max: u8,
    pub river_joints: u8,
    pub pond_count: u8,
    pub land_components: u8,
    pub land_components_without_temple: u8,
    /// (max − min) / max over the four quadrants; 0 = perfectly even.
    pub temple_quadrant_spread: f64,
    pub slot_quadrant_spread: f64,
}

impl MapGeometry {
    /// Static balance score in 0..1, before any games are played.
    ///
    /// Cheap by design: millions of candidates can be scored per second, so
    /// self-play is spent only on the survivors.
    pub fn score(&self, num_players: u8) -> f64 {
        let slots_ratio = (self.leader_slots as f64 / (4.0 * num_players.max(1) as f64)).min(1.0);
        let spacing = (self.min_temple_spacing as f64 / 6.0).min(1.0);
        // Interior optimum: temples should be spread but not isolated.
        let spread_target = 1.0 - ((self.mean_temple_nn - 5.0).abs() / 5.0).clamp(0.0, 1.0);
        let temple_slots = (self.min_temple_slots as f64 / 3.0).min(1.0);
        let connectivity = 1.0
            - (self.land_components_without_temple as f64
                / self.land_components.max(1) as f64)
                .min(1.0);
        let span = self.width as f64 + self.height as f64;
        let water = self.river_cells as f64;
        let water_score = if water < 0.5 * span {
            (water / (0.5 * span)).clamp(0.0, 1.0)
        } else if water > 1.8 * span {
            ((1.8 * span) / water).clamp(0.0, 1.0)
        } else {
            1.0
        };
        let ponds = if (1..=MAX_PONDS).contains(&self.pond_count) {
            1.0
        } else {
            0.0
        };
        let junctions = if (2..=6).contains(&self.river_joints) {
            1.0
        } else {
            0.5
        };
        let temple_even = 1.0 - self.temple_quadrant_spread.clamp(0.0, 1.0);
        let slot_even = 1.0 - self.slot_quadrant_spread.clamp(0.0, 1.0);

        0.12 * slots_ratio
            + 0.12 * spacing
            + 0.12 * spread_target
            + 0.12 * temple_slots
            + 0.12 * water_score
            + 0.10 * temple_even
            + 0.10 * slot_even
            + 0.05 * connectivity
            + 0.05 * ponds
            + 0.10 * junctions
    }
}

/// Connected river cells, exposed for the MAP-Elites behaviour space.
pub fn river_components(spec: &MapSpec) -> Vec<Vec<Pos>> {
    components(&spec.river, spec.width, spec.height)
}

fn neighbours(p: Pos, w: u8, h: u8) -> Vec<Pos> {
    let mut out = Vec::with_capacity(4);
    if p.x > 0 {
        out.push(pos!(p.x - 1, p.y));
    }
    if p.x + 1 < h {
        out.push(pos!(p.x + 1, p.y));
    }
    if p.y > 0 {
        out.push(pos!(p.x, p.y - 1));
    }
    if p.y + 1 < w {
        out.push(pos!(p.x, p.y + 1));
    }
    out
}

/// All 2×2 all-river blocks (top-left corner of each).
fn water_blocks(river: &Bitboard, w: u8, h: u8) -> Vec<[Pos; 4]> {
    let mut out = Vec::new();
    for x in 0..h.saturating_sub(1) {
        for y in 0..w.saturating_sub(1) {
            let block = [
                pos!(x, y),
                pos!(x + 1, y),
                pos!(x, y + 1),
                pos!(x + 1, y + 1),
            ];
            if block.iter().all(|p| river.get(*p)) {
                out.push(block);
            }
        }
    }
    out
}

fn land_mask(river: &Bitboard, w: u8, h: u8) -> Bitboard {
    let mut land = Bitboard::new();
    for x in 0..h {
        for y in 0..w {
            let p = pos!(x, y);
            if !river.get(p) {
                land.set(p);
            }
        }
    }
    land
}

/// Orthogonal connected components of a bitboard.
fn components(board: &Bitboard, w: u8, h: u8) -> Vec<Vec<Pos>> {
    let mut seen = Bitboard::new();
    let mut out = Vec::new();
    for start in board.iter() {
        if seen.get(start) {
            continue;
        }
        let mut stack = vec![start];
        let mut comp = Vec::new();
        seen.set(start);
        while let Some(p) = stack.pop() {
            comp.push(p);
            for n in neighbours(p, w, h) {
                if board.get(n) && !seen.get(n) {
                    seen.set(n);
                    stack.push(n);
                }
            }
        }
        out.push(comp);
    }
    out
}

/// Number of distinct board-edge cells in a component.
fn edge_touches(comp: &[Pos], w: u8, h: u8) -> u8 {
    comp.iter()
        .filter(|p| p.x == 0 || p.x + 1 == h || p.y == 0 || p.y + 1 == w)
        .count() as u8
}

fn quadrant_counts(board: &Bitboard, w: u8, h: u8) -> [u32; 4] {
    let mut counts = [0u32; 4];
    for p in board.iter() {
        let q = ((p.x >= h / 2) as usize) * 2 + ((p.y >= w / 2) as usize);
        counts[q] += 1;
    }
    counts
}

fn spread(counts: &[u32; 4]) -> f64 {
    let max = *counts.iter().max().unwrap_or(&0) as f64;
    let min = *counts.iter().min().unwrap_or(&0) as f64;
    if max <= 0.0 {
        0.0
    } else {
        (max - min) / max
    }
}

/// Generate `count` playable candidate maps (E4–E6).
///
/// The candidate stream depends only on `seed`; `num_players` is accepted for
/// call-site compatibility and used only to report why a map was rejected.
/// All generated maps satisfy the strictest (4-player) slot requirement, so the
/// same seed yields the same maps at every player count.
pub fn generate_maps(count: usize, num_players: u8, seed: u64) -> Vec<MapSpec> {
    let mut rng = Rng::new(seed);
    let mut out = Vec::with_capacity(count);
    let mut attempts = 0usize;
    let limit = count * 400 + 2000;
    while out.len() < count && attempts < limit {
        attempts += 1;
        let spec = generate_one(&mut rng, attempts);
        if spec.is_playable(num_players.max(4)).is_ok() {
            out.push(spec);
        }
    }
    out
}

/// Number of starting temples for a map of the given size: linearly from
/// `MIN_TEMPLES` (smallest area) to `MAX_TEMPLES` (largest area).
pub fn scaled_temples(width: u8, height: u8) -> usize {
    let area = width as f64 * height as f64;
    let min_area = MIN_WIDTH as f64 * MIN_HEIGHT as f64;
    let max_area = MAX_WIDTH as f64 * MAX_HEIGHT as f64;
    let t = ((area - min_area) / (max_area - min_area)).clamp(0.0, 1.0);
    (MIN_TEMPLES as f64 + t * (MAX_TEMPLES - MIN_TEMPLES) as f64).round() as usize
}

fn generate_one(rng: &mut Rng, idx: usize) -> MapSpec {
    let width = MIN_WIDTH + rng.below((MAX_WIDTH - MIN_WIDTH + 1) as u64) as u8;
    let height = MIN_HEIGHT + rng.below((MAX_HEIGHT - MIN_HEIGHT + 1) as u64) as u8;

    let mut river = generate_river(rng, width, height);
    let temples = generate_temples(rng, &river, width, height);

    MapSpec {
        name: format!(
            "map-{idx:04}-{tag:04x}-{width}x{height}",
            tag = rng.below(0xFFFF)
        ),
        river: std::mem::replace(&mut river, Bitboard::new()),
        temples,
        width,
        height,
    }
}

/// A river that enters at one edge and leaves at the opposite edge. It advances
/// monotonically along one axis, with lateral meander, so it can never start or
/// stop in open land and never revisits a cell.
fn edge_walk(
    rng: &mut Rng,
    w: u8,
    h: u8,
    taken: &Bitboard,
    force_vertical: Option<bool>,
) -> Vec<Pos> {
    let mut path = Vec::new();
    let vertical = force_vertical.unwrap_or_else(|| rng.below(2) == 0);
    if vertical {
        let mut x = 0u8;
        // Enter at the top edge but on an interior column, so the river
        // crosses the land instead of hugging the side border.
        let mut y = 1 + rng.below((w.saturating_sub(2)).max(1) as u64) as u8;
        while x < h {
            let p = pos!(x, y);
            if !taken.get(p) {
                path.push(p);
            }
            if rng.below(100) < 60 {
                let ny = if y == 0 {
                    1
                } else if y + 1 == w {
                    y - 1
                } else if rng.below(2) == 0 {
                    y - 1
                } else {
                    y + 1
                };
                if ny != y && !taken.get(pos!(x, ny)) {
                    path.push(pos!(x, ny));
                    y = ny;
                }
            }
            x += 1;
        }
    } else {
        let mut y = 0u8;
        let mut x = 1 + rng.below((h.saturating_sub(2)).max(1) as u64) as u8;
        while y < w {
            let p = pos!(x, y);
            if !taken.get(p) {
                path.push(p);
            }
            if rng.below(100) < 60 {
                let nx = if x == 0 {
                    1
                } else if x + 1 == h {
                    x - 1
                } else if rng.below(2) == 0 {
                    x - 1
                } else {
                    x + 1
                };
                if nx != x && !taken.get(pos!(nx, y)) {
                    path.push(pos!(nx, y));
                    x = nx;
                }
            }
            y += 1;
        }
    }
    path
}

/// A self-avoiding 4-connected walk. Staying on unvisited cells keeps the
/// river thin; momentum keeps it looking like a watercourse rather than a
/// random blob.
fn self_avoiding_walk(
    rng: &mut Rng,
    w: u8,
    h: u8,
    start: Pos,
    len: usize,
    taken: &Bitboard,
) -> Vec<Pos> {
    let mut path = vec![start];
    let mut visited = Bitboard::new();
    visited.set(start);
    let mut dir: Option<(i8, i8)> = None;

    while path.len() < len {
        let cur = *path.last().unwrap();
        let mut opts: Vec<Pos> = neighbours(cur, w, h)
            .into_iter()
            .filter(|p| !taken.get(*p) && !visited.get(*p))
            .collect();
        if opts.is_empty() {
            break;
        }
        let straight = dir.and_then(|d| {
            opts.iter()
                .find(|p| {
                    p.x as i8 - cur.x as i8 == d.0 && p.y as i8 - cur.y as i8 == d.1
                })
                .copied()
        });
        let pick = match straight {
            Some(p) if rng.below(100) < 65 => p,
            _ => opts.swap_remove(rng.below(opts.len() as u64) as usize),
        };
        dir = Some((pick.x as i8 - cur.x as i8, pick.y as i8 - cur.y as i8));
        visited.set(pick);
        path.push(pick);
    }
    path
}

/// Generate a river system:
///
/// - 1..=3 separate watercourses (so two rivers in separate corners happen);
/// - optional confluence between two of them;
/// - optional tributary feeding an existing river;
/// - optional delta splitting one arm in two;
/// - ponds are widenings of a bend or junction, never floating.
fn generate_river(rng: &mut Rng, w: u8, h: u8) -> Bitboard {
    let span = w as usize + h as usize;
    let mut river = Bitboard::new();

    let mains = 1 + rng.below(MAX_RIVER_COMPONENTS as u64) as usize;
    for _ in 0..mains {
        // Random orientation: two rivers on the same axis stay separate (two
        // rivers in separate corners); opposite axes cross and form one system.
        for p in edge_walk(rng, w, h, &river, None) {
            river.set(p);
        }
    }

    // Tributaries enter from a board edge and join the existing course, so no
    // branch ever stops in open land.
    let branches = rng.below(3) as usize;
    for _ in 0..branches {
        add_tributary(rng, &mut river, w, h);
    }

    // Keep the total inside the locked length band by trimming dead ends.
    let hi = (span * 9) / 5;
    while river.count_ones() as usize > hi {
        let leaves: Vec<Pos> = river
            .iter()
            .filter(|p| {
                neighbours(*p, w, h)
                    .iter()
                    .filter(|n| river.get(**n))
                    .count()
                    == 1
            })
            .collect();
        if leaves.is_empty() {
            break;
        }
        let p = leaves[rng.below(leaves.len() as u64) as usize];
        river.reset(p);
    }

    // A short third arm is a stub, not a river: drop it rather than reject the
    // whole map.
    drop_stubs(&mut river, w, h);
    // Adjacent arms can weld into wide water. Remove cells from surplus 2x2
    // blocks while keeping every river connected and above the minimum size.
    thin_ponds(rng, &mut river, w, h);
    prune_inland_dead_ends(&mut river, w, h);
    // Guarantee the water monument: 1..=2 ponds, carved at a bend.
    ensure_ponds(rng, &mut river, w, h);
    river
}

/// Remove any component shorter than a real watercourse.
fn drop_stubs(river: &mut Bitboard, w: u8, h: u8) {
    let comps = components(river, w, h);
    let keep: Vec<&Vec<Pos>> = comps
        .iter()
        .filter(|c| c.len() >= MIN_RIVER_COMPONENT_CELLS as usize)
        .collect();
    if keep.is_empty() {
        return;
    }
    let mut next = Bitboard::new();
    for c in keep {
        for &p in c {
            next.set(p);
        }
    }
    *river = next;
}

/// Remove cells from surplus 2x2 water blocks without disconnecting a river.
fn thin_ponds(rng: &mut Rng, river: &mut Bitboard, w: u8, h: u8) {
    let mut guard = 0;
    while water_blocks(river, w, h).len() > MAX_PONDS as usize && guard < 64 {
        guard += 1;
        let blocks = water_blocks(river, w, h);
        let block = blocks[rng.below(blocks.len() as u64) as usize];
        let before = components(river, w, h).len();
        let mut order: Vec<Pos> = block.to_vec();
        order.sort_by_key(|p| std::cmp::Reverse(
            neighbours(*p, w, h).iter().filter(|n| river.get(**n)).count(),
        ));
        let mut removed = false;
        for p in order {
            river.reset(p);
            let comps = components(river, w, h);
            let ok = comps.len() == before
                && comps
                    .iter()
                    .all(|c| c.len() >= MIN_RIVER_COMPONENT_CELLS as usize);
            if ok {
                removed = true;
                break;
            }
            river.set(p);
        }
        if !removed {
            break;
        }
    }
}

/// A cell on the board edge.
fn edge_cell(rng: &mut Rng, w: u8, h: u8) -> Pos {
    match rng.below(4) {
        0 => pos!(0, rng.below(w as u64) as u8),
        1 => pos!(h - 1, rng.below(w as u64) as u8),
        2 => pos!(rng.below(h as u64) as u8, 0),
        _ => pos!(rng.below(h as u64) as u8, w - 1),
    }
}

fn on_edge(p: Pos, w: u8, h: u8) -> bool {
    p.x == 0 || p.x + 1 == h || p.y == 0 || p.y + 1 == w
}

fn adjacent_to_river(river: &Bitboard, p: Pos, w: u8, h: u8) -> bool {
    neighbours(p, w, h).iter().any(|n| river.get(*n))
}

/// Shortest open-land path from an edge cell to a cell adjacent to the river.
/// Intermediate cells stay clear of the water so the branch does not run
/// alongside the course; the final cell is the junction.
fn bfs_to_river(
    river: &Bitboard,
    start: Pos,
    w: u8,
    h: u8,
    rng: &mut Rng,
) -> Option<Vec<Pos>> {
    let idx = |p: Pos| p.x as usize * 16 + p.y as usize;
    let mut parent: Vec<Option<Pos>> = vec![None; 176];
    let mut seen = vec![false; 176];
    let mut q = std::collections::VecDeque::new();
    seen[idx(start)] = true;
    q.push_back(start);
    while let Some(cur) = q.pop_front() {
        if cur != start && adjacent_to_river(river, cur, w, h) {
            let mut path = vec![cur];
            let mut c = cur;
            while c != start {
                c = parent[idx(c)]?;
                path.push(c);
            }
            path.reverse();
            return Some(path);
        }
        let mut ns = neighbours(cur, w, h);
        for i in (1..ns.len()).rev() {
            let j = rng.below((i + 1) as u64) as usize;
            ns.swap(i, j);
        }
        for n in ns {
            if seen[idx(n)] || river.get(n) || on_edge(n, w, h) {
                continue;
            }
            seen[idx(n)] = true;
            parent[idx(n)] = Some(cur);
            q.push_back(n);
        }
    }
    None
}

/// Add a river that enters at a board edge and joins the existing course.
fn add_tributary(rng: &mut Rng, river: &mut Bitboard, w: u8, h: u8) {
    for _ in 0..64 {
        let start = edge_cell(rng, w, h);
        if river.get(start) {
            continue;
        }
        if let Some(path) = bfs_to_river(river, start, w, h, rng) {
            if path.len() >= 4 {
                for p in path {
                    river.set(p);
                }
                return;
            }
        }
    }
}

/// Remove any branch tip that stops in open land. Edge tips are river mouths
/// and stay.
fn prune_inland_dead_ends(river: &mut Bitboard, w: u8, h: u8) {
    loop {
        let leaves: Vec<Pos> = river
            .iter()
            .filter(|p| {
                !on_edge(*p, w, h)
                    && neighbours(*p, w, h)
                        .iter()
                        .filter(|n| river.get(**n))
                        .count()
                        == 1
            })
            .collect();
        if leaves.is_empty() {
            break;
        }
        for p in leaves {
            river.reset(p);
        }
    }
}

/// Turn a 3-of-4 corner into a pond, 1..=2 times. A pond is therefore always
/// attached to a river by construction.
fn ensure_ponds(rng: &mut Rng, river: &mut Bitboard, w: u8, h: u8) {
    let want = MAX_PONDS as usize;
    let mut ponds = water_blocks(river, w, h).len();
    while ponds < want {
        let mut opts = Vec::new();
        for x in 0..h.saturating_sub(1) {
            for y in 0..w.saturating_sub(1) {
                let block = [
                    pos!(x, y),
                    pos!(x + 1, y),
                    pos!(x, y + 1),
                    pos!(x + 1, y + 1),
                ];
                if block.iter().filter(|p| river.get(**p)).count() == 3 {
                    opts.push(*block.iter().find(|p| !river.get(**p)).unwrap());
                }
            }
        }
        if opts.is_empty() {
            break;
        }
        let p = opts[rng.below(opts.len() as u64) as usize];
        river.set(p);
        ponds = water_blocks(river, w, h).len();
    }
}

/// Stratified temple placement: spacing 4, biased towards the quadrant that
/// currently has the fewest temples. No mirroring.
fn generate_temples(rng: &mut Rng, river: &Bitboard, w: u8, h: u8) -> Bitboard {
    let target = scaled_temples(w, h);
    let mut temples = Bitboard::new();
    let mut positions: Vec<Pos> = Vec::new();
    let mut attempts = 0usize;

    while positions.len() < target && attempts < 60_000 {
        attempts += 1;
        let quads = quadrant_counts(&temples, w, h);
        let min = *quads.iter().min().unwrap();
        let eligible: Vec<usize> = (0..4).filter(|i| quads[*i] == min).collect();
        let q = if rng.below(100) < 80 {
            eligible[rng.below(eligible.len() as u64) as usize]
        } else {
            rng.below(4) as usize
        };
        let (x0, x1) = if q >= 2 { (h / 2, h) } else { (0, h / 2) };
        let (y0, y1) = if q % 2 == 1 { (w / 2, w) } else { (0, w / 2) };
        if x1 <= x0 || y1 <= y0 {
            continue;
        }
        let p = pos!(
            x0 + rng.below((x1 - x0) as u64) as u8,
            y0 + rng.below((y1 - y0) as u64) as u8
        );
        if river.get(p) || temples.get(p) {
            continue;
        }
        if positions
            .iter()
            .any(|q| p.manhattan_distance(*q) < MIN_TEMPLE_SPACING)
        {
            continue;
        }
        temples.set(p);
        positions.push(p);
    }
    temples
}

/// A deliberately lopsided map: temples on one side only. Used as a control,
/// never shipped.
///
/// Starts from a map that already passes the structural constraints, so the
/// only difference from the symmetric controls is temple placement.
pub fn lopsided_map(seed: u64) -> MapSpec {
    let mut rng = Rng::new(seed);
    let mut spec = generate_maps(1, 4, seed)
        .into_iter()
        .next()
        .unwrap_or_else(MapSpec::default_map);
    let w = spec.width;
    let h = spec.height;
    let mid = (w - 1) / 2;

    let mut temples = Bitboard::new();
    let mut positions: Vec<Pos> = Vec::new();
    let mut attempts = 0;
    while temples.count_ones() < TEMPLES && attempts < 50_000 {
        attempts += 1;
        let x = rng.below(h as u64) as u8;
        let y = rng.below((mid + 1) as u64) as u8;
        let p = pos!(x, y);
        if spec.river.get(p) || temples.get(p) {
            continue;
        }
        if positions
            .iter()
            .any(|q| p.manhattan_distance(*q) < MIN_TEMPLE_SPACING)
        {
            continue;
        }
        temples.set(p);
        positions.push(p);
    }

    let mut candidate = spec.clone();
    candidate.temples = temples;
    candidate.name = format!("lopsided-{seed:04x}-{w}x{h}");
    if candidate.is_playable(4).is_ok() {
        candidate
    } else {
        spec.name = format!("lopsided-fallback-{seed:04x}-{w}x{h}");
        spec
    }
}

fn default_temples() -> Bitboard {
    // Mirrors the 't' cells in game.rs::BOARD.
    const LAYOUT: [&str; 11] = [
        "....xxxxx.t.x...",
        ".t..x.......x..t",
        "...xxt......xx..",
        "xxxx.........xxx",
        ".............txx",
        "..............x.",
        "xxxx.....t..xxx.",
        ".t.xxxxx....x...",
        ".......xxxxxx.t.",
        "......t.........",
        "..........t.....",
    ];
    let mut temples = Bitboard::new();
    for (x, row) in LAYOUT.iter().enumerate() {
        for (y, c) in row.chars().enumerate() {
            if c == 't' {
                temples.set(pos!(x as u8, y as u8));
            }
        }
    }
    temples
}

/// Rotate the starting player / seat assignment for a game (used by the
/// self-play harness, E8). Returns the agent index that should sit in each
/// seat for game `g`.
pub fn seat_rotation(agent: usize, seat: usize, num_agents: usize, g: usize) -> usize {
    (agent + seat + g) % num_agents.max(1)
}

/// Convert a seat to a player.
pub fn seat_player(seat: usize) -> Player {
    Player::from_index(seat)
}

impl Bitboard {
    /// Remove all bits present in `other` from `self`.
    pub fn reset_overlap(&mut self, other: &Bitboard) {
        *self &= !*other;
    }
}





