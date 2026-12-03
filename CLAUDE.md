# Open Logic

Rust + egui logic analyser app, AGPL-3.0-or-later.

- `src/devices/fx2.rs` driver for the bundled firmware (`firmware/fx2la.ihx`); `demo.rs` simulated device
- `src/session.rs` capture thread (modes, trigger); `src/capture.rs` edge storage
- `src/app.rs` capture page (Saleae Logic 2 look: keep it); `src/app/pages.rs` header and Device & Firmware page (CAN Bench look)
- `src/theme.rs` every colour, light and dark; settings live in the user's config folder
- `fx2-firmware/` may hold a checkout of the firmware repository (ignored by git)

Build `cargo build --release --locked`; test `cargo test --release`.
Hardware tests, analyser connected and other programs closed: `cargo test --release -- --ignored --test-threads=1`.
See a UI change: `open-logic --screenshot out.png` with `--dark`/`--light`, `--firmware`, `--start` (starts a capture).

- Never write the analyser's EEPROM. Protocol changes are made in the firmware repository first
- A capture ends with one short transfer; send discard (STOP, value 1) before queueing reads
- Opening the analyser and USB work never run on the UI thread
- Analyzers were removed on purpose; the old code is at tag `with-analyzers`
