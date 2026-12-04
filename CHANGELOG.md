# Changelog

Write changes under **Unreleased** as you make them. Releasing (Actions → Release → Run workflow)
turns that heading into the new version, and the section becomes the release notes on GitHub.

## Unreleased

- Channels can be numbered 0–7 or 1–8 (Device Settings).
- App icon.
- In-app updates: click the version in the top-right corner.
- Workspaces (File menu): save and load capture settings, channel names and analysers. The last setup comes back
  when the app starts.
- Sessions: **+** opens another one, each with its own capture, markers and notes.
- Looping is the default capture mode, and channels start as "Channel N".
- The app starts with an empty session instead of a demo trace.
- 45 analysers. Results appear while a capture runs, are drawn on the graph, listed on the Analysers page and
  exported as CSV (up to 4,000,000 per analyser).
  - Serial: Async Serial, NMEA 0183 and Text, Modbus RTU, LIN, MIDI, DMX512, S.BUS
  - I2C and SPI: I2C, SMBus, I2C EEPROM, I3C (with HDR-DDR, TSP and TSL), TM1637, SPI, SPI Flash (with dual, quad, QPI and DTR), Microwire EEPROM, SSI Encoder
  - Buses: CAN, 1-Wire, USB, PS/2, MDIO, SD Card Command, HDLC, Parallel, HD44780
  - Debug: JTAG, SWD
  - Audio and Video: I2S and PCM, S/PDIF, HDMI CEC
  - Lighting and Remotes: WS2812 LEDs, DALI, IR NEC, IR RC-5, IR RC-6, IR SIRC
  - Sensors and Motors: DHT11 and DHT22, SENT, Wiegand, Quadrature, Step and Direction, PWM, PPM, DShot
  - Line Codes: Manchester
