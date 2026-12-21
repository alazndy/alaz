## Purpose
Draws the sim state: terrain meshes, bodies, animals, evolution stages.
## Rules
- Read the sim; never change it.
- Animal and body poses follow one foot phase (`push_quad`). Planted feet must keep pace with the ground.
- Check pictures with `ALAZ_SHOT`; a headless run does not prove it looks right.
## Allowed imports
`alaz-sim` only (checked in Cargo.toml).
## Parent link
[../../memory.md](../../memory.md)
