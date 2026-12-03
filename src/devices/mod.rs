//! Device framework.
//!
//! To add support for another analyser:
//! 1. Create a new file in this folder with a type implementing [`Driver`] (finds devices)
//!    and one implementing [`Device`] (runs a capture).
//! 2. Add it to [`drivers()`] below.
//!
//! A device streams raw samples as [`DeviceEvent::Data`]: `bytes_per_sample()` bytes per
//! sample, little-endian, bit n = channel n.

pub mod demo;
pub mod fx2;

use std::sync::mpsc::Sender;

#[derive(Clone, Debug, PartialEq)]
pub struct DeviceInfo {
    /// Which driver found it (see `Driver::id`).
    pub driver: &'static str,
    /// Unique id within the driver (bus location, serial...).
    pub id: String,
    /// Name shown to the person.
    pub name: String,
    /// Extra detail (USB ids, notes).
    pub detail: String,
}

#[derive(Clone, Debug)]
pub struct CaptureConfig {
    pub sample_rate: u64,
}

pub enum DeviceEvent {
    Data(Vec<u8>),
    Status(String),
    Error(String),
    /// The device stopped on its own (unplugged, finished).
    Ended,
}

pub trait Driver: Send + Sync {
    fn id(&self) -> &'static str;
    fn name(&self) -> &'static str;
    fn scan(&self) -> Vec<DeviceInfo>;
    fn open(&self, info: &DeviceInfo) -> Result<Box<dyn Device>, String>;
    /// Open it and load its firmware again, if it has any.
    fn reload(&self, info: &DeviceInfo) -> Result<Box<dyn Device>, String> {
        self.open(info)
    }
}

pub trait Device: Send {
    fn info(&self) -> &DeviceInfo;
    fn channel_count(&self) -> usize;
    fn sample_rates(&self) -> Vec<u64>;
    /// What the device reports about itself, for the Device page.
    fn details(&self) -> Vec<(String, String)> {
        Vec::new()
    }
    fn bytes_per_sample(&self) -> usize {
        if self.channel_count() > 8 {
            2
        } else {
            1
        }
    }
    /// Start streaming samples into `tx` (from a background thread).
    fn start(&mut self, cfg: &CaptureConfig, tx: Sender<DeviceEvent>) -> Result<(), String>;
    fn stop(&mut self);
}

/// Every driver the app knows. Real hardware first, the demo device last.
pub fn drivers() -> Vec<Box<dyn Driver>> {
    vec![Box::new(fx2::Fx2Driver), Box::new(demo::DemoDriver)]
}

pub fn find_driver(id: &str) -> Option<Box<dyn Driver>> {
    drivers().into_iter().find(|d| d.id() == id)
}

pub fn scan_all() -> Vec<DeviceInfo> {
    drivers().iter().flat_map(|d| d.scan()).collect()
}
