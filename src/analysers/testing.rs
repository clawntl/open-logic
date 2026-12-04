//! Signals and checks for tests.

use super::*;
use crate::capture::{Capture, ChannelData};
use crate::session::{Runner, State};

/// Builds a signal from levels and times.
pub struct Wave {
    pub rate: f64,
    levels: Vec<bool>,
    channels: Vec<ChannelData>,
    /// In samples.
    t: f64,
}

impl Wave {
    /// Channels 0 to 7 at the levels of `initial`'s bits.
    pub fn new(rate: f64, initial: u8) -> Self {
        let levels: Vec<bool> = (0..8).map(|i| initial >> i & 1 == 1).collect();
        Self { rate, channels: levels.iter().map(|&initial| ChannelData { initial, edges: vec![] }).collect(), levels, t: 0.0 }
    }
    pub fn set(&mut self, ch: usize, v: bool) -> &mut Self {
        if self.levels[ch] != v {
            self.levels[ch] = v;
            let (c, t) = (&mut self.channels[ch], self.t as u64);
            if t == 0 {
                c.initial = v;
            } else if c.edges.last() == Some(&t) {
                c.edges.pop();
            } else {
                c.edges.push(t);
            }
        }
        self
    }
    /// Wait this many microseconds.
    pub fn us(&mut self, us: f64) -> &mut Self {
        self.t += us * self.rate / 1e6;
        self
    }
    /// Level and how long, on one channel.
    pub fn pulses(&mut self, ch: usize, p: &[(bool, f64)]) -> &mut Self {
        for &(v, us) in p {
            self.set(ch, v).us(us);
        }
        self
    }
    /// A UART character.
    pub fn uart(&mut self, ch: usize, baud: f64, bits: &[bool], inverted: bool) -> &mut Self {
        for b in std::iter::once(false).chain(bits.iter().copied()).chain([true]) {
            self.set(ch, b != inverted).us(1e6 / baud);
        }
        self
    }
    pub fn capture(&self) -> Capture {
        let mut c = Capture::new(self.rate as u64, 8);
        c.channels = self.channels.clone();
        c.end = self.t as u64;
        for ch in &mut c.channels {
            let n = ch.edges.partition_point(|&e| e < c.end);
            ch.edges.truncate(n);
        }
        c
    }
}

/// Xorshift.
pub struct Rng(pub u32);
impl Rng {
    pub fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }
}

pub fn results(a: &dyn Analyser, cap: &Capture) -> Results {
    let shared = Runner::new(cap.clone()).shared;
    let r = Arc::new(Mutex::new(Results::default()));
    run(a, &shared, &r, &Default::default());
    let r = std::mem::take(&mut *r.lock().unwrap());
    assert!(r.done);
    r
}

/// The same, with the capture growing while it is decoded.
pub fn live(a: &dyn Analyser, cap: &Capture, steps: u64) -> Results {
    let part = |end: u64| {
        let mut c = cap.clone();
        c.end = end;
        for ch in &mut c.channels {
            let n = ch.edges.partition_point(|&e| e < end);
            ch.edges.truncate(n);
        }
        c
    };
    let shared = Runner::new(part(cap.start)).shared;
    shared.lock().unwrap().state = State::Running { waiting_for_trigger: false };
    let r = Arc::new(Mutex::new(Results::default()));
    std::thread::scope(|s| {
        let a = a.copy();
        let (shared, r) = (&shared, &r);
        s.spawn(move || run(&*a, shared, r, &Default::default()));
        for i in 1..=steps {
            std::thread::sleep(std::time::Duration::from_millis(20));
            shared.lock().unwrap().capture = part(cap.start + (cap.end - cap.start) * i / steps);
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
        shared.lock().unwrap().state = State::Done;
    });
    let r = std::mem::take(&mut *r.lock().unwrap());
    assert!(r.done);
    r
}

/// What the results say; "!" marks errors.
pub fn texts(a: &dyn Analyser, w: &Wave) -> Vec<String> {
    let r = results(a, &w.capture());
    assert_eq!(r.error, None);
    r.frames.iter().map(|f| format!("{}{}", if f.error { "!" } else { "" }, f.text(Display::Hex))).collect()
}
/// All on one line.
pub fn said(a: &dyn Analyser, w: &Wave) -> String {
    texts(a, w).join(", ")
}
pub fn bytes(v: u8) -> Vec<bool> {
    (0..8).map(|i| v >> i & 1 == 1).collect()
}
