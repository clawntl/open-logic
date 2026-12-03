# Mechanics sheet — Open Logic (rebuild of Saleae Logic 2.4.46)

Sources: the original's Electron renderer (readable via its shipped source map, `dist/logic/bundle.js.map`),
its native device library `graph_server_shared.dll` (decompiled with Ghidra in Deep mode), the bundled
analyser DLLs (setting labels), the USB driver `.inf` and udev rules.

## Supported hardware (original)
| Device | USB VID:PID | Source |
|---|---|---|
| Logic (original 8-ch, Cypress FX2 — the cheap "24 MHz 8 ch" clones) | 0925:3881 | `Drivers/Saleae.inf`, `udev/99-SaleaeLogic.rules` |
| Logic16 | 21a9:1001 | same |
| Logic 4 / 8 / Pro 8 / Pro 16 / MSO | 21a9:1003..1007 | same |

Windows binds 0925:3881 to **WinUSB** (`Saleae.inf`: `Include=winusb.inf`, `AddService=WinUSB`), so a
WinUSB-based Rust library (nusb) can open it without a new driver.

## Sample-rate rule (LogicDevice::StartSampling, function 0x180624e20 in graph_server_shared.dll)
- Base clock 48 MHz.
- For rates >= 200 kHz: the rate must divide 48 MHz exactly, divider byte = 48 000 000 / rate − 1.
- 100 kHz, 50 kHz, 25 kHz: hardware runs at 200 kHz (divider 0xEF = 239) and keeps every 2nd / 4th / 8th sample.
- Anything else → "invalid sample rate".
- Rebuild: offered rates 24, 16, 12, 8, 6, 4, 3, 2, 1 MS/s, 500, 250, 200, 100, 50, 25 kS/s.
  With the open fx2lafw firmware the 16-bit delay register allows the low rates directly
  (delay = 48 MHz / rate − 1, 30 MHz clock when 48 MHz doesn't divide evenly).

## Firmware
The original uploads Saleae's own closed FX2 firmware. Its download path (Saleae::DownloadFirmware 0x181213210,
Saleae::IsFirmwareDownloaded 0x181217d50) and the capture start path are deliberately obfuscated
(opaque predicates, rdtsc timing checks, encoded constants, a seeded "reseed" command channel), so the
image and command protocol were **not** lifted. Instead the rebuild ships its **own open-source firmware**
("Open Logic FX2 firmware", `src/devices/fx2_firmware.rs`), written in 8051 machine code by a small
assembler inside the app (no 8051 compiler needed). Not sigrok fx2lafw.

- Upload: FX2 built-in vendor request 0xA0 to CPUCS 0xE600 (1 = hold in reset), image in 4 KiB chunks
  from address 0, CPUCS = 0 to run.
- The firmware keeps RENUM = 0, so the device keeps its EEPROM identity (0925:3881) and the chip's
  default descriptors — the WinUSB driver already installed keeps working. Host selects alt setting 1.
  If a previous firmware had set RENUM, ours disconnects and hands enumeration back to the core.
- Commands on bulk EP1 OUT: 0x01 START (IFCONFIG byte + 32-byte GPIF waveform), 0x02 STOP.
- Sampling: GPIF FIFO-read of port B (8 probes) into EP6 with AUTOIN (512-byte packets), streamed on bulk EP 0x86.
- Timing: waveform = up to 6 delay states (1–256 clocks each) + one decision-point state that latches
  the data and loops back to state 0. Sample period = delay + 1 clocks, the same rule as the original
  (divider = 48 MHz / rate − 1). 30 MHz interface clock is used when 48 MHz can't express the rate
  within 6 states (e.g. 25 kHz).
- **Not yet tested on real hardware** (no device attached during the build).

## Capture modes (CaptureModeSelector.tsx)
| UI name | internal | meaning |
|---|---|---|
| Looping | FreeRun | continuous, old data deleted as new arrives (buffer limit) |
| Timer | Timer | capture for a fixed duration |
| Trigger | Trigger | record until a digital trigger is found, then for a set time after |
Digital trigger types (digitalTriggerSettings/index.tsx): Rising, Falling, High, Low.
Glitch filter max width: 500 samples (`MAX_GLITCH_WIDTH`, app/utils/defaults.ts).

## Layout and look (renderer source)
- Dark theme (themes/builtin.ts): background-0 #141415, background-10 #1B1B1C, background-20 #212224,
  background-30 #2C2C2E, hover-background #3A3A3E, border-10 #303136, border-20 #57575E, primary #775AD2,
  primary-hover #8267D5, on-background-0 #FFFFFF, -10 #E0E0E0, -20 #909091, -30 #5C5C5D, positive #00994d,
  negative #f52a66, warning #fbd86f, stop #db4c39, selected-highlight #26A3D9.
- Channel colours 0–7: #d4d4d4, #C79579, #FF6D7F, #FFB45B, #e8d836, #58c667, #53A9FD, #AF92FB.
- Analyzer colours: #7EA0F8, #D881F7, #F69898, #75CACA, #D1B56E, #7ACB8C, #95A0B4, #ABA48B.
- Range-measurement colours: #CD427E, #00994D, #2683D9, #DB4C39.
- Main toolbar height 31 px; bottom bar 40 px; sidebar min width 300 px; sidebar tab strip 47 px, each tab 56 px tall.
- Row label width 105 px + channel handle 53 px. Digital row min height 28 px, autosize max 200 px.
- Analyzer bubbles 16 px tall with 4 px padding.
- Zoom limits: at most 25 px per sample, at least 20 samples on screen; zoom-to-fit margin 10 %.
- Font: Roboto 13 px body (egui default proportional font used instead).

## Analyzers (built-in DLL setting labels)
- Async Serial: Bit Rate (Bits/s), Bits per Frame (8 standard), 1 / 1.5 / 2 stop bits, No / Even / Odd parity,
  LSB/MSB first, inverted signal; reports framing and parity errors.
- I2C: SDA + SCL, start/stop, address + R/W, data, ACK/NAK ("Missing ACK/NAK"); CSV header
  `Time [s],Packet ID,Address,Data,Read/Write,ACK/NAK`.
- SPI: MOSI, MISO, Clock, Enable; CPOL 0/1, CPHA 0/1, enable active low/high, 8 bits per transfer, MSB first.
- Default serial bit rate 9600 — **estimated** (not found as a literal).

## Measurements
Hover pulse readout (width, period, frequency, duty), timing marker pair (Δt), range measurement
(edges, rising/falling counts, frequency, duty, min/max pulse) — behaviour from Measurements2 / timingMarkers
services; exact numeric formatting **estimated**.
