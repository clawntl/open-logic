# Open Logic

Rust + egui logic analyser app, AGPL-3.0-or-later.

- `src/devices/fx2.rs` driver for the bundled firmware (`firmware/fx2la.ihx`); `demo.rs` simulated device
- `src/session.rs` capture thread (modes, trigger); `src/capture.rs` edge storage
- `src/app.rs` capture page (Saleae Logic 2 look: keep it); `src/app/pages.rs` header and Device & Firmware page (CAN Bench look)
- `src/app/sessions.rs` session tabs (the one on screen lives in `App`'s own fields)
- `src/analyzers.rs` analyzer trait and list (empty so far); `src/app/analyzers.rs` its page
- `src/update.rs` in-app updates (picks release files by how their names end); `src/app/updates.rs` its window
- `src/theme.rs` every colour, light and dark; settings live in the user's config folder
- `fx2-firmware/` may hold a checkout of the firmware repository (ignored by git)

Build `cargo build --release --locked`; test `cargo test --release`.
Hardware tests, analyser connected and other programs closed: `cargo test --release hw_ -- --ignored --test-threads=1`.
See a UI change: `open-logic --screenshot out.png` with `--dark`/`--light`, `--firmware`, `--analyzers`, `--updates`, `--from-0`/`--from-1`, `--start` (starts a capture).

Release: write it under Unreleased in CHANGELOG.md, then Actions → Release → Run workflow.

- Never write the analyser's EEPROM. Protocol changes are made in the firmware repository first
- A capture ends with one short transfer; send discard (STOP, value 1) before queueing reads
- Opening the analyser and USB work never run on the UI thread
- The first analyzers were removed on purpose (tag `with-analyzers`); new ones go in `src/analyzers/`
