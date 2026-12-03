//! Open Logic FX2 firmware ("OLFW"): our own open-source firmware for Cypress
//! EZ-USB FX2(LP) logic analysers such as the 24 MHz / 8 channel Saleae-compatible clones.
//!
//! No 8051 C compiler is needed: this module contains a tiny 8051 assembler and the
//! firmware program written with it. The app builds the machine code at run time and
//! uploads it to the chip's RAM every time the device is opened.
//!
//! Design
//! ------
//! * The firmware never takes over USB enumeration (RENUM stays 0), so the chip keeps the
//!   identity stored in its EEPROM (0925:3881 for the clones) and the chip's built-in USB
//!   descriptors. Windows therefore keeps using the WinUSB driver it already has for the
//!   device. The host selects alternate setting 1, which exposes bulk EP1 OUT (commands)
//!   and bulk EP6 IN (samples).
//! * Sampling is done by the FX2's GPIF engine in "FIFO read" mode on port B (the 8 probe
//!   inputs), feeding the EP6 FIFO with AUTOIN so the CPU is not involved per sample.
//! * The host builds the GPIF waveform (sample timing) and sends it with the START
//!   command, so the firmware stays very small and the timing logic lives in Rust.
//!
//! Command packets on EP1 OUT
//! --------------------------
//! | byte 0 | meaning | payload |
//! |---|---|---|
//! | 0x01 | START | byte 1 = IFCONFIG value (clock), bytes 2..34 = 32-byte GPIF waveform |
//! | 0x02 | STOP  | – |
//!
//! Sample period = (sum of the delay-state lengths + 1) interface clocks, the same rule the
//! original software uses (divider = 48 MHz / rate − 1).

// ---- FX2 registers (external RAM addresses) ----
const CPUCS: u16 = 0xE600;
const IFCONFIG: u16 = 0xE601;
const FIFORESET: u16 = 0xE604;
const REVCTL: u16 = 0xE60B;
const EP6CFG: u16 = 0xE614;
const EP6FIFOCFG: u16 = 0xE61A;
const EP6AUTOINLENH: u16 = 0xE624;
const EP6AUTOINLENL: u16 = 0xE625;
const USBCS: u16 = 0xE680;
const EP1OUTBC: u16 = 0xE68D;
const EP1OUTCS: u16 = 0xE6A1;
const GPIFWFSELECT: u16 = 0xE6C0;
const GPIFIDLECS: u16 = 0xE6C1;
const GPIFIDLECTL: u16 = 0xE6C2;
const GPIFCTLCFG: u16 = 0xE6C3;
const GPIFTCB3: u16 = 0xE6CE;
const GPIFTCB2: u16 = 0xE6CF;
const GPIFTCB1: u16 = 0xE6D0;
const GPIFTCB0: u16 = 0xE6D1;
const GPIFREADYCFG: u16 = 0xE6F3;
const GPIFABORT: u16 = 0xE6F5;
const WAVEDATA: u16 = 0xE400;
const EP1OUTBUF: u16 = 0xE780;
// ---- special function registers ----
const SFR_GPIFTRIG: u8 = 0xBB;

pub const CMD_START: u8 = 0x01;
pub const CMD_STOP: u8 = 0x02;

/// Where the firmware image is loaded (FX2 program RAM starts at 0).
pub const LOAD_ADDRESS: u16 = 0x0000;

/// A minimal 8051 assembler: just the instructions the firmware needs, with labels.
struct Asm {
    code: Vec<u8>,
    labels: std::collections::HashMap<&'static str, u16>,
    fixups: Vec<(usize, &'static str, Fix)>,
}

#[derive(Clone, Copy)]
enum Fix {
    Rel { after: usize },
    Abs16,
}

impl Asm {
    fn new() -> Self {
        Self { code: Vec::new(), labels: Default::default(), fixups: Vec::new() }
    }
    fn here(&self) -> u16 {
        self.code.len() as u16
    }
    fn label(&mut self, name: &'static str) {
        self.labels.insert(name, self.here());
    }
    fn b(&mut self, bytes: &[u8]) {
        self.code.extend_from_slice(bytes);
    }
    /// MOV DPTR,#addr
    fn mov_dptr(&mut self, addr: u16) {
        self.b(&[0x90, (addr >> 8) as u8, addr as u8]);
    }
    /// MOV A,#v
    fn mov_a(&mut self, v: u8) {
        self.b(&[0x74, v]);
    }
    /// MOVX @DPTR,A
    fn movx_write(&mut self) {
        self.b(&[0xF0]);
    }
    /// MOVX A,@DPTR
    fn movx_read(&mut self) {
        self.b(&[0xE0]);
    }
    /// MOV R7,#v
    fn mov_r7(&mut self, v: u8) {
        self.b(&[0x7F, v]);
    }
    /// MOV R6,#v
    fn mov_r6(&mut self, v: u8) {
        self.b(&[0x7E, v]);
    }
    /// ANL A,#v
    fn anl_a(&mut self, v: u8) {
        self.b(&[0x54, v]);
    }
    /// MOV direct,A
    fn mov_dir_a(&mut self, dir: u8) {
        self.b(&[0xF5, dir]);
    }
    fn nop(&mut self) {
        self.b(&[0x00]);
    }
    /// Delay required between some FX2 register writes ("SYNCDELAY").
    fn syncdelay(&mut self) {
        for _ in 0..6 {
            self.nop();
        }
    }
    /// Write a constant to an external register, then sync-delay.
    fn xset(&mut self, addr: u16, v: u8) {
        self.mov_dptr(addr);
        self.mov_a(v);
        self.movx_write();
        self.syncdelay();
    }
    fn rel(&mut self, opcode: &[u8], target: &'static str) {
        self.b(opcode);
        let pos = self.code.len();
        self.code.push(0);
        self.fixups.push((pos, target, Fix::Rel { after: pos + 1 }));
    }
    /// SJMP label
    fn sjmp(&mut self, l: &'static str) {
        self.rel(&[0x80], l);
    }
    /// JNZ label
    fn jnz(&mut self, l: &'static str) {
        self.rel(&[0x70], l);
    }
    /// JZ label
    fn jz(&mut self, l: &'static str) {
        self.rel(&[0x60], l);
    }
    /// CJNE A,#v,label
    fn cjne_a(&mut self, v: u8, l: &'static str) {
        self.rel(&[0xB4, v], l);
    }
    /// DJNZ R7,label
    fn djnz_r7(&mut self, l: &'static str) {
        self.rel(&[0xDF], l);
    }
    /// DJNZ R6,label
    fn djnz_r6(&mut self, l: &'static str) {
        self.rel(&[0xDE], l);
    }
    /// LJMP label
    fn ljmp(&mut self, l: &'static str) {
        self.b(&[0x02]);
        let pos = self.code.len();
        self.code.extend_from_slice(&[0, 0]);
        self.fixups.push((pos, l, Fix::Abs16));
    }
    fn finish(mut self) -> Result<Vec<u8>, String> {
        for (pos, name, fix) in self.fixups.clone() {
            let target = *self.labels.get(name).ok_or(format!("missing label {name}"))? as i64;
            match fix {
                Fix::Rel { after } => {
                    let d = target - after as i64;
                    if !(-128..=127).contains(&d) {
                        return Err(format!("jump to {name} out of range ({d})"));
                    }
                    self.code[pos] = d as i8 as u8;
                }
                Fix::Abs16 => {
                    self.code[pos] = (target >> 8) as u8;
                    self.code[pos + 1] = target as u8;
                }
            }
        }
        Ok(self.code)
    }
}

/// Build the firmware machine code.
pub fn build() -> Vec<u8> {
    let mut a = Asm::new();
    a.ljmp("main");
    // Leave the interrupt vector area (0x03..0x6B) untouched; interrupts are not used.
    while a.here() < 0x0080 {
        a.nop();
    }
    a.label("main");
    // CPU clock 48 MHz (CLKSPD = 10b).
    a.xset(CPUCS, 0x10);
    // If an earlier firmware (e.g. a vendor one) took over enumeration (RENUM = 1),
    // disconnect and hand USB back to the chip's built-in core so the default
    // descriptors and the existing driver apply again.
    a.mov_dptr(USBCS);
    a.movx_read();
    a.anl_a(0x02);
    a.jz("renum_ok");
    a.xset(USBCS, 0x0A); // DISCON | RENUM
    a.mov_r6(200);
    a.label("dly_outer");
    a.mov_r7(250);
    a.label("dly_inner");
    a.nop();
    a.nop();
    a.djnz_r7("dly_inner");
    a.djnz_r6("dly_outer");
    a.xset(USBCS, 0x00); // reconnect, core handles EP0
    a.label("renum_ok");
    // Enhanced packet handling (needed for AUTOIN).
    a.xset(REVCTL, 0x03);
    // Internal 48 MHz interface clock, GPIF master mode.
    a.xset(IFCONFIG, 0xC2);
    // EP6: valid, IN, bulk, 512 bytes, double buffered.
    a.xset(EP6CFG, 0xE2);
    // EP6 FIFO: AUTOIN, 8-bit wide, auto-commit every 512 bytes.
    a.xset(EP6FIFOCFG, 0x08);
    a.xset(EP6AUTOINLENH, 0x02);
    a.xset(EP6AUTOINLENL, 0x00);
    // GPIF: every transfer type uses waveform 0, no CTL/RDY usage.
    a.xset(GPIFWFSELECT, 0x00);
    a.xset(GPIFIDLECS, 0x00);
    a.xset(GPIFIDLECTL, 0x00);
    a.xset(GPIFCTLCFG, 0x00);
    a.xset(GPIFREADYCFG, 0x00);
    fifo_reset(&mut a);
    // Arm EP1 OUT for the first command.
    a.xset(EP1OUTBC, 0x00);

    a.label("loop");
    a.mov_dptr(EP1OUTCS);
    a.movx_read();
    a.anl_a(0x02); // BUSY: no packet yet
    a.jnz("loop");
    a.mov_dptr(EP1OUTBUF);
    a.movx_read();
    a.cjne_a(CMD_START, "not_start");
    a.ljmp("start");
    a.label("not_start");
    a.cjne_a(CMD_STOP, "rearm");
    a.ljmp("stop");
    a.label("rearm");
    a.xset(EP1OUTBC, 0x00);
    a.sjmp("loop");

    // ---- START ----
    a.label("start");
    a.xset(GPIFABORT, 0xFF);
    // Interface clock chosen by the host (48 or 30 MHz).
    a.mov_dptr(EP1OUTBUF + 1);
    a.movx_read();
    a.mov_dptr(IFCONFIG);
    a.movx_write();
    a.syncdelay();
    fifo_reset(&mut a);
    // Copy the 32-byte waveform into waveform slot 0 (unrolled; no pointer tricks needed).
    for i in 0..32u16 {
        a.mov_dptr(EP1OUTBUF + 2 + i);
        a.movx_read();
        a.mov_dptr(WAVEDATA + i);
        a.movx_write();
    }
    a.syncdelay();
    // Transaction count: the waveform loops forever, so this only has to be non-zero.
    a.xset(GPIFTCB3, 0x00);
    a.xset(GPIFTCB2, 0x00);
    a.xset(GPIFTCB1, 0x00);
    a.xset(GPIFTCB0, 0x01);
    // Trigger a GPIF FIFO read into EP6 (RW=1, EP=10b).
    a.mov_a(0x06);
    a.mov_dir_a(SFR_GPIFTRIG);
    a.ljmp("rearm");

    // ---- STOP ----
    a.label("stop");
    a.xset(GPIFABORT, 0xFF);
    fifo_reset(&mut a);
    a.ljmp("rearm");

    a.finish().expect("firmware assembles")
}

fn fifo_reset(a: &mut Asm) {
    a.xset(FIFORESET, 0x80); // NAK all
    a.xset(FIFORESET, 0x06); // reset EP6
    a.xset(FIFORESET, 0x00);
}

/// Build the 32-byte GPIF waveform for a sample period of `period` interface clocks
/// (period >= 2). Returns None when the period can't be expressed (more than 6 delay states).
pub fn waveform(period: u32) -> Option<[u8; 32]> {
    if period < 2 {
        return None;
    }
    let mut delay = period - 1; // the decision-point state itself takes one clock
    let mut lengths = Vec::new();
    while delay > 0 {
        let l = delay.min(256);
        lengths.push(l);
        delay -= l;
    }
    if lengths.len() > 6 {
        return None;
    }
    let mut w = [0u8; 32];
    // Delay states S0..Sn-1: plain wait states (no data, no outputs).
    for (i, l) in lengths.iter().enumerate() {
        w[i] = if *l == 256 { 0 } else { *l as u8 }; // LENGTH (0 = 256 clocks)
        w[8 + i] = 0x00; // OPCODE
        w[16 + i] = 0x00; // OUTPUT
        w[24 + i] = 0x00; // LOGIC FUNCTION (unused)
    }
    // Decision-point state: sample the data bus into the FIFO, then branch back to S0
    // whatever the condition (both branch targets = S0), so the waveform never ends.
    let dp = lengths.len();
    w[dp] = 0x00; // branch-on-1 = S0, branch-on-0 = S0, no re-execute
    w[8 + dp] = 0x03; // DATA | DP
    w[16 + dp] = 0x00;
    w[24 + dp] = 0x00; // RDY0 AND RDY0 (ignored: both branches go to S0)
    Some(w)
}

/// The START command for a sample rate, or an error if the rate isn't reachable.
pub fn start_command(rate_hz: u64) -> Result<Vec<u8>, String> {
    if rate_hz == 0 {
        return Err("sample rate is zero".into());
    }
    let mut chosen = None;
    for (clock, ifconfig) in [(48_000_000u64, 0xC2u8), (30_000_000u64, 0x82u8)] {
        if clock % rate_hz == 0 {
            if let Some(w) = waveform((clock / rate_hz) as u32) {
                chosen = Some((ifconfig, w));
                break;
            }
        }
    }
    let (ifconfig, w) =
        chosen.ok_or(format!("{rate_hz} Hz can't be made from a 48 MHz or 30 MHz clock"))?;
    let mut cmd = vec![CMD_START, ifconfig];
    cmd.extend_from_slice(&w);
    Ok(cmd)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn assembles() {
        let fw = build();
        assert!(fw.len() > 0x80 && fw.len() < 0x2000);
        assert_eq!(fw[0], 0x02);
    }
    #[test]
    fn rates() {
        for r in [24_000_000, 16_000_000, 1_000_000, 100_000, 50_000, 25_000] {
            start_command(r).unwrap();
        }
        assert_eq!(waveform(2).unwrap()[0], 1);
    }
}
