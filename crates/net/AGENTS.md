## Purpose
Networking for lockstep: direct connections and the relay client.
## Rules
- `PROTOCOL` (`lib.rs`) must change when old and new builds cannot join each other.
- Direct and relayed connections share player ownership and world generation checks. Do not fork them.
- Tests that start a relay live in `relay_tests.rs`.
## Allowed imports
`alaz-sim`, `alaz-relay-proto`, `alaz-relay` (checked in Cargo.toml).
## Parent link
[../../memory.md](../../memory.md)
