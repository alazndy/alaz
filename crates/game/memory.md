# game: game loop, menus, saves and platform glue

## Status
42 source files.

## Decisions
- The surface map is remembered by the game crate only; no sim or protocol change.

## Open work
- Settings, fullscreen and music not checked by ear or in a real fullscreen window.

## Change log
[2026-12-21] [Claude]: created folder memory (trial). Facts copied from the root `memory.md`; imports checked in Cargo.toml.
[2026-12-22] [Claude]: The night loop: `night_runs` decides, at most 25 ms of ticks a frame (`NIGHT_FRAME`), no autosave while asleep. Sleep button, panel and dimmed picture in `hud.rs`; seen only by UI tests, not on a screen.
