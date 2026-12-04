//! What a decoder sees of a capture. It asks for edges and levels in time order; when it has used
//! up what has been captured so far, it waits for more.

use super::{Draft, Results, MAX_FRAMES};
use crate::session::{Shared, State};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Why a decoder stops.
#[derive(Clone, Debug, PartialEq)]
pub enum Stop {
    /// The capture ended.
    End,
    /// The settings can't work; says why.
    Config(String),
    /// Looping dropped signal that had not been decoded yet.
    Lost,
    /// Too many results.
    Full,
}

pub type R<T> = Result<T, Stop>;

#[derive(Default)]
struct Channel {
    /// Level before the first edge here.
    initial: bool,
    edges: Vec<u64>,
    /// Edges up to the last position asked for.
    at: usize,
}

/// Edges copied at a time, and kept behind the last position asked for.
const CHUNK: usize = 65_536;
const KEEP: usize = 16_384;

pub struct Signal {
    shared: Arc<Mutex<Shared>>,
    results: Arc<Mutex<Results>>,
    stop: Arc<AtomicBool>,
    /// Samples per second.
    pub rate: f64,
    start: u64,
    /// Known up to here.
    end: u64,
    channels: Vec<Option<Channel>>,
}

impl Signal {
    pub(super) fn new(shared: Arc<Mutex<Shared>>, results: Arc<Mutex<Results>>, stop: Arc<AtomicBool>) -> Self {
        Self { shared, results, stop, rate: 1.0, start: 0, end: 0, channels: Vec::new() }
    }

    /// Names the channels that will be read; call this first.
    pub fn open(&mut self, channels: &[usize]) -> R<()> {
        loop {
            {
                let g = self.shared.lock().unwrap();
                let c = &g.capture;
                if channels.iter().any(|&x| x >= c.num_channels()) {
                    return Err(Stop::Config("This capture doesn't have that channel.".into()));
                }
                if c.end > c.start && !matches!(g.state, State::Running { waiting_for_trigger: true }) {
                    self.rate = c.sample_rate as f64;
                    (self.start, self.end) = (c.start, c.start);
                    self.channels = (0..c.num_channels()).map(|i| channels.contains(&i).then(|| Channel { initial: c.channels[i].initial, ..Default::default() })).collect();
                    return Ok(());
                }
                // the settings are worth checking even when there is nothing to decode
                self.rate = c.sample_rate as f64;
                self.channels.clear();
                if !matches!(g.state, State::Running { .. }) {
                    return Ok(());
                }
            }
            self.pause()?;
        }
    }
    /// Optional channels too.
    pub fn open_some(&mut self, channels: &[Option<usize>]) -> R<()> {
        self.open(&channels.iter().flatten().copied().collect::<Vec<_>>())
    }

    /// First sample of the signal.
    pub fn start(&self) -> u64 {
        self.start
    }
    /// One past the last sample known so far (the last one there is, after [`Stop::End`]).
    pub fn end(&self) -> u64 {
        self.end
    }
    /// Samples in this many microseconds.
    pub fn us(&self, us: f64) -> f64 {
        us * self.rate / 1e6
    }

    fn pause(&self) -> R<()> {
        if self.stop.load(Ordering::Relaxed) {
            return Err(Stop::End);
        }
        std::thread::sleep(Duration::from_millis(2));
        Ok(())
    }

    /// Wait for more signal.
    fn more(&mut self) -> R<()> {
        loop {
            if self.stop.load(Ordering::Relaxed) || self.channels.is_empty() {
                return Err(Stop::End);
            }
            let g = self.shared.lock().unwrap();
            let c = &g.capture;
            let running = matches!(g.state, State::Running { .. });
            if c.start > self.end {
                return Err(Stop::Lost);
            }
            if c.num_channels() != self.channels.len() {
                return Err(Stop::End);
            }
            if c.end > self.end {
                let mut end = c.end;
                for (ch, _) in self.channels.iter().enumerate().filter(|x| x.1.is_some()) {
                    let e = &c.channels[ch].edges;
                    let k = e.partition_point(|&x| x < self.end);
                    if let Some(&x) = e.get(k + CHUNK) {
                        end = end.min(x);
                    }
                }
                for (ch, own) in self.channels.iter_mut().enumerate() {
                    let Some(own) = own else { continue };
                    if own.at > 4 * CHUNK {
                        let n = own.at - KEEP;
                        own.initial ^= n % 2 == 1;
                        own.edges.drain(..n);
                        own.at -= n;
                    }
                    own.edges.extend_from_slice(c.edges_in(ch, self.end, end));
                }
                self.end = end;
                return Ok(());
            }
            let (start, end) = (c.start, c.end);
            if !running {
                // the end may have been cut to the length asked for
                self.end = end;
                for own in self.channels.iter_mut().flatten() {
                    let n = own.edges.partition_point(|&x| x < end);
                    own.edges.truncate(n);
                    own.at = own.at.min(n);
                }
                return Err(Stop::End);
            }
            drop(g);
            self.results.lock().unwrap().drop_before(start);
            self.pause()?;
        }
    }

    /// How many of the edges here are at or before `s`.
    fn find(&mut self, ch: usize, s: u64) -> (usize, &Channel) {
        let c = self.channels[ch].as_mut().expect("channel not opened");
        let e = &c.edges;
        let mut k = c.at;
        if k > 0 && e[k - 1] > s {
            k = e[..k].partition_point(|&x| x <= s);
        } else {
            let mut step = 0;
            while k < e.len() && e[k] <= s {
                k += 1;
                step += 1;
                if step == 6 {
                    k += e[k..].partition_point(|&x| x <= s);
                    break;
                }
            }
        }
        c.at = k;
        (k, c)
    }

    /// First edge after `s`.
    pub fn next_edge(&mut self, ch: usize, s: u64) -> R<u64> {
        loop {
            if !self.channels.is_empty() {
                let (k, c) = self.find(ch, s);
                if let Some(&e) = c.edges.get(k) {
                    return Ok(e);
                }
            }
            self.more()?;
        }
    }
    /// First edge after `s`, if there is one up to `limit`.
    pub fn edge_until(&mut self, ch: usize, s: u64, limit: u64) -> R<Option<u64>> {
        loop {
            if !self.channels.is_empty() {
                let (k, c) = self.find(ch, s);
                if let Some(&e) = c.edges.get(k) {
                    return Ok(Some(e).filter(|&e| e <= limit));
                }
            }
            if self.end > limit {
                return Ok(None);
            }
            self.more()?;
        }
    }
    /// First edge after `s`, or the end of the capture.
    pub fn edge_or_end(&mut self, ch: usize, s: u64) -> R<u64> {
        match self.next_edge(ch, s) {
            Err(Stop::End) => Ok(self.end.max(s)),
            r => r,
        }
    }
    /// The edge that ends something at `s`, when it comes within `limit`; otherwise `limit` (or
    /// the end of the capture). Doesn't wait long, so a result isn't held back.
    pub fn end_by(&mut self, ch: usize, s: u64, limit: u64) -> R<u64> {
        match self.edge_until(ch, s, limit) {
            Ok(e) => Ok(e.unwrap_or(limit)),
            Err(Stop::End) => Ok(self.end.min(limit).max(s)),
            Err(e) => Err(e),
        }
    }
    /// First edge after `s` on any of these channels.
    pub fn next_any(&mut self, channels: &[usize], s: u64) -> R<u64> {
        loop {
            if let Some(e) = self.any(channels, s) {
                return Ok(e);
            }
            self.more()?;
        }
    }
    /// First edge after `s` on any of these channels, if there is one up to `limit`.
    pub fn any_until(&mut self, channels: &[usize], s: u64, limit: u64) -> R<Option<u64>> {
        loop {
            if let Some(e) = self.any(channels, s) {
                return Ok(Some(e).filter(|&e| e <= limit));
            }
            if self.end > limit {
                return Ok(None);
            }
            self.more()?;
        }
    }
    fn any(&mut self, channels: &[usize], s: u64) -> Option<u64> {
        if self.channels.is_empty() {
            return None;
        }
        channels
            .iter()
            .filter_map(|&ch| {
                let (k, c) = self.find(ch, s);
                c.edges.get(k).copied()
            })
            .min()
    }
    /// Last edge at or before `s`.
    pub fn prev_edge(&mut self, ch: usize, s: u64) -> R<Option<u64>> {
        while self.end <= s {
            self.more()?;
        }
        let (k, c) = self.find(ch, s);
        Ok(if k == 0 { None } else { Some(c.edges[k - 1]) })
    }
    pub fn level(&mut self, ch: usize, s: u64) -> R<bool> {
        while self.end <= s {
            self.more()?;
        }
        let (k, c) = self.find(ch, s);
        Ok(c.initial ^ (k % 2 == 1))
    }
    /// Level just before `s`.
    pub fn level_before(&mut self, ch: usize, s: u64) -> R<bool> {
        let s = s.saturating_sub(1).max(self.start);
        self.level(ch, s)
    }
    /// First edge after `s` that goes to `level`.
    pub fn edge_to(&mut self, ch: usize, s: u64, level: bool) -> R<u64> {
        let e = self.next_edge(ch, s)?;
        if self.level(ch, e)? == level {
            return Ok(e);
        }
        self.next_edge(ch, e)
    }
    /// Samples per bit; an error when there are too few.
    pub fn bit(&self, rate: u32, at_least: f64) -> R<f64> {
        let n = self.rate / rate.max(1) as f64;
        if n < at_least {
            let need = crate::format::rate((at_least * rate as f64).ceil() as u64);
            return Err(Stop::Config(format!("The sample rate is too low: {rate} bit/s needs at least {need}.")));
        }
        Ok(n)
    }
    /// Checks that `us` microseconds are at least `n` samples.
    pub fn resolve(&self, us: f64, n: f64) -> R<()> {
        if self.us(us) < n {
            return Err(Stop::Config(format!("The sample rate is too low: use at least {}.", crate::format::rate((n * 1e6 / us).ceil() as u64))));
        }
        Ok(())
    }

    /// Add a result.
    pub fn put(&mut self, d: Draft) -> R<()> {
        if self.stop.load(Ordering::Relaxed) {
            return Err(Stop::End);
        }
        let start = d.frame.start.max(self.start);
        let mut f = d.frame;
        f.start = start;
        f.len = d.end.saturating_sub(start).min(u32::MAX as u64) as u32;
        let mut r = self.results.lock().unwrap();
        if r.frames.len() >= MAX_FRAMES {
            return Err(Stop::Full);
        }
        r.add(f);
        Ok(())
    }
}
