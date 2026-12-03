//! Driver for Cypress FX2-based 8-channel analysers (Saleae Logic compatible clones,
//! USB 0925:3881, and blank FX2 boards 04b4:8613), using our own Open Logic firmware.
//! See `fx2_firmware.rs` for the firmware and its command protocol.

use super::{fx2_firmware, CaptureConfig, Device, DeviceEvent, DeviceInfo, Driver};
use nusb::transfer::{Buffer, Bulk, ControlOut, ControlType, In, Out, Recipient};
use nusb::MaybeFuture;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::time::Duration;

const KNOWN_IDS: &[(u16, u16, &str)] = &[
    (0x0925, 0x3881, "8-channel FX2 analyser (Saleae Logic compatible)"),
    (0x04B4, 0x8613, "Blank Cypress FX2 board"),
];

const EP_CMD_OUT: u8 = 0x01;
const EP_DATA_IN: u8 = 0x86;
const TRANSFER_SIZE: usize = 256 * 1024;
const TRANSFERS_IN_FLIGHT: usize = 16;

/// Sample rates (Hz). The original accepts rates that divide 48 MHz (plus 100/50/25 kHz);
/// see MECHANICS.md, LogicDevice::StartSampling @0x180624e20.
pub const RATES: &[u64] = &[
    24_000_000, 16_000_000, 12_000_000, 8_000_000, 6_000_000, 4_000_000, 3_000_000, 2_000_000,
    1_000_000, 500_000, 250_000, 200_000, 100_000, 50_000, 25_000,
];

pub struct Fx2Driver;

impl Driver for Fx2Driver {
    fn id(&self) -> &'static str {
        "fx2"
    }
    fn name(&self) -> &'static str {
        "Cypress FX2 (Open Logic firmware)"
    }
    fn scan(&self) -> Vec<DeviceInfo> {
        let Ok(list) = nusb::list_devices().wait() else { return vec![] };
        list.filter_map(|d| {
            let (vid, pid) = (d.vendor_id(), d.product_id());
            let (_, _, label) = KNOWN_IDS.iter().find(|(v, p, _)| *v == vid && *p == pid)?;
            Some(DeviceInfo {
                driver: "fx2",
                id: format!("{:?}", d.id()),
                name: "Logic 8 (FX2)".into(),
                detail: format!(
                    "{label} — USB {vid:04x}:{pid:04x}{}",
                    d.serial_number().map(|s| format!(", serial {s}")).unwrap_or_default()
                ),
            })
        })
        .collect()
    }
    fn open(&self, info: &DeviceInfo) -> Result<Box<dyn Device>, String> {
        let list = nusb::list_devices().wait().map_err(|e| e.to_string())?;
        let dinfo = list
            .into_iter()
            .find(|d| format!("{:?}", d.id()) == info.id)
            .ok_or("The analyser was unplugged")?;
        let dev = dinfo.open().wait().map_err(|e| {
            format!(
                "Couldn't open the analyser ({e}). On Windows it needs the WinUSB driver \
                 (installed by the original software, or with Zadig)."
            )
        })?;
        let intf = dev.claim_interface(0).wait().map_err(|e| format!("Couldn't claim the analyser: {e}"))?;
        upload_firmware(&intf)?;
        // Give the firmware a moment to configure the chip.
        std::thread::sleep(Duration::from_millis(300));
        intf.set_alt_setting(1)
            .wait()
            .map_err(|e| format!("Couldn't select the data interface: {e}"))?;
        Ok(Box::new(Fx2Device { info: info.clone(), intf, running: None }))
    }
}

fn upload_firmware(intf: &nusb::Interface) -> Result<(), String> {
    let write = |addr: u16, data: &[u8]| {
        intf.control_out(
            ControlOut {
                control_type: ControlType::Vendor,
                recipient: Recipient::Device,
                request: 0xA0, // FX2 built-in "firmware load" request
                value: addr,
                index: 0,
                data,
            },
            Duration::from_millis(1000),
        )
        .wait()
        .map_err(|e| format!("Firmware upload failed: {e}"))
    };
    let fw = fx2_firmware::build();
    write(0xE600, &[0x01])?; // hold the 8051 in reset
    for (i, chunk) in fw.chunks(4096).enumerate() {
        write(fx2_firmware::LOAD_ADDRESS + (i * 4096) as u16, chunk)?;
    }
    write(0xE600, &[0x00])?; // run
    Ok(())
}

struct Fx2Device {
    info: DeviceInfo,
    intf: nusb::Interface,
    running: Option<(Arc<AtomicBool>, std::thread::JoinHandle<()>)>,
}

impl Fx2Device {
    fn send(&self, cmd: &[u8]) -> Result<(), String> {
        let mut ep = self
            .intf
            .endpoint::<Bulk, Out>(EP_CMD_OUT)
            .map_err(|e| format!("Command endpoint missing: {e}"))?;
        let mut buf = Buffer::new(cmd.len());
        buf.extend_from_slice(cmd);
        ep.transfer_blocking(buf, Duration::from_millis(1000))
            .status
            .map_err(|e| format!("Command failed: {e}"))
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
    fn start(&mut self, cfg: &CaptureConfig, tx: Sender<DeviceEvent>) -> Result<(), String> {
        self.stop();
        let cmd = fx2_firmware::start_command(cfg.sample_rate)?;
        let mut ep = self
            .intf
            .endpoint::<Bulk, In>(EP_DATA_IN)
            .map_err(|e| format!("Data endpoint missing: {e}"))?;
        // Queue reads before starting, so no sample is lost.
        for _ in 0..TRANSFERS_IN_FLIGHT {
            ep.submit(Buffer::new(TRANSFER_SIZE));
        }
        self.send(&cmd)?;
        let stop = Arc::new(AtomicBool::new(false));
        let stop2 = stop.clone();
        let handle = std::thread::spawn(move || {
            let _ = tx.send(DeviceEvent::Status("Capturing".into()));
            while !stop2.load(Ordering::Relaxed) {
                let Some(c) = ep.wait_next_complete(Duration::from_millis(500)) else { continue };
                match c.status {
                    Ok(()) => {
                        let data = c.buffer.into_vec();
                        if !data.is_empty() && tx.send(DeviceEvent::Data(data)).is_err() {
                            break;
                        }
                        ep.submit(Buffer::new(TRANSFER_SIZE));
                    }
                    Err(e) => {
                        let _ = tx.send(DeviceEvent::Error(format!("USB transfer error: {e}")));
                        let _ = tx.send(DeviceEvent::Ended);
                        break;
                    }
                }
            }
            ep.cancel_all();
        });
        self.running = Some((stop, handle));
        Ok(())
    }
    fn stop(&mut self) {
        if let Some((stop, h)) = self.running.take() {
            stop.store(true, Ordering::Relaxed);
            let _ = h.join();
            let _ = self.send(&[fx2_firmware::CMD_STOP]);
        }
    }
}

impl Drop for Fx2Device {
    fn drop(&mut self) {
        self.stop();
    }
}
