//! Driver for FX2 8-channel analysers running the fx2-open-logic-fw firmware.
//! The bundled image is loaded into the chip's RAM when the analyser isn't running it yet.
//! Protocol: https://github.com/clawntl/fx2-open-logic-fw/blob/main/PROTOCOL.md

use super::{CaptureConfig, Device, DeviceEvent, DeviceInfo, Driver};
use nusb::transfer::{Buffer, Bulk, ControlIn, ControlOut, ControlType, In, Recipient};
use nusb::{Endpoint, Interface, MaybeFuture};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::time::{Duration, Instant};

const KNOWN_IDS: &[(u16, u16, &str)] = &[
    (0x0925, 0x3881, "8-channel FX2 analyser"),
    (0x04B4, 0x8613, "Blank Cypress FX2 board"),
];

pub const FIRMWARE: &str = include_str!("../../firmware/fx2la.ihx");
/// Version of the bundled image: (major, minor).
pub const BUNDLED: (u8, u8) = (0, 1);
pub const FIRMWARE_REPO: &str = "https://github.com/clawntl/fx2-open-logic-fw";

const PROTOCOL: u8 = 1;
const EP_DATA: u8 = 0x82;
const REQ_LOAD: u8 = 0xA0; // built into the chip
const REQ_INFO: u8 = 0xC0;
const REQ_START: u8 = 0xC1;
const REQ_STOP: u8 = 0xC2;
const REQ_STATUS: u8 = 0xC3;
const REQ_EEPROM: u8 = 0xC4;
const END_OVERRUN: u8 = 2;
const CPUCS: u16 = 0xE600;
const CLOCK: u64 = 48_000_000;
const CLOCKS_MAX: u64 = 1537;
const TRANSFERS: usize = 32;
const TIMEOUT: Duration = Duration::from_millis(1000);

/// Sample rates offered. All but 25 kS/s are made by the hardware.
pub const RATES: &[u64] = &[
    24_000_000, 16_000_000, 12_000_000, 8_000_000, 6_000_000, 4_000_000, 3_000_000, 2_000_000,
    1_000_000, 500_000, 250_000, 200_000, 100_000, 50_000, 25_000,
];

/// (sample period in 48 MHz clocks, keep every n-th sample) for a rate.
fn timing(rate: u64) -> Result<(u16, usize), String> {
    for keep in [1u64, 2, 4, 8] {
        let hw = rate * keep;
        if hw > 0 && CLOCK % hw == 0 && (2..=CLOCKS_MAX).contains(&(CLOCK / hw)) {
            return Ok(((CLOCK / hw) as u16, keep as usize));
        }
    }
    Err(format!("{rate} S/s isn't available on this analyser"))
}

/// About 20 ms of data per transfer, so the display stays live at low rates.
fn transfer_size(hw_rate: u64) -> usize {
    ((hw_rate / 50) as usize / 512 * 512).clamp(512, 256 * 1024)
}

fn control_out(i: &Interface, request: u8, value: u16, data: &[u8]) -> Result<(), String> {
    i.control_out(ControlOut { control_type: ControlType::Vendor, recipient: Recipient::Device, request, value, index: 0, data }, TIMEOUT)
        .wait()
        .map_err(|e| e.to_string())
}

fn control_in(i: &Interface, request: u8, value: u16, length: u16) -> Result<Vec<u8>, String> {
    i.control_in(ControlIn { control_type: ControlType::Vendor, recipient: Recipient::Device, request, value, index: 0, length }, TIMEOUT)
        .wait()
        .map_err(|e| e.to_string())
}

/// Data records of an Intel HEX image.
fn parse_hex(text: &str) -> Result<Vec<(u16, Vec<u8>)>, String> {
    let mut out = Vec::new();
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let bad = || format!("Bad firmware record: {line}");
        let hex = line.strip_prefix(':').filter(|h| h.is_ascii() && h.len() % 2 == 0).ok_or_else(bad)?;
        let b: Vec<u8> = (0..hex.len() / 2).map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16)).collect::<Result<_, _>>().map_err(|_| bad())?;
        if b.len() < 5 || b.len() != b[0] as usize + 5 || b.iter().fold(0u8, |a, x| a.wrapping_add(*x)) != 0 {
            return Err(bad());
        }
        match b[3] {
            0 => out.push((u16::from_be_bytes([b[1], b[2]]), b[4..b.len() - 1].to_vec())),
            1 => return Ok(out),
            _ => return Err(bad()),
        }
    }
    Err("The firmware image is incomplete".into())
}

/// The firmware version if the analyser runs our firmware.
fn running_version(i: &Interface) -> Option<(u8, u8, u8, u8)> {
    let b = control_in(i, REQ_INFO, 0, 12).ok()?;
    (b.len() == 12 && &b[..4] == b"FXLA").then(|| (b[4], b[5], b[6], b[7]))
}

fn upload(i: &Interface) -> Result<(), String> {
    let records = parse_hex(FIRMWARE)?;
    let fail = |e| format!("Loading the firmware failed: {e}");
    control_out(i, REQ_LOAD, CPUCS, &[1]).map_err(fail)?;
    for (addr, data) in &records {
        control_out(i, REQ_LOAD, *addr, data).map_err(fail)?;
    }
    // The chip disconnects as it starts, so this one may report an error.
    let _ = control_out(i, REQ_LOAD, CPUCS, &[0]);
    Ok(())
}

/// Where it is plugged in: unlike the system's device id, this survives re-enumeration.
fn location(d: &nusb::DeviceInfo) -> String {
    format!("{}:{:?}", d.bus_id(), d.port_chain())
}

fn known(d: &nusb::DeviceInfo) -> Option<&'static str> {
    KNOWN_IDS.iter().find(|(v, p, _)| *v == d.vendor_id() && *p == d.product_id()).map(|k| k.2)
}

fn connect(id: &str) -> Result<Interface, String> {
    let d = nusb::list_devices()
        .wait()
        .map_err(|e| e.to_string())?
        .find(|d| known(d).is_some() && location(d) == id)
        .ok_or("The analyser isn't connected. Plug it in and press Rescan.")?;
    let dev = d.open().wait().map_err(|e| {
        format!("Couldn't open the analyser ({e}). Close other programs that use it. On Windows it needs the WinUSB driver.")
    })?;
    dev.claim_interface(0).wait().map_err(|e| format!("Couldn't claim the analyser ({e}). Close other programs that use it."))
}

pub struct Fx2Driver;

impl Driver for Fx2Driver {
    fn id(&self) -> &'static str {
        "fx2"
    }
    fn name(&self) -> &'static str {
        "FX2 8-channel analysers (fx2-open-logic-fw)"
    }
    fn scan(&self) -> Vec<DeviceInfo> {
        let Ok(list) = nusb::list_devices().wait() else { return vec![] };
        list.filter_map(|d| {
            let label = known(&d)?;
            Some(DeviceInfo {
                driver: "fx2",
                id: location(&d),
                name: "Logic 8 (FX2)".into(),
                detail: format!("{label}, USB {:04x}:{:04x}", d.vendor_id(), d.product_id()),
            })
        })
        .collect()
    }
    fn open(&self, info: &DeviceInfo) -> Result<Box<dyn Device>, String> {
        Ok(Box::new(Fx2Device::open(info, false)?))
    }
    fn reload(&self, info: &DeviceInfo) -> Result<Box<dyn Device>, String> {
        Ok(Box::new(Fx2Device::open(info, true)?))
    }
}

struct Fx2Device {
    info: DeviceInfo,
    intf: Interface,
    details: Vec<(String, String)>,
    running: Option<(Arc<AtomicBool>, std::thread::JoinHandle<()>)>,
}

impl Fx2Device {
    fn open(info: &DeviceInfo, force: bool) -> Result<Self, String> {
        let mut intf = connect(&info.id)?;
        let mut v = running_version(&intf);
        if force || !v.is_some_and(|v| v.0 == PROTOCOL && (v.1, v.2) == BUNDLED) {
            upload(&intf)?;
            drop(intf);
            std::thread::sleep(Duration::from_millis(400));
            let t = Instant::now();
            loop {
                if let Ok(i) = connect(&info.id) {
                    v = running_version(&i);
                    if v.is_some_and(|v| v.0 == PROTOCOL) {
                        intf = i;
                        break;
                    }
                }
                if t.elapsed() > Duration::from_secs(8) {
                    return Err("The analyser didn't come back after loading its firmware. Unplug it, plug it in and try again.".into());
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        }
        let (proto, major, minor, rev) = v.ok_or("No answer from the firmware")?;
        let id = match control_in(&intf, REQ_EEPROM, 8, 8) {
            Ok(b) if b.len() == 8 => format!("{:016X}", u64::from_le_bytes(b.try_into().unwrap())),
            _ => "not available".into(),
        };
        let details = [
            ("Firmware", format!("{major}.{minor}")),
            ("Protocol", proto.to_string()),
            ("Chip revision", format!("{rev:02X}")),
            ("Device ID", id),
        ];
        let details = details.into_iter().map(|(a, b)| (a.to_string(), b)).collect();
        Ok(Self { info: info.clone(), intf, details, running: None })
    }

    fn endpoint(&self) -> Result<Endpoint<Bulk, In>, String> {
        self.intf.endpoint::<Bulk, In>(EP_DATA).map_err(|e| format!("Data endpoint missing: {e}"))
    }
}

impl Device for Fx2Device {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }
    fn channel_count(&self) -> usize {
        8
    }
    fn sample_rates(&self) -> Vec<u64> {
        RATES.to_vec()
    }
    fn details(&self) -> Vec<(String, String)> {
        self.details.clone()
    }
    fn start(&mut self, cfg: &CaptureConfig, tx: Sender<DeviceEvent>) -> Result<(), String> {
        self.stop();
        let (clocks, keep) = timing(cfg.sample_rate)?;
        let size = transfer_size(cfg.sample_rate * keep as u64);
        // Throw away anything left from an earlier session, before any read is queued.
        control_out(&self.intf, REQ_STOP, 1, &[]).map_err(|e| format!("The analyser doesn't answer: {e}"))?;
        let mut ep = self.endpoint()?;
        for _ in 0..TRANSFERS {
            ep.submit(Buffer::new(size));
        }
        control_out(&self.intf, REQ_START, clocks, &[]).map_err(|e| format!("Couldn't start the capture: {e}"))?;
        let stop = Arc::new(AtomicBool::new(false));
        let (stop2, intf) = (stop.clone(), self.intf.clone());
        let handle = std::thread::Builder::new()
            .name("fx2-stream".into())
            .spawn(move || stream(ep, intf, size, keep, stop2, tx))
            .map_err(|e| e.to_string())?;
        self.running = Some((stop, handle));
        Ok(())
    }
    /// Returns once everything sampled before the stop has been delivered.
    fn stop(&mut self) {
        if let Some((stop, h)) = self.running.take() {
            stop.store(true, Ordering::Relaxed);
            let _ = h.join();
        }
    }
}

impl Drop for Fx2Device {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Deliver samples until the end packet (a transfer shorter than requested).
fn stream(mut ep: Endpoint<Bulk, In>, intf: Interface, size: usize, keep: usize, stop: Arc<AtomicBool>, tx: Sender<DeviceEvent>) {
    let _ = tx.send(DeviceEvent::Status("Capturing".into()));
    let mut phase = 0usize; // samples to skip before the next one kept
    let mut stop_sent: Option<Instant> = None;
    let mut last_data = Instant::now();
    let error = loop {
        if stop_sent.is_none() && stop.load(Ordering::Relaxed) {
            if let Err(e) = control_out(&intf, REQ_STOP, 0, &[]) {
                break Some(format!("Couldn't stop the analyser: {e}"));
            }
            stop_sent = Some(Instant::now());
        }
        if stop_sent.is_some_and(|t| t.elapsed() > Duration::from_secs(2)) {
            break Some("The analyser didn't finish the capture properly".to_string());
        }
        let Some(c) = ep.wait_next_complete(Duration::from_millis(20)) else {
            if stop_sent.is_none() && last_data.elapsed() > Duration::from_secs(2) {
                // Every rate fills a transfer well within this time.
                break Some(match control_in(&intf, REQ_STATUS, 0, 4) {
                    Ok(st) => format!("The analyser stopped sending data (status {st:02X?}). Start again; if it repeats, unplug it and plug it in."),
                    Err(e) => format!("Lost the analyser: {e}"),
                });
            }
            continue;
        };
        last_data = Instant::now();
        if let Err(e) = c.status {
            break Some(format!("Lost the analyser: {e}"));
        }
        let n = c.actual_len;
        let mut data = c.buffer.into_vec();
        data.truncate(n);
        if n == size {
            ep.submit(Buffer::new(size));
        }
        if keep > 1 {
            let kept: Vec<u8> = data.iter().copied().skip(phase).step_by(keep).collect();
            phase = (phase + kept.len() * keep) - data.len().min(phase + kept.len() * keep);
            data = kept;
        }
        if !data.is_empty() && tx.send(DeviceEvent::Data(data)).is_err() {
            break None;
        }
        if n < size {
            let reason = control_in(&intf, REQ_STATUS, 0, 4).ok().and_then(|s| s.get(1).copied());
            break (reason == Some(END_OVERRUN)).then(|| {
                "Capture stopped: the computer couldn't keep up with the analyser. Everything up to that point is kept. Try a lower sample rate or another USB port.".to_string()
            });
        }
    };
    if let Some(e) = error {
        let _ = tx.send(DeviceEvent::Error(e));
    }
    let _ = tx.send(DeviceEvent::Ended);
    // Nothing may keep running or stay buffered (harmless after a normal end).
    let _ = control_out(&intf, REQ_STOP, 1, &[]);
    ep.cancel_all();
    while ep.pending() > 0 {
        if ep.wait_next_complete(Duration::from_millis(500)).is_none() {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    #[test]
    fn image_parses() {
        let r = parse_hex(FIRMWARE).unwrap();
        assert!(r.len() > 50 && r[0].0 == 0);
        assert!(parse_hex(":0100000001FF\n:00000001FF").is_err());
    }
    #[test]
    fn rates() {
        for r in RATES {
            let (c, k) = timing(*r).unwrap();
            assert_eq!(CLOCK / c as u64 / k as u64, *r);
        }
        assert_eq!(timing(24_000_000).unwrap(), (2, 1));
        assert_eq!(timing(50_000).unwrap(), (960, 1));
        assert_eq!(timing(25_000).unwrap(), (960, 2));
        assert!(timing(7_000_000).is_err() && timing(0).is_err() && timing(48_000_000).is_err());
        assert_eq!(transfer_size(24_000_000) % 512, 0);
        assert_eq!(transfer_size(50_000), 512);
    }

    fn device(force: bool) -> Fx2Device {
        let info = Fx2Driver.scan().into_iter().next().expect("no analyser connected");
        Fx2Device::open(&info, force).unwrap()
    }
    /// (samples, seconds, error) of one capture.
    fn capture(d: &mut Fx2Device, rate: u64, secs: f64) -> (Vec<u8>, f64, Option<String>) {
        let (tx, rx) = channel();
        d.start(&CaptureConfig { sample_rate: rate }, tx).unwrap();
        let t = Instant::now();
        std::thread::sleep(Duration::from_secs_f64(secs));
        d.stop();
        let el = t.elapsed().as_secs_f64();
        let (mut data, mut err, mut ended) = (Vec::new(), None, 0);
        for e in rx.try_iter() {
            match e {
                DeviceEvent::Data(x) => data.extend(x),
                DeviceEvent::Error(e) => err = Some(e),
                DeviceEvent::Ended => ended += 1,
                DeviceEvent::Status(_) => {}
            }
        }
        assert_eq!(ended, 1);
        (data, el, err)
    }

    // Hardware: cargo test -- --ignored --test-threads=1
    #[test]
    #[ignore]
    fn hw_rates() {
        let mut d = device(true);
        println!("{:?}", d.details());
        for r in RATES {
            let (x, el, err) = capture(&mut d, *r, 1.0);
            let got = x.len() as f64 / el;
            println!("{r} got {got:.0} err {err:?}");
            assert!(err.is_none());
            assert!((got / *r as f64 - 1.0).abs() < 0.03, "{r}: {got}");
        }
    }
    #[test]
    #[ignore]
    fn hw_restart() {
        let mut d = device(false);
        for i in 0..60 {
            let r = [24_000_000, 1_000_000, 50_000][i % 3];
            let (x, _, err) = capture(&mut d, r, 0.02);
            assert!(err.is_none() && !x.is_empty(), "{i}");
        }
    }
    #[test]
    #[ignore]
    fn hw_overrun_is_reported() {
        let d = device(false);
        control_out(&d.intf, REQ_STOP, 1, &[]).unwrap();
        let mut ep = d.endpoint().unwrap();
        control_out(&d.intf, REQ_START, 2, &[]).unwrap();
        std::thread::sleep(Duration::from_millis(50)); // nobody reads
        for _ in 0..TRANSFERS {
            ep.submit(Buffer::new(4096));
        }
        let (tx, rx) = channel();
        stream(ep, d.intf.clone(), 4096, 1, Arc::new(AtomicBool::new(false)), tx);
        let (mut n, mut err) = (0, None);
        for e in rx.try_iter() {
            match e {
                DeviceEvent::Data(x) => n += x.len(),
                DeviceEvent::Error(e) => err = Some(e),
                _ => {}
            }
        }
        println!("{n} {err:?}");
        assert_eq!(n, 2048);
        assert!(err.unwrap().contains("keep up"));
    }
}
