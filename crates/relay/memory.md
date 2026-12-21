# relay: public relay server

## Status
7 source files. Runs on the home server on the Tailscale address only.

## Decisions
- The domain is `alazlab.com`; `relay.alazlab.com` has no record yet (checked 2026-11-24).

## Open work
- Who issues the TLS certificate is unknown. Whether the router forwards 443 and 80 is unknown.

## Change log
[2026-12-21] [Claude]: created folder memory (trial). Facts copied from the root `memory.md`; imports checked in Cargo.toml.
