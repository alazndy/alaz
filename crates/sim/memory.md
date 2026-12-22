# sim: deterministic simulation core

## Status
33 source files. Save format 36. `PROTOCOL` is 10.

## Decisions
- Pictures use `drawn_elevation_mm` (water flat at 0); the simulation uses `elevation_mm`. Old worlds keep their cave shapes.
- Every new `ItemKind` needs a new `FORMAT_VERSION`: the state hash covers every item slot. Keep a fixture from the old build in `testdata/`.
- Cave voxels come from the world seed and surface height; saves keep only changes (excavation, rubble).
- Worlds above the eager line (4096 x 4096 tiles) are made in chunks; lowering the line breaks old saves and needs a new seed tag.

## Open work
- Body and traits (`docs/design/body-and-traits.md`): All phases done (1a, 1b, 2a, 2b, 3). None of them is playtested. Balance numbers not measured by play.
- Not checked: that no other file uses floats in simulation paths (counted by name only).

## Change log
[2026-12-21] [Claude]: created folder memory (trial). Facts copied from the root `memory.md`; imports checked in Cargo.toml.
[2026-12-22] [Claude Kaira]: All health loss goes through `Agent::hurt`. Format 34 = format-33 payload + one `BodyState` per agent; a new field in `BodyState` changes the format.
