# Open Logic

Logic analyser app in Rust + egui for FX2 8-channel analysers (0925:3881 "24 MHz 8CH" clones), using
[fx2-open-logic-fw](https://github.com/clawntl/fx2-open-logic-fw). The capture view follows Saleae Logic 2; the header,
Device & Firmware page and light/dark switch follow [CAN Bench](https://github.com/clawntl/can-bench).

- 8 channels, 25 kS/s to 24 MS/s; looping, timer and trigger capture (the trigger runs on the PC)
- Reports when the computer can't keep up, and keeps everything up to that point
- Timing markers, range measurements, pulse readout, save/open, CSV export
- Demo device for trying it without hardware
- Channels numbered 0–7 or 1–8
- Workspaces: save and load capture settings, channel names and analysers
- Updates itself from GitHub releases (asks GitHub at start; can be turned off)
- 45 analysers, live while capturing; results on the graph, in a list and as CSV
  - Serial: Async Serial, NMEA 0183 and Text, Modbus RTU, LIN, MIDI, DMX512, S.BUS
  - I2C and SPI: I2C, SMBus, I2C EEPROM, I3C (with HDR-DDR, TSP and TSL), TM1637, SPI, SPI Flash (with dual, quad, QPI and DTR), Microwire EEPROM, SSI Encoder
  - Buses: CAN, 1-Wire, USB, PS/2, MDIO, SD Card Command, HDLC, Parallel, HD44780
  - Debug: JTAG, SWD
  - Audio and Video: I2S and PCM, S/PDIF, HDMI CEC
  - Lighting and Remotes: WS2812 LEDs, DALI, IR NEC, IR RC-5, IR RC-6, IR SIRC
  - Sensors and Motors: DHT11 and DHT22, SENT, Wiegand, Quadrature, Step and Direction, PWM, PPM, DShot
  - Line Codes: Manchester

`cargo run --release`. On Windows the analyser needs the WinUSB driver.

Not affiliated with Saleae. Licence: AGPL-3.0-or-later ([LICENSE](LICENSE)); the bundled firmware image is
AGPL-3.0-only ([firmware/](firmware/README.md)).
