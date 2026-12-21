## Purpose
The binary: start screen, settings, map UI, update screen, save files, input.
## Rules
- Tests must not touch the player's data. Under `cfg!(test)` the save dir is a temp dir unless `ALAZ_SAVE_DIR` is set.
- `ui.cfg` is written as a whole by `save_cfg`. Add a key there, not a second writer.
- The update screen installs only after a button press and a matching `SHA256SUMS`. No update from a running game.
## Allowed imports
`alaz-sim`, `alaz-render`, `alaz-net`, `alaz-feedback`, `alaz-updater` (checked in Cargo.toml).
## Parent link
[../../memory.md](../../memory.md)
