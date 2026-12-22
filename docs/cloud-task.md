# Cloud session task (2026-12-22)

The user approved this. Work on branch `feat/sleep`. Do not push or merge to `main`. No force push.
Read first: `memory.md`, `AGENTS.md` and `memory.md` of each folder you touch (`.folder-memory` lists them).

## 1. Implement sleep
Spec: `docs/design/sleep-and-shelter.md` (Turkish, approved). No sleeping in the open.
- First measure how fast the night can run (ticks per second of `World::step`). Target: night under 30 s. Report the number.
- Before you change the save format, write `crates/sim/testdata/format_36.alz` with the old build. Test that it loads.
- New save format 37, `PROTOCOL` 11.
- Write tests first. Run `cargo test --workspace`. Update the memory files. Commit and push.

## 2. Design documents only (no code)
Write one short document each in `docs/design/`, in plain Turkish. The user approves them before any code.
1. Walking feel and animation.
2. Character design (see `docs/design/game-review.md`).
3. Animal variety.
4. Terrain shaping **for everything**: flattening, digging, mining and going down, routing water.
   Say what changes in save, network, water and caves. Split it into small deliveries.

## Report
In the last message, in Turkish: what is done, what is not, test results, and what needs a screen check.
You cannot check pictures there. The user's saves are not in the repository.
