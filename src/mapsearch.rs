//! MAP-Elites search over the procedural-map space (PLAN Phase X3).
//!
//! Fitness is the *static* geometry score from `maps::MapGeometry`, not
//! self-play. That is deliberate: millions of candidates can be scored in
//! seconds, so the expensive agent self-play is spent only on the elites.
//!
//! Behaviour space:
//!   temple count × river density × number of separate rivers.
//!
//! The third axis is what keeps river *shapes* in the portfolio: one river,
//! two rivers in separate corners, and a confluence are different cells.

use crate::game::{Bitboard, Pos, Rng};
use crate::maps::{
    MapSpec, MAX_TEMPLES, MIN_TEMPLE_SPACING, MIN_TEMPLES, MIN_WIDTH,
};
use crate::pos;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Cell index in the behaviour grid.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Behaviour {
    pub temples: u8,
    pub river: u8,
    pub rivers: u8,
    /// 0 = the river system runs mostly up/down, 1 = mostly left/right.
    pub orientation: u8,
}

/// One non-dominated map in a behaviour cell.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Elite {
    pub map: MapSpec,
    pub score: f64,
    pub behaviour: Behaviour,
    pub generation: u32,
}

fn behaviour(spec: &MapSpec) -> Behaviour {
    let g = spec.geometry();
    let area = spec.width as f64 * spec.height as f64;
    Behaviour {
        temples: (((g.temple_count as i32 - MIN_TEMPLES as i32) / 3).clamp(0, 3)) as u8,
        river: ((g.river_cells as f64 / area / 0.05) as usize).min(3) as u8,
        rivers: (g.river_components.saturating_sub(1)).min(2),
        orientation: orientation(spec),
    }
}

/// Dominant axis of the river system: 0 = up/down, 1 = left/right.
fn orientation(spec: &MapSpec) -> u8 {
    let mut dx = 0u32;
    let mut dy = 0u32;
    for comp in crate::maps::river_components(spec) {
        let xs: Vec<u8> = comp.iter().map(|p| p.x).collect();
        let ys: Vec<u8> = comp.iter().map(|p| p.y).collect();
        dx += (xs.iter().max().unwrap() - xs.iter().min().unwrap()) as u32;
        dy += (ys.iter().max().unwrap() - ys.iter().min().unwrap()) as u32;
    }
    if dx > dy { 0 } else { 1 }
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

fn degree(river: &Bitboard, p: Pos, w: u8, h: u8) -> usize {
    neighbours(p, w, h)
        .iter()
        .filter(|n| river.get(**n))
        .count()
}

fn pond_cells(spec: &MapSpec) -> Bitboard {
    spec.pond_cells()
}

fn spaced(spec: &MapSpec, p: Pos, ignore: &Bitboard) -> bool {
    spec.temple_positions()
        .iter()
        .filter(|q| !ignore.get(**q))
        .all(|q| q.manhattan_distance(p) >= MIN_TEMPLE_SPACING)
}

fn free_for_temple(spec: &MapSpec, p: Pos) -> bool {
    !spec.river.get(p) && !spec.temples.get(p)
}

/// Relocate one temple.
fn move_temple(spec: &mut MapSpec, rng: &mut Rng) {
    let temples: Vec<Pos> = spec.temple_positions();
    if temples.is_empty() {
        return;
    }
    let p = temples[rng.below(temples.len() as u64) as usize];
    let mut ignore = Bitboard::new();
    ignore.set(p);
    let mut next = spec.clone();
    next.temples.reset(p);

    for _ in 0..200 {
        let q = pos!(
            rng.below(spec.height as u64) as u8,
            rng.below(spec.width as u64) as u8
        );
        if !free_for_temple(&next, q) || !spaced(&next, q, &ignore) {
            continue;
        }
        next.temples.set(q);
        spec.temples = next.temples;
        return;
    }
}

/// Add or remove one temple.
fn resize_temples(spec: &mut MapSpec, rng: &mut Rng) {
    let count = spec.temples.count_ones();
    if count > MIN_TEMPLES && rng.below(2) == 0 {
        let temples: Vec<Pos> = spec.temple_positions();
        let p = temples[rng.below(temples.len() as u64) as usize];
        spec.temples.reset(p);
        return;
    }
    if count >= MAX_TEMPLES {
        return;
    }
    for _ in 0..200 {
        let q = pos!(
            rng.below(spec.height as u64) as u8,
            rng.below(spec.width as u64) as u8
        );
        if !free_for_temple(spec, q) || !spaced(spec, q, &Bitboard::new()) {
            continue;
        }
        spec.temples.set(q);
        return;
    }
}

/// Add a water cell adjacent to the existing course.
fn grow_river(spec: &mut MapSpec, rng: &mut Rng) {
    let cells: Vec<Pos> = spec.river.iter().collect();
    if cells.is_empty() {
        return;
    }
    let p = cells[rng.below(cells.len() as u64) as usize];
    let free: Vec<Pos> = neighbours(p, spec.width, spec.height)
        .into_iter()
        .filter(|n| !spec.river.get(*n) && !spec.temples.get(*n))
        .collect();
    if free.is_empty() {
        return;
    }
    let n = free[rng.below(free.len() as u64) as usize];
    spec.river.set(n);
}

/// Remove a leaf cell, which cannot disconnect the course.
fn shrink_river(spec: &mut MapSpec, rng: &mut Rng) {
    let pond = pond_cells(spec);
    let leaves: Vec<Pos> = spec
        .river
        .iter()
        .filter(|p| !pond.get(*p) && degree(&spec.river, *p, spec.width, spec.height) == 1)
        .collect();
    if leaves.is_empty() {
        return;
    }
    let p = leaves[rng.below(leaves.len() as u64) as usize];
    spec.river.reset(p);
}

/// Shift one river cell to a neighbouring free square.
fn move_river(spec: &mut MapSpec, rng: &mut Rng) {
    let pond = pond_cells(spec);
    let cells: Vec<Pos> = spec
        .river
        .iter()
        .filter(|p| !pond.get(*p) && degree(&spec.river, *p, spec.width, spec.height) == 1)
        .collect();
    if cells.is_empty() {
        return;
    }
    let p = cells[rng.below(cells.len() as u64) as usize];
    spec.river.reset(p);
    grow_river(spec, rng);
}

fn edge_cell(rng: &mut Rng, w: u8, h: u8) -> Pos {
    match rng.below(4) {
        0 => pos!(0, rng.below(w as u64) as u8),
        1 => pos!(h - 1, rng.below(w as u64) as u8),
        2 => pos!(rng.below(h as u64) as u8, 0),
        _ => pos!(rng.below(h as u64) as u8, w - 1),
    }
}

/// A cell a new river may occupy: not water, not a temple, and not adjacent to
/// the existing course (so the new river stays a separate component).
fn on_edge(p: Pos, w: u8, h: u8) -> bool {
    p.x == 0 || p.x + 1 == h || p.y == 0 || p.y + 1 == w
}

fn free_for_river(spec: &MapSpec, p: Pos, w: u8, h: u8) -> bool {
    if spec.river.get(p) || spec.temples.get(p) {
        return false;
    }
    neighbours(p, w, h)
        .iter()
        .all(|n| !spec.river.get(*n))
}

fn bfs_path(spec: &MapSpec, from: Pos, to: Pos, rng: &mut Rng) -> Option<Vec<Pos>> {
    let w = spec.width;
    let h = spec.height;
    let idx = |p: Pos| p.x as usize * 16 + p.y as usize;
    let mut parent: Vec<Option<Pos>> = vec![None; 176];
    let mut seen = vec![false; 176];
    let mut q = std::collections::VecDeque::new();
    seen[idx(from)] = true;
    q.push_back(from);
    while let Some(cur) = q.pop_front() {
        if cur == to {
            break;
        }
        let mut ns = neighbours(cur, w, h);
        for i in (1..ns.len()).rev() {
            let j = rng.below((i + 1) as u64) as usize;
            ns.swap(i, j);
        }
        for n in ns {
            if seen[idx(n)] || !free_for_river(spec, n, w, h) {
                continue;
            }
            // Keep the new river off the border except at its two mouths.
            if on_edge(n, w, h) && n != to {
                continue;
            }
            seen[idx(n)] = true;
            parent[idx(n)] = Some(cur);
            q.push_back(n);
        }
    }
    if !seen[idx(to)] {
        return None;
    }
    let mut path = vec![to];
    let mut cur = to;
    while cur != from {
        cur = parent[idx(cur)]?;
        path.push(cur);
    }
    path.reverse();
    Some(path)
}

/// Spawn a new separate river that enters and leaves the board, staying clear
/// of the existing course.
fn spawn_river(spec: &mut MapSpec, rng: &mut Rng) {
    let w = spec.width;
    let h = spec.height;
    for _ in 0..64 {
        let a = edge_cell(rng, w, h);
        let b = edge_cell(rng, w, h);
        if a == b || !free_for_river(spec, a, w, h) || !free_for_river(spec, b, w, h) {
            continue;
        }
        if let Some(path) = bfs_path(spec, a, b, rng) {
            if path.len() >= 8 {
                for p in path {
                    spec.river.set(p);
                }
                return;
            }
        }
    }
}

fn mutate(spec: &MapSpec, rng: &mut Rng) -> MapSpec {
    let mut next = spec.clone();
    match rng.below(100) {
        0..=34 => move_temple(&mut next, rng),
        35..=54 => move_river(&mut next, rng),
        55..=69 => grow_river(&mut next, rng),
        70..=79 => shrink_river(&mut next, rng),
        80..=91 => spawn_river(&mut next, rng),
        _ => resize_temples(&mut next, rng),
    }
    next.name = format!("elite-{tag:04x}", tag = rng.below(0xFFFF));
    next
}

/// Run MAP-Elites. Deterministic given `(iterations, seed)`.
pub fn search(iterations: usize, num_players: u8, seed: u64) -> Vec<Elite> {
    let mut rng = Rng::new(seed);
    let mut elites: BTreeMap<Behaviour, Elite> = BTreeMap::new();

    for spec in crate::maps::generate_maps(128, num_players, seed) {
        if spec.is_playable(num_players).is_err() {
            continue;
        }
        let b = behaviour(&spec);
        let score = spec.geometry().score(num_players);
        let elite = Elite {
            map: spec,
            score,
            behaviour: b,
            generation: 0,
        };
        match elites.get(&b) {
            Some(e) if e.score >= score => {}
            _ => {
                elites.insert(b, elite);
            }
        }
    }

    for gen in 1..=iterations {
        if elites.is_empty() {
            break;
        }
        let keys: Vec<Behaviour> = elites.keys().copied().collect();
        let parent = elites[&keys[rng.below(keys.len() as u64) as usize]]
            .map
            .clone();
        let child = mutate(&parent, &mut rng);
        if child.is_playable(num_players).is_err() {
            continue;
        }
        let b = behaviour(&child);
        let score = child.geometry().score(num_players);
        let better = match elites.get(&b) {
            Some(e) => score > e.score,
            None => true,
        };
        if better {
            elites.insert(
                b,
                Elite {
                    map: child,
                    score,
                    behaviour: b,
                    generation: gen as u32,
                },
            );
        }
    }

    let mut out: Vec<Elite> = elites.into_values().collect();
    out.sort_by(|a, b| b.score.partial_cmp(&a.score).unwrap_or(std::cmp::Ordering::Equal));

    // Adjacent behaviour cells often hold the same parent with one cell moved.
    // Keep the highest-scoring map per layout, then enforce a minimum layout
    // distance so the portfolio is visually distinct.
    let mut kept: Vec<Elite> = Vec::new();
    let mut layouts: Vec<Vec<u8>> = Vec::new();
    for e in out {
        let layout = layout_vec(&e.map);
        if layouts
            .iter()
            .all(|k| layout_distance(&layout, k) >= MIN_LAYOUT_DISTANCE)
        {
            kept.push(e);
            layouts.push(layout);
        }
    }
    kept
}

/// Cells that differ between two layouts (river + temples) before two maps are
/// considered distinct portfolio entries.
const MIN_LAYOUT_DISTANCE: usize = 14;

fn layout_vec(spec: &MapSpec) -> Vec<u8> {
    let mut v = vec![0u8; 176];
    for x in 0..spec.height {
        for y in 0..spec.width {
            let i = x as usize * 16 + y as usize;
            if spec.river.get(pos!(x, y)) {
                v[i] = 1;
            } else if spec.temples.get(pos!(x, y)) {
                v[i] = 2;
            }
        }
    }
    v
}

fn layout_distance(a: &[u8], b: &[u8]) -> usize {
    a.iter().zip(b).filter(|(x, y)| x != y).count()
}

/// Human-readable one-line description of an elite.
pub fn describe(e: &Elite) -> String {
    let g = e.map.geometry();
    format!(
        "{:<22} score={:.3} gen={:>5} temples={:>2} slots={:>2} spacing={} rivers={} joints={} ponds={} quad-spread={:.2}",
        e.map.name,
        e.score,
        e.generation,
        g.temple_count,
        g.leader_slots,
        g.min_temple_spacing,
        g.river_components,
        g.river_joints,
        g.pond_count,
        g.temple_quadrant_spread,
    )
}

/// Smallest supported width, re-exported for callers sizing the grid.
pub fn min_width() -> u8 {
    MIN_WIDTH
}
