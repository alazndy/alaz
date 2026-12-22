# net: lockstep multiplayer, direct and relayed

## Status
6 source files. `PROTOCOL` is 11 (unreleased).

## Decisions
- Backpacks changed item codes, so older builds cannot read newer saves or join.

## Open work
- A public relay is not running; the home server relay is tailnet-only (see root memory).

## Change log
[2026-12-21] [Claude]: created folder memory (trial). Facts copied from the root `memory.md`; imports checked in Cargo.toml.
[2026-12-22] [Claude]: `Host::player_agents` names the connected players, so the host knows when all of them sleep.
