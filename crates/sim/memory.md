# sim: deterministic simulation core

## Status
35 source files. Save format 37. `PROTOCOL` is 11.

## Decisions
- Pictures use `drawn_elevation_mm` (water flat at 0); the simulation uses `elevation_mm`. Old worlds keep their cave shapes.
- Every new `ItemKind` needs a new `FORMAT_VERSION`: the state hash covers every item slot. Keep a fixture from the old build in `testdata/`.
- Cave voxels come from the world seed and surface height; saves keep only changes (excavation, rubble).
- Worlds above the eager line (4096 x 4096 tiles) are made in chunks; lowering the line breaks old saves and needs a new seed tag.

- Sleep (`sleep.rs`): the night is never skipped; the clock's owner (solo game or host) runs `NIGHT_SPEED` = 24 times the ticks while every connected player sleeps. The sim only answers `all_asleep(players)`; the caller names the players, because the body of someone who left stays in the world.
- Sleep happens within the warm radius of a shelter or a burning building (nobody can stand inside a shelter's footprint). By a fire the rest is half as fast and stops at half a day awake. Any harm, any command but letting go of sprint, 06:00, or a dead fire wakes.
- Formats before 37 load with everyone rested. Upgrade tests compare with `save::assert_same_but_rested`.

## Open work
- Sleep: not playtested. A fire holds at most 40,000 ticks of fuel and starts with 20,000, so an unfed fire goes out during the night and wakes the sleeper.
- Body and traits (`docs/design/body-and-traits.md`): All phases done (1a, 1b, 2a, 2b, 3). None of them is playtested. Balance numbers not measured by play.
- Not checked: that no other file uses floats in simulation paths (counted by name only).

## Change log
[2026-12-21] [Claude]: created folder memory (trial). Facts copied from the root `memory.md`; imports checked in Cargo.toml.
[2026-12-22] [Claude Kaira]: All health loss goes through `Agent::hurt`. Format 34 = format-33 payload + one `BodyState` per agent; a new field in `BodyState` changes the format.
[2026-12-22] [Claude]: Sleep and tiredness; format 37 = format 36 + one `SleepState` per agent. Fixture `format_36.alz` written by the old build. Measured (release, 4 cores): 24,500 to 63,000 ticks/s, so speed is no limit for the night (`night_speed`, ignored test).
