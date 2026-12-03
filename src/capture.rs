//! A capture stores, for every channel, its first level and the sample index of every
//! level change. This keeps long captures small and makes drawing and decoding fast.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ChannelData {
    /// Level at sample `Capture::start`.
    pub initial: bool,
    /// Sample indices where the level flips (the sample at the index has the new level).
    pub edges: Vec<u64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Capture {
    pub sample_rate: u64,
    /// First sample still kept (looping mode drops older data).
    pub start: u64,
    /// One past the last sample.
    pub end: u64,
    pub channels: Vec<ChannelData>,
    pub trigger: Option<u64>,
    #[serde(skip)]
    last: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TriggerKind {
    Rising,
    Falling,
    High,
    Low,
}

impl TriggerKind {
    pub const ALL: [TriggerKind; 4] = [Self::Rising, Self::Falling, Self::High, Self::Low];
    pub fn label(self) -> &'static str {
        match self {
            Self::Rising => "Rising",
            Self::Falling => "Falling",
            Self::High => "High",
            Self::Low => "Low",
        }
    }
}

impl Capture {
    pub fn new(sample_rate: u64, channels: usize) -> Self {
        Self { sample_rate, start: 0, end: 0, channels: vec![ChannelData::default(); channels], trigger: None, last: 0 }
    }

    pub fn num_channels(&self) -> usize {
        self.channels.len()
    }

    pub fn is_empty(&self) -> bool {
        self.end <= self.start
    }

    pub fn seconds(&self, sample: f64) -> f64 {
        sample / self.sample_rate as f64
    }

    pub fn duration_s(&self) -> f64 {
        (self.end - self.start) as f64 / self.sample_rate as f64
    }

    /// Append raw samples (`bps` bytes per sample, little-endian).
    pub fn push_raw(&mut self, data: &[u8], bps: usize) {
        let n = self.channels.len().min(bps * 8);
        let mask: u32 = if n >= 32 { u32::MAX } else { (1u32 << n) - 1 };
        let mut idx = self.end;
        let first = self.end == self.start;
        let mut iter = data.chunks_exact(bps).map(|c| {
            let mut v = 0u32;
            for (i, b) in c.iter().enumerate() {
                v |= (*b as u32) << (8 * i);
            }
            v & mask
        });
        if first {
            if let Some(v) = iter.next() {
                for ch in 0..n {
                    self.channels[ch].initial = (v >> ch) & 1 == 1;
                }
                self.last = v;
                idx += 1;
            }
        }
        let mut last = self.last;
        for v in iter {
            if v != last {
                let mut diff = v ^ last;
                while diff != 0 {
                    let ch = diff.trailing_zeros() as usize;
                    self.channels[ch].edges.push(idx);
                    diff &= diff - 1;
                }
                last = v;
            }
            idx += 1;
        }
        self.last = last;
        self.end = idx;
    }

    /// Drop everything before `sample`.
    pub fn trim_before(&mut self, sample: u64) {
        if sample <= self.start {
            return;
        }
        let sample = sample.min(self.end);
        for c in &mut self.channels {
            let k = c.edges.partition_point(|&e| e <= sample);
            if k % 2 == 1 {
                c.initial = !c.initial;
            }
            c.edges.drain(..k);
        }
        self.start = sample;
    }

    /// Level of channel `ch` at sample `s`.
    pub fn level_at(&self, ch: usize, s: u64) -> bool {
        let c = &self.channels[ch];
        let k = c.edges.partition_point(|&e| e <= s);
        c.initial ^ (k % 2 == 1)
    }

    /// First edge on `ch` strictly after `s`.
    pub fn next_edge(&self, ch: usize, s: u64) -> Option<u64> {
        let e = &self.channels[ch].edges;
        e.get(e.partition_point(|&x| x <= s)).copied()
    }

    /// Last edge on `ch` at or before `s`.
    pub fn prev_edge(&self, ch: usize, s: u64) -> Option<u64> {
        let e = &self.channels[ch].edges;
        let k = e.partition_point(|&x| x <= s);
        if k == 0 {
            None
        } else {
            Some(e[k - 1])
        }
    }

    /// Edges of `ch` in [a, b).
    pub fn edges_in(&self, ch: usize, a: u64, b: u64) -> &[u64] {
        let e = &self.channels[ch].edges;
        let i = e.partition_point(|&x| x < a);
        let j = e.partition_point(|&x| x < b);
        &e[i..j.max(i)]
    }

    /// Find the first sample in [from, end) matching a trigger condition.
    pub fn find_trigger(&self, ch: usize, kind: TriggerKind, from: u64) -> Option<u64> {
        let from = from.max(self.start);
        if from >= self.end {
            return None;
        }
        match kind {
            TriggerKind::High | TriggerKind::Low => {
                let want = kind == TriggerKind::High;
                if self.level_at(ch, from) == want {
                    return Some(from);
                }
                self.next_edge(ch, from).filter(|&e| e < self.end)
            }
            TriggerKind::Rising | TriggerKind::Falling => {
                let want = kind == TriggerKind::Rising;
                let mut s = from.saturating_sub(1);
                while let Some(e) = self.next_edge(ch, s) {
                    if e >= self.end {
                        return None;
                    }
                    if e >= from && self.level_at(ch, e) == want {
                        return Some(e);
                    }
                    s = e;
                }
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn edges() {
        let mut c = Capture::new(1000, 8);
        c.push_raw(&[0, 1, 1, 3, 2, 0], 1);
        assert_eq!(c.channels[0].edges, vec![1, 4]);
        assert_eq!(c.channels[1].edges, vec![3, 5]);
        assert!(c.level_at(0, 2));
        assert!(!c.level_at(0, 4));
        assert_eq!(c.find_trigger(1, TriggerKind::Rising, 0), Some(3));
        c.trim_before(2);
        assert!(c.channels[0].initial);
        assert_eq!(c.channels[0].edges, vec![4]);
    }
}
