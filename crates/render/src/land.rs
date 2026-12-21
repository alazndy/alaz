//! What the chunk builders read of the world. A worker that outlives the frame cannot borrow the world (the game
//! changes it between frames), so a chunk is built from a `ChunkSnapshot`: a copy of the little the builders look at.
//! `World` implements the same trait, so the snapshot's meshes can be checked against the world's own.

use alaz_sim::cave_terrain::CaveMouth;
use alaz_sim::world::Node;
use alaz_sim::{ItemKind, NodeKind, Terrain, World};
use std::collections::HashMap;

pub(crate) trait Land {
    fn seed(&self) -> u64;
    fn terrain(&self, tx: i32, ty: i32) -> Option<Terrain>;
    fn water_within(&self, tx: i32, ty: i32, r: i32) -> bool {
        (-r..=r).any(|dy| (-r..=r).any(|dx| self.terrain(tx + dx, ty + dy) == Some(Terrain::Water)))
    }
    fn has_seen(&self, k: ItemKind) -> bool;
    fn cave_mouth(&self, tx: i32, ty: i32) -> Option<CaveMouth>;
    /// Calls `f` for every live node inside the tile rectangle `[x0, x1) x [y0, y1)`.
    fn each_node(&self, rect: (i32, i32, i32, i32), f: &mut dyn FnMut(&Node));
}

impl Land for World {
    fn seed(&self) -> u64 {
        self.seed
    }
    fn terrain(&self, tx: i32, ty: i32) -> Option<Terrain> {
        self.map.terrain(tx, ty)
    }
    fn water_within(&self, tx: i32, ty: i32, r: i32) -> bool {
        self.map.water_within(tx, ty, r)
    }
    fn has_seen(&self, k: ItemKind) -> bool {
        World::has_seen(self, k)
    }
    fn cave_mouth(&self, tx: i32, ty: i32) -> Option<CaveMouth> {
        self.map.natural_cave_mouth(tx, ty)
    }
    fn each_node(&self, (x0, y0, x1, y1): (i32, i32, i32, i32), f: &mut dyn FnMut(&Node)) {
        self.nodes_in(x0, y0, x1, y1).for_each(f);
    }
}

/// Tiles around the chunk that the builders look at (edge blending looks one tile out, the water test one more).
const APRON: i32 = 3;

/// A chunk's worth of the world, copied: the ground in and around its tiles, its nodes and what they need to be drawn.
pub(crate) struct ChunkSnapshot {
    seed: u64,
    /// The tile rectangle `[x0, x1) x [y0, y1)` of the chunk.
    rect: (i32, i32, i32, i32),
    /// Ground of the rectangle grown by `APRON`, row by row (None: off the map).
    tiles: Vec<Option<Terrain>>,
    nodes: Vec<Node>,
    mouths: HashMap<(i32, i32), Option<CaveMouth>>,
    seen: (u128, u128),
    /// Perception level, and the stamp of the region's nodes, at the time of the copy.
    pub(crate) level: u8,
    pub(crate) stamp: (u64, u64),
}

impl ChunkSnapshot {
    pub(crate) fn take(world: &World, rect: (i32, i32, i32, i32)) -> ChunkSnapshot {
        let (x0, y0, x1, y1) = rect;
        let mut tiles = Vec::with_capacity(((x1 - x0 + 2 * APRON) * (y1 - y0 + 2 * APRON)) as usize);
        for ty in y0 - APRON..y1 + APRON {
            for tx in x0 - APRON..x1 + APRON {
                tiles.push(world.map.terrain(tx, ty));
            }
        }
        let mut nodes = Vec::new();
        world.each_node(rect, &mut |n| nodes.push(n.clone()));
        let mouths = nodes.iter().filter(|n| n.kind == NodeKind::CaveMouth).map(|n| ((n.tx, n.ty), world.map.natural_cave_mouth(n.tx, n.ty))).collect();
        ChunkSnapshot { seed: world.seed, rect, tiles, nodes, mouths, seen: world.seen_bits(), level: world.perception_level(), stamp: world.node_stamp(x0, y0) }
    }
    pub(crate) fn seen_bits(&self) -> (u128, u128) {
        self.seen
    }
}

impl Land for ChunkSnapshot {
    fn seed(&self) -> u64 {
        self.seed
    }
    fn terrain(&self, tx: i32, ty: i32) -> Option<Terrain> {
        let (x0, y0, x1, y1) = self.rect;
        let (w, h) = (x1 - x0 + 2 * APRON, y1 - y0 + 2 * APRON);
        let (dx, dy) = (tx - (x0 - APRON), ty - (y0 - APRON));
        // a builder reaching past the copy is a bug in `APRON`: the equality test over real worlds is what catches it
        debug_assert!(dx >= 0 && dy >= 0 && dx < w && dy < h, "tile ({tx}, {ty}) is outside the copy of chunk {:?}", self.rect);
        if dx < 0 || dy < 0 || dx >= w || dy >= h {
            return None;
        }
        self.tiles[(dy * w + dx) as usize]
    }
    fn has_seen(&self, k: ItemKind) -> bool {
        let i = k as u32;
        if i < 128 {
            self.seen.0 & (1u128 << i) != 0
        } else {
            self.seen.1 & (1u128 << (i - 128)) != 0
        }
    }
    fn cave_mouth(&self, tx: i32, ty: i32) -> Option<CaveMouth> {
        self.mouths.get(&(tx, ty)).copied().flatten()
    }
    fn each_node(&self, rect: (i32, i32, i32, i32), f: &mut dyn FnMut(&Node)) {
        debug_assert_eq!(rect, self.rect, "a snapshot holds the nodes of its own chunk only");
        self.nodes.iter().for_each(f);
    }
}
