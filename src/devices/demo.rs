//! A built-in simulated analyser, so the app can be tried without hardware (the original
//! has simulation devices too). It plays a 1 ms pattern on 8 channels:
//! ch0 async serial (1 Mbit/s), ch1/ch2 I2C SCL/SDA (400 kHz), ch3..ch6 SPI
//! CLK/MOSI/MISO/CS (1 MHz), ch7 a 50 kHz PWM signal.

use super::{CaptureConfig, Device, DeviceEvent, DeviceInfo, Driver};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const PATTERN_SECONDS: f64 = 0.001;

pub struct DemoDriver;

impl Driver for DemoDriver {
    fn id(&self) -> &'static str {
        "demo"
    }
    fn name(&self) -> &'static str {
        "Demo device"
    }
    fn scan(&self) -> Vec<DeviceInfo> {
        vec![DeviceInfo {
            driver: "demo",
            id: "demo0".into(),
            name: "Demo Device".into(),
            detail: "Simulated 8-channel analyser (serial, I2C, SPI and PWM signals)".into(),
        }]
    }
    fn open(&self, info: &DeviceInfo) -> Result<Box<dyn Device>, String> {
        Ok(Box::new(DemoDevice { info: info.clone(), running: None }))
    }
}

struct DemoDevice {
    info: DeviceInfo,
    running: Option<(Arc<AtomicBool>, std::thread::JoinHandle<()>)>,
}

impl Device for DemoDevice {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }
    fn channel_count(&self) -> usize {
        8
    }
    fn sample_rates(&self) -> Vec<u64> {
        super::fx2::RATES.to_vec()
    }
    fn start(&mut self, cfg: &CaptureConfig, tx: Sender<DeviceEvent>) -> Result<(), String> {
        self.stop();
        let rate = cfg.sample_rate;
        let pattern = pattern(rate);
        let stop = Arc::new(AtomicBool::new(false));
        let stop2 = stop.clone();
        let h = std::thread::spawn(move || {
            let t0 = Instant::now();
            let mut sent: u64 = 0;
            let mut pos = 0usize;
            while !stop2.load(Ordering::Relaxed) {
                let due = (t0.elapsed().as_secs_f64() * rate as f64) as u64;
                if due > sent {
                    let n = (due - sent).min(rate / 10 + 1) as usize;
                    let mut out = Vec::with_capacity(n);
                    while out.len() < n {
                        let take = (n - out.len()).min(pattern.len() - pos);
                        out.extend_from_slice(&pattern[pos..pos + take]);
                        pos = (pos + take) % pattern.len();
                    }
                    sent += n as u64;
                    if tx.send(DeviceEvent::Data(out)).is_err() {
                        break;
                    }
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        });
        self.running = Some((stop, h));
        Ok(())
    }
    fn stop(&mut self) {
        if let Some((s, h)) = self.running.take() {
            s.store(true, Ordering::Relaxed);
            let _ = h.join();
        }
    }
}

/// Transitions per channel: (time in seconds, new level).
type Track = Vec<(f64, bool)>;

fn uart(track: &mut Track, start: f64, baud: f64, bytes: &[u8], gap: f64) {
    let bit = 1.0 / baud;
    let mut t = start;
    for &b in bytes {
        track.push((t, false));
        for i in 0..8 {
            track.push((t + bit * (1 + i) as f64, (b >> i) & 1 == 1));
        }
        track.push((t + bit * 9.0, true));
        t += bit * 10.0 + gap;
    }
}

fn i2c(scl: &mut Track, sda: &mut Track, start: f64, freq: f64, addr: u8, read: bool, data: &[u8]) {
    let q = 1.0 / freq / 4.0;
    let mut t = start;
    sda.push((t, false)); // START
    t += q;
    scl.push((t, false));
    let mut bytes = vec![(addr << 1) | read as u8];
    bytes.extend_from_slice(data);
    for (n, &b) in bytes.iter().enumerate() {
        for i in (0..8).rev() {
            sda.push((t + q * 0.5, (b >> i) & 1 == 1));
            scl.push((t + q, true));
            scl.push((t + q * 3.0, false));
            t += q * 4.0;
        }
        // ACK from the target (NAK on the last read byte)
        let nak = read && n == bytes.len() - 1;
        sda.push((t + q * 0.5, nak));
        scl.push((t + q, true));
        scl.push((t + q * 3.0, false));
        t += q * 4.0;
    }
    sda.push((t + q * 0.5, false));
    scl.push((t + q, true));
    sda.push((t + q * 2.0, true)); // STOP
}

fn spi(clk: &mut Track, mosi: &mut Track, miso: &mut Track, cs: &mut Track, start: f64, freq: f64, tx: &[u8], rx: &[u8]) {
    let h = 0.5 / freq;
    let mut t = start;
    cs.push((t, false));
    t += h;
    for (a, b) in tx.iter().zip(rx) {
        for i in (0..8).rev() {
            mosi.push((t, (a >> i) & 1 == 1));
            miso.push((t, (b >> i) & 1 == 1));
            clk.push((t + h, true));
            clk.push((t + 2.0 * h, false));
            t += 2.0 * h;
        }
        t += h;
    }
    cs.push((t + h, true));
}

/// One pattern period, rasterised at `rate` samples per second (1 byte per sample).
pub fn pattern(rate: u64) -> Vec<u8> {
    let mut tr: Vec<Track> = vec![Vec::new(); 8];
    // Idle levels: serial, SCL, SDA, CS high.
    for c in [0, 1, 2, 6] {
        tr[c].push((0.0, true));
    }
    uart(&mut tr[0], 20e-6, 1_000_000.0, b"Hi Logic!", 2e-6);
    let (mut scl, mut sda) = (std::mem::take(&mut tr[1]), std::mem::take(&mut tr[2]));
    i2c(&mut scl, &mut sda, 140e-6, 400_000.0, 0x50, false, &[0x10, 0x42]);
    i2c(&mut scl, &mut sda, 240e-6, 400_000.0, 0x50, true, &[0x7F]);
    tr[1] = scl;
    tr[2] = sda;
    let (mut clk, mut mo, mut mi, mut cs) = (
        std::mem::take(&mut tr[3]),
        std::mem::take(&mut tr[4]),
        std::mem::take(&mut tr[5]),
        std::mem::take(&mut tr[6]),
    );
    spi(&mut clk, &mut mo, &mut mi, &mut cs, 330e-6, 1_000_000.0, &[0x9F, 0x00, 0x00, 0x00], &[0xFF, 0xEF, 0x40, 0x18]);
    tr[3] = clk;
    tr[4] = mo;
    tr[5] = mi;
    tr[6] = cs;
    // PWM 50 kHz, 30 % duty.
    let mut t = 0.0;
    while t < PATTERN_SECONDS {
        tr[7].push((t, true));
        tr[7].push((t + 6e-6, false));
        t += 20e-6;
    }
    let n = ((rate as f64 * PATTERN_SECONDS).round() as usize).max(1);
    let mut out = vec![0u8; n];
    for (ch, track) in tr.iter_mut().enumerate() {
        track.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
        let mut level = false;
        let mut k = 0;
        for (i, s) in out.iter_mut().enumerate() {
            let t = i as f64 / rate as f64;
            while k < track.len() && track[k].0 <= t {
                level = track[k].1;
                k += 1;
            }
            if level {
                *s |= 1 << ch;
            }
        }
    }
    out
}
