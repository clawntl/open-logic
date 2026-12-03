//! Helpers shared by several analyzers: bit timing with resynchronisation,
//! UART-style byte reading with break detection, and small CRC routines.

use crate::capture::Capture;

/// Reads fixed-rate bits from one channel. It resynchronises on edges near the
/// expected bit boundary, as real receivers do.
pub struct BitClock<'a> {
    pub cap: &'a Capture,
    pub ch: usize,
    /// Start of the current bit (in samples, fractional).
    pub t: f64,
    /// Bit length in samples.
    pub bit: f64,
    /// Sample point as a fraction of the bit (0.5 = middle).
    pub sp: f64,
}

impl<'a> BitClock<'a> {
    pub fn new(cap: &'a Capture, ch: usize, start: f64, bit: f64, sp: f64) -> Self {
        Self { cap, ch, t: start, bit, sp }
    }

    /// Sample time of the current bit.
    pub fn sample_at(&self) -> f64 {
        self.t + self.sp * self.bit
    }

    /// Read one bit: (level, bit start, bit end). None past the end of the capture.
    pub fn next(&mut self) -> Option<(bool, u64, u64)> {
        let s = self.sample_at();
        if s < 0.0 || s as u64 >= self.cap.end {
            return None;
        }
        let v = self.cap.level_at(self.ch, s as u64);
        let start = self.t;
        let mut next = self.t + self.bit;
        if let Some(e) = self.cap.next_edge(self.ch, s as u64) {
            let e = e as f64;
            if (e - next).abs() < self.bit * 0.5 {
                next = e;
            }
        }
        self.t = next;
        Some((v, start.max(0.0) as u64, next as u64))
    }
}

pub enum UartItem {
    Byte { start: u64, end: u64, value: u32, framing_error: bool },
    /// The line was held at its active level for at least the break length.
    Break { start: u64, end: u64 },
}

/// Read UART-style frames (idle high, start bit low, LSB first, no parity).
/// `break_bits`: a low period at least this many bits long is reported as a break.
pub fn uart(cap: &Capture, ch: usize, baud: f64, bits: u32, stop_bits: f64, break_bits: Option<f64>) -> Vec<UartItem> {
    let mut out = Vec::new();
    if ch >= cap.num_channels() || cap.is_empty() {
        return out;
    }
    let bit = cap.sample_rate as f64 / baud;
    if bit < 1.0 {
        return out;
    }
    let mut pos = cap.start;
    while let Some(e) = cap.next_edge(ch, pos) {
        if out.len() > 2_000_000 {
            break;
        }
        if cap.level_at(ch, e) {
            pos = e;
            continue;
        }
        // Falling edge: break or start bit.
        let rise = cap.next_edge(ch, e).unwrap_or(cap.end);
        if let Some(bb) = break_bits {
            if (rise - e) as f64 >= bb * bit {
                out.push(UartItem::Break { start: e, end: rise });
                pos = rise;
                continue;
            }
        }
        let s0 = e as f64;
        let frame_end = s0 + bit * (1.0 + bits as f64 + stop_bits);
        if frame_end as u64 >= cap.end {
            break;
        }
        let mut v = 0u32;
        for i in 0..bits {
            if cap.level_at(ch, (s0 + bit * (1.5 + i as f64)) as u64) {
                v |= 1 << i;
            }
        }
        let stop_at = s0 + bit * (1.5 + bits as f64);
        let framing_error = !cap.level_at(ch, stop_at as u64);
        out.push(UartItem::Byte { start: e, end: (s0 + bit * (1.0 + bits as f64)) as u64, value: v, framing_error });
        pos = stop_at as u64;
    }
    out
}

/// CRC with an MSB-first shift register over a bit sequence.
pub fn crc_bits(bits: &[bool], poly: u32, width: u32, init: u32) -> u32 {
    let mask = if width == 32 { u32::MAX } else { (1 << width) - 1 };
    let mut crc = init & mask;
    for &b in bits {
        let top = (crc >> (width - 1)) & 1 == 1;
        crc = (crc << 1) & mask;
        if top ^ b {
            crc ^= poly;
        }
    }
    crc & mask
}

pub fn bits_to_u32(bits: &[bool]) -> u32 {
    bits.iter().fold(0, |v, &b| (v << 1) | b as u32)
}
