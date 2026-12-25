# Open Logic

Rust + egui logic analyser app, AGPL-3.0-or-later.

- `src/devices/fx2.rs` driver for the bundled firmware (`firmware/fx2la.ihx`); `demo.rs` simulated device
- `src/session.rs` capture thread (modes, trigger); `src/capture.rs` edge storage
- `src/app.rs` the window's state and what it does. Pages: `src/app/capture.rs` (tools, File menu, panel) with `graph.rs` (Saleae Logic 2 layout: names at the left, time on top, one lane per channel; keep it) and `panel.rs` (setup, measurements); `analysers.rs`; `device.rs`; `shell.rs` (list of pages, Start button, status bar, Settings, updates)
- `src/app/sessions.rs` sessions, listed at the left (the one on screen lives in `App`'s own fields)
- `src/app/workspace.rs` workspaces and what is restored at start
- `src/analysers.rs` decoder trait, results and the list of analysers; `src/analysers/signal.rs` how decoders read a capture while it runs; decoders and their helpers (`common.rs`, `serial.rs` characters, `i2c.rs`/`spi.rs` events, `hdr.rs` I3C's HDR modes, `halves.rs`, `testing.rs` signals for tests) in `src/analysers/`; `src/app/analysers.rs` page and graph results
- The look comes from tidy-ui (https://github.com/clawntl/tidy-kit): no colours, fonts or frames of its own in the pages, a test checks it. `src/look.rs` has what the kit lacks, `src/ink.rs` only the colours of channels and ranges
- Sunk (`groove`, `well`) holds a value or a choice, raised is there to press, blue marks what is chosen and the one main action, green is only for dots that say something works
- `src/settings.rs` `settings.json` in the user's config folder; takes over the one-word files of 0.1
- `tidy.toml` what tidy-pack makes the installer and packages from; updates come from `tidy-update-ui`
- `fx2-firmware/` may hold a checkout of the firmware repository (ignored by git)

Build `cargo build --release --locked`; test `cargo test --release`.
Hardware tests, analyser connected and other programs closed: `cargo test --release hw_ -- --ignored --test-threads=1`.
See a UI change: `open-logic --screenshot out.png` with `--dark`/`--light`, `--demo` (the simulated analyser), `--start` (starts a capture), `--analysers`, `--device`, `--settings`, `--updates`, `--panel setup|measure|results|notes`, `--add I2C` (repeatable), `--from-0`/`--from-1`, `--click X,Y` (repeatable), `--after SECONDS`.

Release: write it under Unreleased in CHANGELOG.md, then Actions → Build → Run workflow.

- Never write the analyser's EEPROM. Protocol changes are made in the firmware repository first
- A capture ends with one short transfer; send discard (STOP, value 1) before queueing reads
- Opening the analyser and USB work never run on the UI thread
- A new decoder gets a test on a signal built with `testing::Wave`; `noise` and `live_is_the_same` cover all of them
- Decoders are native Rust, not copies of libsigrokdecode (which is a good reference to compare results with)
