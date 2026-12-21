## Purpose
The relay that passes lockstep traffic between players behind NAT. Has its own TLS.
## Rules
- Its DNS record must be "DNS only" (no Cloudflare proxy): the proxy does not pass the relay's own TLS on 443.
- Upload and room limits live in `limits.rs`. Change them with a test.
- Deploy steps are in `packaging/relay/RUNBOOK.md`.
## Allowed imports
`alaz-relay-proto` only (checked in Cargo.toml).
## Parent link
[../../memory.md](../../memory.md)
