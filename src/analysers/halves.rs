//! Reads Manchester code of short messages as half bits.

use super::common::*;

/// Levels of the half bits from the edge `start` until the line is quiet for longer than `max`
/// halves, where they start, and where the last edge was. Active is true.
pub fn read(s: &mut Signal, ch: usize, start: u64, half: f64, max: u32, active: bool) -> R<(Vec<(bool, u64)>, u64)> {
    let mut out = Vec::new();
    let mut at = start;
    loop {
        let limit = at + (half * (max as f64 + 0.6)) as u64;
        let next = match s.edge_until(ch, at, limit) {
            // the end of the capture, after a message that is complete
            Err(Stop::End) if s.end() > at + half as u64 * 2 => None,
            n => n?,
        };
        let Some(e) = next else { return Ok((out, at)) };
        let level = s.level(ch, at)? == active;
        let n = ((e - at) as f64 / half).round().max(1.0) as u64;
        for i in 0..n {
            out.push((level, at + (i as f64 * half) as u64));
        }
        at = e;
        if out.len() > 4096 {
            return Ok((out, at));
        }
    }
}
