# sim: deterministic simulation core

## Status
33 source files. Save format 33. `PROTOCOL` is 5.

## Decisions
- Cave voxels come from the world seed and surface height; saves keep only changes (excavation, rubble).
- Worlds above the eager line (4096 x 4096 tiles) are made in chunks; lowering the line breaks old saves and needs a new seed tag.

## Open work
- Body and traits phase 1: skeleton only (`body.rs`, `traits.rs`), waits for user approval of `docs/design/body-and-traits.md`.
- Not checked: that no other file uses floats in simulation paths (counted by name only).

## Change log
[2026-12-21] [Claude]: created folder memory (trial). Facts copied from the root `memory.md`; imports checked in Cargo.toml.
