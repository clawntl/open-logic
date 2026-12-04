# Open Logic

Logic analyser app in Rust + egui for FX2 8-channel analysers (0925:3881 "24 MHz 8CH" clones), using
[fx2-open-logic-fw](https://github.com/clawntl/fx2-open-logic-fw). The capture view follows Saleae Logic 2; the header,
Device & Firmware page and light/dark switch follow [CAN Bench](https://github.com/clawntl/can-bench).

- 8 channels, 25 kS/s to 24 MS/s; looping, timer and trigger capture (the trigger runs on the PC)
- Reports when the computer can't keep up, and keeps everything up to that point
- Timing markers, range measurements, pulse readout, save/open, CSV export
- Demo device for trying it without hardware
- Channels numbered 0–7 or 1–8
- Updates itself from GitHub releases (asks GitHub at start; can be turned off)
- Protocol analyzers are not included yet

`cargo run --release`. On Windows the analyser needs the WinUSB driver.

Not affiliated with Saleae. Licence: AGPL-3.0-or-later ([LICENSE](LICENSE)); the bundled firmware image is
AGPL-3.0-only ([firmware/](firmware/README.md)).
