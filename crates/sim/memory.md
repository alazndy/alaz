# sim: deterministic simulation core

## Status
33 source files. Save format 34. `PROTOCOL` is 7.

## Decisions
- Cave voxels come from the world seed and surface height; saves keep only changes (excavation, rubble).
- Worlds above the eager line (4096 x 4096 tiles) are made in chunks; lowering the line breaks old saves and needs a new seed tag.

## Open work
- Body and traits (`docs/design/body-and-traits.md`): 1a and 1b done (death causes, arm and leg breaks, random traits, heat, snake, bad berry). Balance numbers not measured by play.
- Not checked: that no other file uses floats in simulation paths (counted by name only).

## Change log
[2026-12-21] [Claude]: created folder memory (trial). Facts copied from the root `memory.md`; imports checked in Cargo.toml.
[2026-12-22] [Claude Kaira]: All health loss goes through `Agent::hurt`. Format 34 = format-33 payload + one `BodyState` per agent; a new field in `BodyState` changes the format.
