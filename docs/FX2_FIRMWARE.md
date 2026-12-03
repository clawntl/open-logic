# Open Logic FX2 firmware

This explains how Open Logic talks to Cypress EZ-USB FX2 analysers, such as the cheap
"24 MHz, 8 channel" Saleae-compatible clones. The firmware is our own, written for this project.
It contains no Saleae code and is not sigrok's fx2lafw. The code is in
`src/devices/fx2_firmware.rs` (the firmware) and `src/devices/fx2.rs` (the host-side driver).

> **Status:** written from the FX2 hardware documentation and not yet tested on a real
> analyser. See "Testing it" at the end.

---

## 1. The big picture

An FX2 analyser is almost all one chip: a Cypress CY7C68013A. It contains:

* a USB 2.0 high-speed interface,
* an 8051 microcontroller with 16 KB of RAM for its program,
* the **GPIF** ("General Programmable Interface"), a small hardware state machine that can move
  data between pins and USB buffers without the CPU,
* FIFOs (buffers) feeding the USB endpoints.

The eight probe inputs are wired to the chip's **port B** (pins PB0–PB7). Channel *n* is bit *n*.

The clone's small EEPROM only stores a USB identity (0925:3881). It holds **no firmware**, so at
power-up the chip knows how to talk USB but can't capture anything. Every time the app opens the
analyser, it loads the firmware into the chip's RAM:

```
 App (Rust)                                  FX2 chip
 ──────────                                  ────────
 1. hold CPU in reset  ── control 0xA0 ──▶   CPUCS = 1
 2. write firmware     ── control 0xA0 ──▶   program RAM @ 0x0000
 3. release CPU        ── control 0xA0 ──▶   CPUCS = 0  → firmware starts
 4. select alt setting 1                      (bulk endpoints appear)
 5. START command      ── bulk EP1 OUT ──▶   firmware sets up GPIF and starts it
 6. read samples       ◀── bulk EP6 IN ──    GPIF → FIFO → USB, 1 byte per sample
 7. STOP command       ── bulk EP1 OUT ──▶   GPIF aborted, FIFO cleared
```

Request `0xA0` ("firmware load") is built into the chip's silicon and always works, whatever
firmware is or isn't running.

---

## 2. Why no 8051 compiler is needed

Firmware for this chip is normally written in C and built with SDCC. We didn't want an extra
toolchain, so `fx2_firmware.rs` contains:

* a **tiny 8051 assembler** (the `Asm` type). It knows only the ~20 instructions the firmware uses
  (`MOV DPTR,#`, `MOVX`, `CJNE`, `DJNZ`, `SJMP`, `LJMP`…) and supports labels and jump fix-ups,
* the **firmware program**, written as Rust calls to that assembler (`build()`).

The app builds the machine code each time it runs, so the firmware is always in sync with the app.
The image is about 830 bytes and starts with `02 00 80` (`LJMP 0x0080`).

To save the image to a file (to inspect it with an 8051 disassembler, for example):

```
open-logic --write-firmware fx2.bin
```

or use **Device Settings → Firmware → Save firmware image…** in the app.

---

## 3. Key design choice: let the chip keep handling USB

Most FX2 firmwares "re-enumerate" (`RENUM = 1`): they disconnect, take over USB entirely and
reappear with their own descriptors and often a new USB id. That needs a lot of code, and on
Windows the new id needs a new driver.

Our firmware **leaves `RENUM = 0`**. The chip's built-in USB logic keeps answering the computer,
using:

* the **USB id from the EEPROM** (0925:3881 on the clones), so Windows keeps using the WinUSB
  driver it already has for the device,
* the chip's **built-in default descriptors**. These offer interface 0 with several alternate
  settings. **Alternate setting 1** exposes bulk endpoints, including:
  * **EP1 OUT (0x01)**: commands from the app,
  * **EP6 IN (0x86)**: sample data to the app, 512-byte packets.

Our firmware only has to watch EP1 for commands and feed EP6, so it stays small.

If another firmware ran before ours since the analyser was plugged in (for example vendor software
that set `RENUM = 1`), our firmware notices that at start-up. It disconnects briefly (`DISCON`),
clears `RENUM` and reconnects, handing USB back to the chip's built-in logic.

---

## 4. What the firmware does, step by step

### Start-up (`main`)

| Step | Register write | Meaning |
|---|---|---|
| 1 | `CPUCS = 0x10` | CPU clock 48 MHz |
| 2 | check `USBCS.RENUM` | If set, disconnect ~0.5 s, clear it, reconnect (see §3) |
| 3 | `REVCTL = 0x03` | Enhanced packet handling, needed for automatic IN packets |
| 4 | `IFCONFIG = 0xC2` | Internal 48 MHz interface clock, GPIF master mode |
| 5 | `EP6CFG = 0xE2` | EP6: valid, IN, bulk, 512 bytes, double-buffered |
| 6 | `EP6FIFOCFG = 0x08` | AUTOIN, 8-bit samples |
| 7 | `EP6AUTOINLEN = 0x0200` | Send a USB packet each time 512 bytes are collected |
| 8 | `GPIFWFSELECT = 0`, `GPIFIDLECS/IDLECTL/CTLCFG/READYCFG = 0` | All GPIF transfers use waveform 0; no control or ready pins |
| 9 | `FIFORESET` 0x80 → 0x06 → 0x00 | Empty the EP6 FIFO |
| 10 | `EP1OUTBC = 0` | Arm EP1 OUT to receive the first command |

Between some FX2 register writes the chip needs a short pause, called "SYNCDELAY". The firmware
inserts 6 `NOP`s after each such write.

### Main loop

```
loop:
    wait until EP1OUTCS.BUSY = 0      (a command packet arrived)
    cmd = EP1OUTBUF[0]
    if cmd == 0x01 → START
    if cmd == 0x02 → STOP
    re-arm EP1 OUT, go back to loop
```

The firmware uses no interrupts. It just polls.

### START (command `0x01`)

1. `GPIFABORT = 0xFF`: stop anything still running.
2. `IFCONFIG = packet[1]`: choose a 48 MHz or 30 MHz sampling clock (chosen by the app).
3. Reset the EP6 FIFO.
4. Copy the 32-byte **GPIF waveform** from `packet[2..34]` into waveform memory at `0xE400`.
   The copy is written out as 32 separate copy instructions, which is simpler and safer than
   pointer tricks.
5. Set a non-zero transaction count (`GPIFTCB3..0 = 0,0,0,1`).
6. `GPIFTRIG = 0x06`: start a GPIF **FIFO read** into **EP6**.

From then on the hardware samples port B into the FIFO on its own, and AUTOIN sends each full
512-byte buffer to USB. The CPU just goes back to waiting for the next command.

### STOP (command `0x02`)

`GPIFABORT = 0xFF`, then reset the EP6 FIFO.

---

## 5. How the sample rate is made: the GPIF waveform

The GPIF runs a little program called a *waveform*. It has up to 7 states (S0–S6), and each state
lasts a number of interface-clock ticks. The waveform memory is 32 bytes: one byte per state for
each of the four fields.

| Bytes | Field | Our use |
|---|---|---|
| 0–7 | LENGTH / BRANCH | Delay states: number of clocks (1–256, `0` means 256). Last state: branch targets |
| 8–15 | OPCODE | Delay states: `0x00`. Last state: `0x03` = DATA + DP (sample the pins, decision point) |
| 16–23 | OUTPUT | `0x00` (we drive no pins) |
| 24–31 | LOGIC FUNCTION | `0x00` (unused) |

The app builds the waveform in `waveform(period)`:

```
S0 … Sn-1 : wait states whose lengths add up to (period − 1) clocks
Sn        : sample port B into the FIFO, then jump back to S0
```

Both branch targets of the last state are S0, so the waveform **never ends**. The GPIF samples
forever until STOP aborts it. One sample therefore takes exactly `period` clocks:

```
sample rate = clock ÷ period        period = (sum of wait states) + 1
```

This is the same rule as the original software, whose divider byte is
`48 MHz ÷ rate − 1` (found in its `LogicDevice::StartSampling` code, see `MECHANICS.md`).

Examples:

| Rate | Clock | Period | Wait states |
|---|---|---|---|
| 24 MS/s | 48 MHz | 2 | 1 |
| 16 MS/s | 48 MHz | 3 | 2 |
| 1 MS/s | 48 MHz | 48 | 47 |
| 100 kS/s | 48 MHz | 480 | 256 + 223 |
| 25 kS/s | 30 MHz | 1200 | 256 + 256 + 256 + 256 + 175 |

There's room for only 6 wait states (≤ 1536 clocks). Rates too slow for 48 MHz use the 30 MHz
clock instead (`IFCONFIG = 0x82`). `start_command()` tries 48 MHz first, then 30 MHz, and refuses
rates neither can make exactly.

---

## 6. The command protocol (EP1 OUT)

| Byte 0 | Name | Rest of the packet |
|---|---|---|
| `0x01` | START | byte 1: `IFCONFIG` value (`0xC2` = 48 MHz, `0x82` = 30 MHz); bytes 2–33: 32-byte waveform |
| `0x02` | STOP | — |

The sample data on EP6 IN is a plain byte stream, one byte per sample, bit *n* = channel *n*.
It has no headers or framing.

---

## 7. The host side (`src/devices/fx2.rs`)

1. **Find**: look for USB 0925:3881 (Saleae-compatible clones) or 04b4:8613 (blank FX2 boards).
2. **Open**: claim interface 0, upload the firmware with request 0xA0 (§1), wait 300 ms, select
   alternate setting 1.
3. **Start**: queue 16 USB reads of 256 KB each on EP 0x86 *before* sending START, so no data is
   lost, then send the START packet built by `start_command(rate)`.
4. **Stream**: a background thread passes each completed read to the capture engine and queues a
   new one. The capture engine turns bytes into per-channel edge lists and applies the
   Looping / Timer / Trigger mode.
5. **Stop**: stop the thread, cancel pending reads, send STOP.

The driver implements the app's generic `Device` trait (`src/devices/mod.rs`). Supporting another
kind of analyser means writing another driver in the same style; the rest of the app doesn't change.

---

## 8. Limits and things to know

* **Untested on hardware so far.** The register values come from the FX2 documentation; real
  boards may need adjustments.
* **24 MS/s is the top rate.** At 24 MB/s the computer must keep up. EP6 has only a double
  512-byte buffer, so a busy USB bus can drop samples. If captures look broken at 24 MS/s, try 16
  or 12 MS/s.
* **Inputs are plain 3.3 V logic** (5 V tolerant on most clones). There's no adjustable threshold
  and no analog input.
* **Windows driver**: the device needs WinUSB. Installing the original software already does this
  for 0925:3881. Otherwise use Zadig to install WinUSB for the device.
* If the analyser was used by other software since it was plugged in, unplug and replug it once.
  The firmware's RENUM hand-back (§3) covers most cases, but not all.

## 9. Testing it

1. Plug in the analyser and pick it in **Device Settings**.
2. Connect a known signal to channel 0, for example a 1 kHz square wave or a microcontroller's
   UART output.
3. Choose 1 MS/s, Timer mode, 1 s, then press **Start**.
4. Hover the signal: the readout should show the expected frequency. Try again at 12 and 24 MS/s.

If opening fails, the app shows the USB error in Device Settings. Report that error, plus which
step failed: opening, starting, or data looking wrong.
