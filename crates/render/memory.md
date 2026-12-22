# render: wgpu renderer and meshes

## Status
35 source files.

## Decisions
- Cave floor selection is kept exact when meshes are cached; only changed height regions are uploaded.

## Open work
- Gait, drinking and evolution animation not checked in a real window (see root memory).

## Change log
[2026-12-21] [Claude]: created folder memory (trial). Facts copied from the root `memory.md`; imports checked in Cargo.toml.
[2026-12-22] [Claude]: A sleeper lies on the back (`lie_down` in `mesh/bodies.rs`, `BodyJob::asleep`). Not seen in a picture yet; `lineup` mode `sleep` shows it.
