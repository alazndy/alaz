## Purpose
The game world: positions, terrain, caves, rivers, agents, saves. Same inputs give same results on every peer (lockstep).
## Rules
- Positions are fixed-point integers (1 unit = 1 mm). Do not add floats to simulation logic (floats exist only in `debug.rs` and 3 places in `world.rs`).
- Water and rivers use integer math only, so every peer gets the same result.
- New `ItemKind` values go at the end. Keep seed tags and resource node order stable so old saves load.
- A change that old and new builds cannot share needs a `PROTOCOL` bump (`crates/net/src/lib.rs`).
## Allowed imports
No `alaz-*` crates (checked in Cargo.toml). Never import render, net or game.
## Parent link
[../../memory.md](../../memory.md)
