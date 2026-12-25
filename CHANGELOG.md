# Changelog

Write changes under **Unreleased** as you make them. Releasing (Actions → Build → Run workflow)
turns that heading into the new version, and the section becomes the release notes on GitHub.

## Unreleased

- **New look**, shared with our other apps: a list of pages at the left, one bar with the analyser's state at the
  bottom of every page, and light and dark colours that can follow your desktop.
- **Capture page:** the whole capture is in a strip below the graph; click or drag in it to move. Click a channel's
  name to rename it, hide it or trigger on it. The panel at the right has *Setup*, *Measure*, *Results* and *Notes*,
  and can be hidden. Busy parts of a signal are paler, so that the rest stands out.
- **Analysers page:** pick an analyser from a list with a search, with its settings next to its results. The
  results are next to the graph as well, with more exact times.
- **Device page** shows the analyser with its leads, their colours and names.
- **Start**, **Stop** and the sessions are at the left on every page.
- **Settings** has the theme, the channel numbers, the updates and the help. Updates can also offer previews or
  install a certain version.
- New: a **Debian / Ubuntu** package.
- **Windows installer:** it is a new one. Version 0.1.0 cannot start it by itself: download
  `open-logic-…-windows-x64-setup.exe` once and run it. It updates your installation and keeps your settings.
- Channels can be numbered 0–7 or 1–8.
- App icon.
- In-app updates.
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
