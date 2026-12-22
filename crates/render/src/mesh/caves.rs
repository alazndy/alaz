//! World-space cave terrain, rock details and held lights.

use super::*;
use alaz_sim::caves::{ORE_COAL, ORE_COPPER, ORE_IRON, ORE_TIN};
use alaz_sim::cave_terrain::CaveTile;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;
use super::shapes::{limb, rock, sphere};

/// A ball that shines by itself.
fn lamp(out: &mut Mesh, c: [f32; 3], r: [f32; 3], col: [f32; 3], seed: u32, glow: f32) {
    let start = out.len();
    sphere(out, c, r, col, 5, 3, 0.0, seed);
    for v in &mut out.verts[start..] {
        v.glow = glow;
        v.uv[1] = 0.0;
    }
}

fn unit(seed: u64, x: i32, y: i32, salt: i32) -> f32 {
    (alaz_sim::rng::hash2(seed ^ (salt as u64).wrapping_mul(0x9E37_79B9), x, y) % 10_000) as f32 / 10_000.0
}

fn ore_color(code: u8) -> ([f32; 3], f32) {
    match code {
        ORE_IRON => ([0.60, 0.30, 0.20], 0.0),
        ORE_COPPER => ([0.25, 0.78, 0.60], 0.6),
        ORE_TIN => ([0.72, 0.80, 0.92], 0.6),
        ORE_COAL => ([0.07, 0.07, 0.09], 0.0),
        _ => ([0.5, 0.5, 0.5], 0.0),
    }
}

/// A speck of ore: a rough lump that sits on a wall face.
fn nugget(out: &mut Mesh, c: [f32; 3], r: f32, code: u8, seed: u32) {
    let (col, glow) = ore_color(code);
    // (a glowing lump is drawn as a bright core with a lit crust round it)
    out.set_anchor(0.0, 0.0);
    rock(out, c, [r, r * 0.85, r], col, seed);
    if glow > 0.0 {
        lamp(out, c, [r * 0.55; 3], col, seed ^ 7, glow);
    }
}

#[cfg(test)]
pub(crate) fn collect_cave_entrances(world: &World, bounds: (i32, i32, i32, i32)) -> CaveSection {
    let mut scan = EntranceScan::new(world, bounds);
    loop {
        if let Some(section) = scan.step(world, None) {
            return section;
        }
    }
}

/// `collect_cave_entrances` in slices: one row of tiles at a time, so a frame can spend a few milliseconds on it and
/// carry on next frame (scanning a whole view takes hundreds of milliseconds on a big map).
pub(crate) struct EntranceScan {
    pub(crate) seed: u64,
    pub(crate) bounds: (i32, i32, i32, i32),
    pub(crate) revision: u64,
    next_y: i32,
    end_y: i32,
    section: CaveSection,
}

impl EntranceScan {
    const REACH: i32 = 6;

    pub(crate) fn new(world: &World, bounds: (i32, i32, i32, i32)) -> EntranceScan {
        let (_, y0, _, y1) = bounds;
        EntranceScan {
            seed: world.seed,
            bounds,
            revision: world.natural_cave_revision(),
            next_y: (y0 - Self::REACH - 1).max(0),
            end_y: (y1 + Self::REACH + 1).min(world.map.h),
            section: BTreeMap::new(),
        }
    }

    /// Scans rows until `budget` is spent (None: to the end). Returns the section once every row is done.
    pub(crate) fn step(&mut self, world: &World, budget: Option<std::time::Duration>) -> Option<CaveSection> {
        let (x0, _, x1, _) = self.bounds;
        let started = std::time::Instant::now();
        // Read the same gallery on both sides of a chunk seam, then emit each floor once.
        while self.next_y < self.end_y {
            let y = self.next_y;
            for x in (x0 - Self::REACH - 1).max(0)..(x1 + Self::REACH + 1).min(world.map.w) {
                let mut last = None;
                for mouth in world.map.cave_openings_at(x, y) {
                    if last != Some(mouth.threshold) {
                        self.section.extend(world.cave_entrance_section(mouth.threshold, Self::REACH));
                        last = Some(mouth.threshold);
                    }
                }
            }
            self.next_y += 1;
            if budget.is_some_and(|b| started.elapsed() >= b) && self.next_y < self.end_y {
                return None;
            }
        }
        Some(std::mem::take(&mut self.section))
    }
}

pub(crate) type CaveSection = BTreeMap<CaveTile, Option<i16>>;

/// Metres of ground carved away at a tile corner, by corner (x, y): where the gallery is open to the sky its floor is the
/// ground itself, so the hillside leads down into the mouth and the roofed part of the gallery shows as a dark opening.
pub(crate) type EntranceCarve = BTreeMap<(i32, i32), f32>;

#[cfg(test)]
pub(crate) fn entrance_carve(world: &World, section: &CaveSection) -> EntranceCarve {
    entrance_carve_with(world, &real_mouths(world), section)
}

pub(crate) fn entrance_carve_with(world: &World, mouths: &MouthSet, section: &CaveSection) -> EntranceCarve {
    let mut carve = EntranceCarve::new();
    if section.is_empty() {
        return carve;
    }
    for (&tile, ceiling) in section {
        if ceiling.is_some() {
            continue;
        }
        let floor = f32::from(tile.z);
        for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            let corner = (tile.x + dx, tile.y + dy);
            let base = alaz_sim::drawn_elevation_mm(world.seed, corner.0, corner.1) as f32 / 1000.0;
            if floor < base {
                carve.entry(corner).and_modify(|h| *h = h.min(floor)).or_insert(floor);
            }
        }
    }
    // The corners along a portal's lip are left carved: the hillside is cut away there and shows a rock face over the opening.
    let lip: BTreeSet<(i32, i32)> = portal_edges_with(mouths, section)
        .into_iter()
        .flat_map(|(tile, (dx, dy))| {
            let (x, y) = (tile.x + i32::from(dx > 0), tile.y + i32::from(dy > 0));
            if dx != 0 { [(x, tile.y), (x, tile.y + 1)] } else { [(tile.x, y), (tile.x + 1, y)] }
        })
        .collect();
    // Any other corner shared with a roofed tile stays above that roof and its slab, or the rock would poke out of the hillside.
    for (&tile, ceiling) in section {
        let Some(roof) = ceiling else { continue };
        let lowest = f32::from(*roof) + LINTEL;
        for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            let corner = (tile.x + dx, tile.y + dy);
            if lip.contains(&corner) {
                continue;
            }
            if let Some(h) = carve.get_mut(&corner) {
                *h = h.max(lowest);
                if *h >= alaz_sim::drawn_elevation_mm(world.seed, corner.0, corner.1) as f32 / 1000.0 {
                    carve.remove(&corner);
                }
            }
        }
    }
    carve
}

/// The ground height with the entrance hollows in it: the same smooth surface the terrain is drawn with.
pub(crate) fn carved_height(world: &World, carve: &EntranceCarve, x: f32, z: f32) -> f32 {
    smooth_height(
        |cx, cz| carve.get(&(cx, cz)).copied().unwrap_or_else(|| alaz_sim::drawn_elevation_mm(world.seed, cx, cz) as f32 / 1000.0),
        x,
        z,
    )
}

/// How thick the rock slab over a gallery mouth is drawn, so the roof has an edge to show above the opening.
const LINTEL: f32 = 0.45;
/// The grey of the hillside's own rock, for the lintel and the jambs: the dark gallery inside stays brown.
const PORTAL_ROCK: [f32; 3] = [0.36, 0.35, 0.34];

const SIDES: [(i32, i32); 4] = [(0, -1), (1, 0), (0, 1), (-1, 0)];

/// This roofed tile is the landing of a cave mouth whose threshold lies in `direction`: a tunnel runs on behind it. (The
/// sides of a crack in the ground are not mouths and get no portal.)
fn tunnel_behind(mouths: &MouthSet, tile: CaveTile, direction: (i32, i32)) -> bool {
    mouths.contains_key(&((tile.x + direction.0, tile.y + direction.1), (tile.x, tile.y)))
}

/// The cave mouths the world defines (one per mouth node), as (threshold tile, landing tile). A crack in the ground
/// has many openings to the surface, but only these are entrances.
pub(crate) type MouthSet = BTreeMap<((i32, i32), (i32, i32)), alaz_sim::cave_terrain::CaveMouth>;

fn mouths_in(world: &World, nodes: std::ops::Range<usize>) -> Vec<(((i32, i32), (i32, i32)), alaz_sim::cave_terrain::CaveMouth)> {
    let start = nodes.start;
    // (a big world has over a million nodes: the walk is shared out over the cores)
    par_map(nodes.len(), |i| {
        world.natural_mouth((start + i) as u32).map(|m| {
            let (lx, ly) = m.landing.xy();
            (((m.threshold.x, m.threshold.y), (lx as i32, ly as i32)), m)
        })
    })
    .into_iter()
    .flatten()
    .collect()
}

#[cfg(test)]
fn real_mouths(world: &World) -> MouthSet {
    mouths_in(world, 0..world.nodes.len()).into_iter().collect()
}

/// `real_mouths` kept between frames. Walking every node of a big world costs tens of milliseconds, so it is done once;
/// nodes are only ever added at the end, so later calls look at the new ones alone.
#[derive(Default)]
pub(crate) struct MouthIndex {
    seed: u64,
    scanned: usize,
    set: Arc<MouthSet>,
}

impl MouthIndex {
    pub(crate) fn current(&mut self, world: &World) -> Arc<MouthSet> {
        if self.seed != world.seed || self.scanned > world.nodes.len() {
            *self = MouthIndex { seed: world.seed, ..Default::default() };
        }
        if self.scanned < world.nodes.len() {
            let mut set = (*self.set).clone();
            set.extend(mouths_in(world, self.scanned..world.nodes.len()));
            self.set = Arc::new(set);
            self.scanned = world.nodes.len();
        }
        Arc::clone(&self.set)
    }
}

type PortalEdges = BTreeSet<(CaveTile, (i32, i32))>;

/// The roofed tiles whose edge faces open ground with a tunnel behind: (tile, direction, roof height).
#[cfg(test)]
fn portal_edges(world: &World, section: &CaveSection) -> PortalEdges {
    portal_edges_with(&real_mouths(world), section)
}

fn portal_edges_with(mouths: &MouthSet, section: &CaveSection) -> PortalEdges {
    let mut edges = BTreeSet::new();
    for (&tile, &ceiling) in section {
        if ceiling.is_none() {
            continue;
        }
        for direction in SIDES {
            let next = gallery_neighbor(section, tile, ceiling, direction).map(|(n, _)| n);
            if next.is_some_and(|n| matches!(section.get(&n), Some(None))) && tunnel_behind(&mouths, tile, direction) {
                edges.insert((tile, direction));
            }
        }
    }
    edges
}

/// The two rock jambs standing at the ends of every run of portal edges.
fn push_portals(out: &mut Mesh, world: &World, mouths: &MouthSet, section: &CaveSection, edges: &PortalEdges) {
    for &(tile, direction) in edges {
        let Some(Some(roof)) = section.get(&tile) else { continue };
        let along = (-direction.1, direction.0);
        for side in [1, -1] {
            let beside = CaveTile { x: tile.x + along.0 * side, y: tile.y + along.1 * side, ..tile };
            if edges.iter().any(|&(t, d)| d == direction && t.x == beside.x && t.y == beside.y && (t.z - tile.z).abs() <= 1) {
                continue;
            }
            let seed = alaz_sim::rng::hash2(world.seed ^ 0x504F, tile.x * 4 + side, tile.y * 4 + direction.0 * 2 + direction.1) as u32;
            let jitter = |salt: u32| ((seed >> salt) & 255) as f32 / 255.0;
            let base = f32::from(tile.z) - 0.15;
            let top = f32::from(*roof) + LINTEL + 0.12 * jitter(0);
            let proud = 0.10 + 0.10 * jitter(8);
            let centre = [
                tile.x as f32 + 0.5 + direction.0 as f32 * (0.5 + proud - 0.28) + along.0 as f32 * side as f32 * (0.5 + 0.10 * jitter(16)),
                (base + top) * 0.5,
                tile.y as f32 + 0.5 + direction.1 as f32 * (0.5 + proud - 0.28) + along.1 as f32 * side as f32 * (0.5 + 0.10 * jitter(16)),
            ];
            let shade = 0.88 + 0.22 * jitter(24);
            let radii = [0.36 + 0.07 * jitter(4), (top - base) * 0.5, 0.36 + 0.07 * jitter(12)];
            let radii = if direction.0 != 0 { radii } else { [radii[2], radii[1], radii[0]] };
            out.set_anchor(centre[0], centre[2]);
            let start = out.len();
            rock(out, centre, radii, PORTAL_ROCK.map(|c| c * shade), seed);
            mark_cave_geometry(&mut out.verts[start..], 1.0);
        }
    }
    // A mouth whose landing has no roof to hang a lintel on gets a free-standing arch across its threshold.
    let hung: BTreeSet<(i32, i32)> = edges.iter().map(|(tile, _)| (tile.x, tile.y)).collect();
    for &mouth in mouths.values() {
        let (lx, ly) = mouth.landing.xy();
        let threshold = mouth.threshold;
        if hung.contains(&(lx as i32, ly as i32)) || !section.keys().any(|t| t.x == threshold.x && t.y == threshold.y) {
            continue;
        }
        let (dx, dz) = mouth.direction;
        let along = (-dz, dx);
        let seed = alaz_sim::rng::hash2(world.seed ^ 0x4152, threshold.x, threshold.y) as u32;
        let plane = [threshold.x as f32 + 0.5 + dx as f32 * 0.5, threshold.y as f32 + 0.5 + dz as f32 * 0.5];
        let floor = f32::from(threshold.z);
        // Whatever the hill is like here, the arch rises half a metre above it.
        let top = (floor + 2.3).max(ground_height(world.seed, plane[0], plane[1]) + 0.5);
        out.set_anchor(plane[0], plane[1]);
        let start = out.len();
        let swap = |r: [f32; 3]| if dx != 0 { r } else { [r[2], r[1], r[0]] };
        for (k, side) in [1.0f32, -1.0].into_iter().enumerate() {
            let shade = 0.9 + 0.2 * ((seed >> (8 * k)) & 255) as f32 / 255.0;
            let centre = [plane[0] + along.0 as f32 * side * 0.68, (floor + top) * 0.5 - 0.1, plane[1] + along.1 as f32 * side * 0.68];
            rock(out, centre, swap([0.36, (top - floor) * 0.5 + 0.1, 0.36]), PORTAL_ROCK.map(|c| c * shade), seed.rotate_left(k as u32 * 7));
        }
        rock(out, [plane[0], top - 0.1, plane[1]], swap([0.40, 0.28, 1.05]), PORTAL_ROCK, seed.rotate_left(19));
        mark_cave_geometry(&mut out.verts[start..], 1.0);
    }
}

fn gallery_neighbor(section: &CaveSection, tile: CaveTile, ceiling: Option<i16>, (dx, dy): (i32, i32)) -> Option<(CaveTile, Option<i16>)> {
    [0, -1, 1].into_iter().find_map(|dz| {
        let next = CaveTile { x: tile.x + dx, y: tile.y + dy, z: tile.z + dz };
        let &next_ceiling = section.get(&next)?;
        let lower_ceiling = if dz < 0 { next_ceiling } else { ceiling };
        let can_cross = dz == 0 || lower_ceiling != Some(tile.z.min(next.z) + 2);
        can_cross.then_some((next, next_ceiling))
    })
}

fn cave_face(out: &mut Mesh, points: [[f32; 3]; 3], color: [f32; 3], light: f32) {
    let vertices = points.map(|pos| {
        let mut v = out.v(pos, color, 0.0);
        v.kind = 1000.0;
        v.uv = [-2.0 - light, 3.0];
        v
    });
    out.extend_from_slice(&vertices);
}

fn push_gallery_tile(out: &mut Mesh, world: &World, section: &CaveSection, carve: &EntranceCarve, portals: &PortalEdges, site: GalleryTile) {
    const EDGES: [((i32, i32), [f32; 2], [f32; 2]); 4] = [
        ((0, -1), [0.0, 0.0], [1.0, 0.0]),
        ((1, 0), [1.0, 0.0], [1.0, 1.0]),
        ((0, 1), [1.0, 1.0], [0.0, 1.0]),
        ((-1, 0), [0.0, 1.0], [0.0, 0.0]),
    ];
    let GalleryTile { tile, ceiling, light, flooded } = site;
    // Open to the sky: the carved ground is the floor, there is nothing to build.
    if ceiling.is_none() {
        return;
    }
    let x = tile.x as f32;
    let z = tile.y as f32;
    let floor = f32::from(tile.z);
    let mouths = world.map.cave_openings_at(tile.x, tile.y)
        .filter(|m| m.threshold == tile).collect::<Vec<_>>();
    let open = !mouths.is_empty();
    let roof = if open { None } else { ceiling.map(f32::from) };
    let tint = if flooded { [0.12, 0.32, 0.43] } else if open { [0.41, 0.37, 0.32] } else { [0.31, 0.28, 0.25] };
    let wall = if open { [0.39, 0.35, 0.30] } else { [0.30, 0.27, 0.25] };
    let stone = [0.26, 0.23, 0.21];
    out.set_anchor(x + 0.5, z + 0.5);
    let pos = |[u, v]: [f32; 2], height: f32| [x + u, height, z + v];
    let surface = |[u, v]: [f32; 2]| carved_height(world, carve, x + u, z + v);
    let center = pos([0.5, 0.5], floor);
    let mut edges = Vec::with_capacity(4);

    for (side, (direction, a, b)) in EDGES.into_iter().enumerate() {
        let outside = mouths.iter().any(|m| m.direction == (-direction.0, -direction.1));
        let neighbor = gallery_neighbor(section, tile, ceiling, direction);
        let edge_y = |p| {
            if outside { surface(p) } else { neighbor.map_or(floor, |(next, _)| (floor + f32::from(next.z)) * 0.5) }
        };
        let underside = |p| match (roof, neighbor) {
            (Some(h), Some((_, Some(other)))) => (h + f32::from(other)) * 0.5,
            (Some(h), _) => h,
            (None, _) => surface(p),
        };
        let feet = [pos(a, edge_y(a)), pos(b, edge_y(b))];
        let cap = [pos(a, underside(a).max(feet[0][1])), pos(b, underside(b).max(feet[1][1]))];
        edges.push((feet, cap));
        cave_face(out, [center, feet[0], feet[1]], tint, light);
        if let Some(h) = roof {
            cave_face(out, [pos([0.5, 0.5], h), cap[1], cap[0]], stone, light);
        }
        if outside {
            continue;
        }
        if let Some((next, _)) = neighbor {
            // A roof ending at the open ground is a slab of rock above the opening: an edge and a top.
            let next_sky = matches!(section.get(&next), Some(None));
            // ...but only where a tunnel really goes on behind the lip.
            if roof.is_some() && next_sky && portals.contains(&(tile, direction)) {
                // The rock face over the opening reaches up to the hillside it is cut from.
                let hill = |p: [f32; 2]| ground_height(world.seed, x + p[0], z + p[1]);
                let [u, v] = [pos(a, hill(a).max(cap[0][1] + LINTEL)), pos(b, hill(b).max(cap[1][1] + LINTEL))];
                // (outer rock, lit by the open sky whatever the dark inside)
                cave_face(out, [cap[1], cap[0], u], PORTAL_ROCK, 1.0);
                cave_face(out, [cap[1], u, v], PORTAL_ROCK, 1.0);
            }
            continue;
        }

        // Break the retaining face into rock facets. Edge vertices stay at the terrain seam.
        let random = alaz_sim::rng::hash2(world.seed ^ 0x4E21, tile.x, tile.y).rotate_right(side as u32 * 13);
        let along = 0.35 + (random & 255) as f32 / 850.0;
        let middle = |outward: f32, y: f32| {
            let u = a[0] + (b[0] - a[0]) * along + direction.0 as f32 * outward;
            let v = a[1] + (b[1] - a[1]) * along + direction.1 as f32 * outward;
            pos([u, v], y)
        };
        let foot_y = feet[0][1] + along * (feet[1][1] - feet[0][1]);
        let cap_y = cap[0][1] + along * (cap[1][1] - cap[0][1]);
        let ridge = middle(0.09, foot_y + (cap_y - foot_y) * 0.46);
        if light < 0.6 && let Some(ore) = world.natural_cave_ore_at(CaveTile { x: tile.x + direction.0, y: tile.y + direction.1, z: tile.z }) {
            let start = out.len();
            for n in 0..3 {
                let c = middle(-0.04, foot_y + (cap_y - foot_y) * (0.38 + n as f32 * 0.13));
                let [u, v] = [c[0] + (b[0] - a[0]) * (n - 1) as f32 * 0.17, c[2] + (b[1] - a[1]) * (n - 1) as f32 * 0.17];
                nugget(out, [u, c[1], v], 0.09, ore, random as u32 ^ n as u32);
            }
            mark_cave_geometry(&mut out.verts[start..], light);
            out.set_anchor(x + 0.5, z + 0.5);
        }
        let rim = if open {
            let rim = middle(-0.12 - along * 0.17, (cap_y - 0.08).max(foot_y));
            cave_face(out, [cap[0], cap[1], rim], [0.45, 0.41, 0.36], light);
            rim
        } else {
            middle(0.0, cap_y)
        };
        for (triangle, color) in [
            ([feet[0], feet[1], ridge], wall),
            ([feet[1], cap[1], ridge], tint),
            ([cap[1], rim, ridge], wall),
            ([rim, cap[0], ridge], tint),
            ([cap[0], feet[0], ridge], stone),
        ] {
            cave_face(out, triangle, color, light);
        }
    }

    for n in 0..4 {
        let (feet, caps) = edges[n];
        let (next, next_caps) = edges[(n + 1) % 4];
        if feet[1][1] != next[0][1] {
            cave_face(out, [center, feet[1], next[0]], tint, light);
        }
        if let Some(h) = roof && caps[1][1] != next_caps[0][1] {
            cave_face(out, [pos([0.5, 0.5], h), next_caps[0], caps[1]], stone, light);
        }
    }
}

struct GalleryTile {
    tile: CaveTile,
    ceiling: Option<i16>,
    light: f32,
    flooded: bool,
}

pub(crate) fn cave_daylight(world: &World, section: &CaveSection) -> BTreeMap<CaveTile, f32> {
    let mut open = VecDeque::new();
    let mut light = BTreeMap::new();
    for &tile in section.keys() {
        if world.natural_cave_exit_at(tile).is_some() {
            light.insert(tile, 1.0);
            open.push_back((tile, 0));
        }
    }
    while let Some((tile, steps)) = open.pop_front() {
        let next_steps = steps + 1;
        if next_steps >= 4 {
            continue;
        }
        for direction in [(0, 1), (1, 0), (0, -1), (-1, 0)] {
            if let Some((next, _)) = gallery_neighbor(section, tile, section[&tile], direction)
                && let std::collections::btree_map::Entry::Vacant(entry) = light.entry(next) {
                let intensity = 1.0 - next_steps as f32 / 4.0;
                entry.insert(intensity * intensity);
                open.push_back((next, next_steps));
            }
        }
    }
    light
}

fn mark_cave_geometry(vertices: &mut [Vertex], light: f32) {
    for vertex in vertices {
        vertex.kind = 1000.0;
        vertex.uv[0] = -2.0 - light;
    }
}

#[cfg(test)]
fn build_scene(world: &World, section: &CaveSection, light: &BTreeMap<CaveTile, f32>, flooded: &BTreeSet<CaveTile>, portals: bool) -> Vec<Vertex> {
    build_scene_with(world, &real_mouths(world), section, light, flooded, portals)
}

#[cfg(test)]
fn build_scene_with(world: &World, mouths: &MouthSet, section: &CaveSection, light: &BTreeMap<CaveTile, f32>, flooded: &BTreeSet<CaveTile>, portals: bool) -> Vec<Vertex> {
    let carve = Arc::new(entrance_carve_with(world, mouths, section));
    let mut job = CaveMeshJob::new(Arc::new(mouths.clone()), Arc::new(section.clone()), Arc::new(light.clone()), flooded.clone(), carve, portals);
    loop {
        if let Some(vertices) = job.step(world, None) {
            return vertices;
        }
    }
}

/// `build_scene_with` in slices: some gallery tiles at a time, so a frame can spend a few milliseconds on it and carry on
/// next frame (the whole view of a big map takes over a hundred milliseconds).
pub(crate) struct CaveMeshJob {
    section: Arc<CaveSection>,
    tiles: Vec<(CaveTile, Option<i16>)>,
    next: usize,
    light: Arc<BTreeMap<CaveTile, f32>>,
    flooded: BTreeSet<CaveTile>,
    carve: Arc<EntranceCarve>,
    portal_set: PortalEdges,
    portal_tiles: BTreeSet<(i32, i32)>,
    mouths: Arc<MouthSet>,
    portals: bool,
    out: Mesh,
}

impl CaveMeshJob {
    pub(crate) fn new(mouths: Arc<MouthSet>, section: Arc<CaveSection>, light: Arc<BTreeMap<CaveTile, f32>>, flooded: BTreeSet<CaveTile>, carve: Arc<EntranceCarve>, portals: bool) -> CaveMeshJob {
        let portal_set = portal_edges_with(&mouths, &section);
        let portal_tiles = portal_set.iter().map(|(tile, _)| (tile.x, tile.y)).collect();
        let tiles = section.iter().map(|(&tile, &ceiling)| (tile, ceiling)).collect();
        CaveMeshJob { section, tiles, next: 0, light, flooded, carve, portal_set, portal_tiles, mouths, portals, out: Mesh::new() }
    }

    /// Builds tiles until `budget` is spent (None: to the end). Returns the vertices once every tile is done.
    pub(crate) fn step(&mut self, world: &World, budget: Option<std::time::Duration>) -> Option<Vec<Vertex>> {
        let started = std::time::Instant::now();
        while self.next < self.tiles.len() {
            let (tile, ceiling) = self.tiles[self.next];
            self.next += 1;
            let light = self.light.get(&tile).copied().unwrap_or(0.0);
            let from = self.out.len();
            push_gallery_tile(&mut self.out, world, &self.section, &self.carve, &self.portal_set, GalleryTile { tile, ceiling, light, flooded: self.flooded.contains(&tile) });
            if world.natural_cave_rubble_at(tile) {
                let start = self.out.len();
                let (x, z) = (tile.x as f32, tile.y as f32);
                for k in 0..7 {
                    let u = |salt| unit(world.seed, tile.x, tile.y, salt + 7 * k);
                    let radius = 0.14 + 0.17 * u(30);
                    let y = f32::from(tile.z) + if k < 4 { 0.12 } else { 0.30 };
                    rock(&mut self.out, [x + 0.22 + 0.56 * u(31), y, z + 0.22 + 0.56 * u(32)],
                        [radius, radius * 0.86, radius], [0.38, 0.32, 0.26], (tile.x * 31 + tile.y * 17 + k) as u32);
                }
                mark_cave_geometry(&mut self.out.verts[start..], light);
            }
            // Nothing of the gallery shows above the hillside: a face that would poke out is pressed down just under the ground.
            // (The rock of a portal is the one thing that stands proud: its lintel is the hillside's edge over the opening.)
            for v in &mut self.out.verts[from..] {
                if self.portal_tiles.contains(&(v.pos[0].floor() as i32, v.pos[2].floor() as i32)) {
                    continue;
                }
                let ground = carved_height(world, &self.carve, v.pos[0], v.pos[2]);
                v.pos[1] = v.pos[1].min(ground - 0.03);
            }
            if budget.is_some_and(|b| started.elapsed() >= b) && self.next < self.tiles.len() {
                return None;
            }
        }
        if self.portals {
            push_portals(&mut self.out, world, &self.mouths, &self.section, &self.portal_set);
        }
        Some(std::mem::take(&mut self.out.verts))
    }
}

/// A burning torch held at (x, z): a stick and a flame that flickers and shrinks as it burns down. `frac` is the
/// share of the light left (0..1; below 0.2 the flame is low).
pub(crate) fn push_torch(out: &mut Mesh, x: f32, z: f32, secs: f32, frac: f32) {
    out.set_anchor(x, z);
    limb(out, [x, 1.0, z], [x, 1.42, z], 0.03, 0.026, [0.30, 0.20, 0.12], 5);
    if frac <= 0.0 {
        // burnt out: a dark head
        sphere(out, [x, 1.44, z], [0.04; 3], [0.1, 0.08, 0.07], 5, 3, 0.0, 1);
        return;
    }
    let low = (frac / 0.2).min(1.0);
    let flick = 1.0 + 0.12 * (secs * 17.0).dsin() + 0.08 * (secs * 29.0).dsin();
    let r = (0.05 + 0.04 * low) * flick;
    lamp(out, [x, 1.50 + 0.03 * (secs * 11.0).dsin(), z], [r, r * 1.7, r], [1.0, 0.62, 0.20], 2, 1.0);
    lamp(out, [x, 1.48, z], [r * 0.55, r, r * 0.55], [1.0, 0.92, 0.55], 3, 1.0);
}

#[cfg(test)]
mod tests {
    use super::*;
    use alaz_sim::map::tag_seed_natural;

    #[test]
    fn a_portal_stands_between_two_jambs_and_is_lit_by_the_sky() {
        let world = World::with_size(tag_seed_natural(4, 256), 256, 256);
        let tile = world.map.natural_cave_mouth(38, 230).unwrap().threshold;
        let section = collect_cave_entrances(&world, (tile.x - 2, tile.y - 2, tile.x + 3, tile.y + 3));
        let edges = portal_edges(&world, &section);
        assert!(!edges.is_empty());
        let light = cave_daylight(&world, &section);
        let bare = build_scene(&world, &section, &light, &BTreeSet::new(), false);
        let full = build_scene(&world, &section, &light, &BTreeSet::new(), true);
        assert!(full.len() > bare.len());
        // everything added is outer rock: full daylight, and not brown
        for v in &full[bare.len()..] {
            assert_eq!(v.uv[0], -3.0);
            assert!(v.color[2] > 0.25 && v.color[0] - v.color[2] < 0.05);
        }
    }

    #[test]
    fn a_mouth_with_an_open_landing_gets_a_free_standing_arch() {
        // some mouth in some small world opens straight onto open ground, with no roof to hang a portal on
        let (world, mouth, section) = (1..60u64)
            .find_map(|seed| {
                let world = World::with_size(alaz_sim::map::tag_seed_new_world(seed, 128), 128, 128);
                (0..world.nodes.len() as u32).filter_map(|i| world.natural_mouth(i)).find_map(|m| {
                    let t = m.threshold;
                    let section = collect_cave_entrances(&world, (t.x - 6, t.y - 6, t.x + 7, t.y + 7));
                    let open_landing = section.get(&m.landing).is_some_and(Option::is_none);
                    (open_landing && portal_edges(&world, &section).is_empty()).then(|| (world.clone(), m, section))
                })
            })
            .expect("a mouth with an open landing");
        let t = mouth.threshold;
        let light = cave_daylight(&world, &section);
        let bare = build_scene(&world, &section, &light, &BTreeSet::new(), false);
        let full = build_scene(&world, &section, &light, &BTreeSet::new(), true);
        assert!(full.len() > bare.len());
        // the arch stands on the threshold floor and reaches over the opening
        let (low, high) = full[bare.len()..].iter().fold((f32::MAX, f32::MIN), |(l, h), v| (l.min(v.pos[1]), h.max(v.pos[1])));
        assert!(low < f32::from(t.z) + 0.5 && high > f32::from(t.z) + 2.0, "arch spans {low}..{high}");
        let ground = ground_height(world.seed, t.x as f32 + 0.5 + mouth.direction.0 as f32 * 0.5, t.y as f32 + 0.5 + mouth.direction.1 as f32 * 0.5);
        assert!(high > ground + 0.3, "arch top {high} is hidden by the hill at {ground}");
    }

    #[test]
    fn natural_portals_join_the_surface_and_show_the_gallery() {
        for (seed, (tx, ty)) in [(4, (38, 230)), (42, (222, 150))] {
            let world = World::with_size(tag_seed_natural(seed, 256), 256, 256);
            let mouth = world.map.natural_cave_mouth(tx, ty).unwrap();
            let tile = mouth.threshold;
            let section = collect_cave_entrances(&world, (tile.x - 2, tile.y - 2, tile.x + 3, tile.y + 3));
            let light = cave_daylight(&world, &section);
            let mesh = build_scene(&world, &section, &light, &BTreeSet::new(), false);
            // Open ground is not built: the hillside itself is lowered to the mouth's floor...
            let carve = entrance_carve(&world, &section);
            assert!(!carve.is_empty());
            let base = alaz_sim::drawn_elevation_mm(world.seed, tile.x, tile.y) as f32 / 1000.0;
            let carved = carved_height(&world, &carve, tile.x as f32, tile.y as f32);
            assert!(carved <= base);
            // ...and no rock of the gallery stands above that ground by more than the lintel slab.
            assert!(!mesh.is_empty());
            for v in &mesh {
                let ground = carved_height(&world, &carve, v.pos[0], v.pos[2]);
                assert!(v.pos[1] <= ground + LINTEL + 0.05, "vertex {:?} stands {} above the ground", v.pos, v.pos[1] - ground);
            }
        }
    }
    #[test]
    fn work_spread_over_frames_gives_the_same_scene_as_work_done_at_once() {
        let world = World::with_size(tag_seed_natural(4, 256), 256, 256);
        let tile = world.map.natural_cave_mouth(38, 230).unwrap().threshold;
        let bounds = (tile.x - 8, tile.y - 8, tile.x + 9, tile.y + 9);
        let whole = collect_cave_entrances(&world, bounds);
        assert!(!whole.is_empty());
        // a budget of nothing: every call does one row and stops
        let mut scan = EntranceScan::new(&world, bounds);
        let mut calls = 0;
        let sliced = loop {
            calls += 1;
            if let Some(section) = scan.step(&world, Some(std::time::Duration::ZERO)) {
                break section;
            }
        };
        assert!(calls > 1, "the scan was not cut into slices");
        assert_eq!(sliced, whole);

        let light = cave_daylight(&world, &whole);
        let mouths = Arc::new(real_mouths(&world));
        let at_once = build_scene_with(&world, &mouths, &whole, &light, &BTreeSet::new(), true);
        let carve = Arc::new(entrance_carve_with(&world, &mouths, &whole));
        let mut job = CaveMeshJob::new(Arc::clone(&mouths), Arc::new(whole), Arc::new(light), BTreeSet::new(), carve, true);
        let mut calls = 0;
        let in_slices = loop {
            calls += 1;
            if let Some(vertices) = job.step(&world, Some(std::time::Duration::ZERO)) {
                break vertices;
            }
        };
        assert!(calls > 1, "the mesh was not cut into slices");
        assert_eq!(in_slices.len(), at_once.len());
        assert!(in_slices.iter().zip(&at_once).all(|(a, b)| a.pos == b.pos));
    }

}
