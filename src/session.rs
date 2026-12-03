//! Runs a capture: takes samples from a device and applies the capture mode
//! (Looping / Timer / Trigger, the original's three modes) on a background thread.

use crate::capture::{Capture, TriggerKind};
use crate::devices::{CaptureConfig, Device, DeviceEvent};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mode {
    /// Continuous recording; keeps the newest `buffer_s` seconds.
    Looping { buffer_s: f64 },
    /// Capture for a fixed duration.
    Timer { duration_s: f64 },
    /// Record until the trigger is found, then for `after_s` seconds more.
    Trigger { ch: usize, kind: TriggerKind, after_s: f64, pre_s: f64 },
}

impl Mode {
    pub fn name(&self) -> &'static str {
        match self {
            Mode::Looping { .. } => "Looping",
            Mode::Timer { .. } => "Timer",
            Mode::Trigger { .. } => "Trigger",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum State {
    Idle,
    Running { waiting_for_trigger: bool },
    Done,
    Failed(String),
}

pub struct Shared {
    pub capture: Capture,
    pub state: State,
    pub status: String,
    /// Bumped whenever new data arrives (analyzers re-run when it changes).
    pub generation: u64,
}

pub struct Runner {
    pub shared: Arc<Mutex<Shared>>,
    stop_tx: Option<std::sync::mpsc::Sender<()>>,
    thread: Option<std::thread::JoinHandle<Box<dyn Device>>>,
}

impl Runner {
    pub fn new(capture: Capture) -> Self {
        Self {
            shared: Arc::new(Mutex::new(Shared { capture, state: State::Idle, status: String::new(), generation: 1 })),
            stop_tx: None,
            thread: None,
        }
    }

    pub fn is_running(&self) -> bool {
        self.thread.is_some()
    }

    /// Start capturing. The device is handed back by [`Runner::stop`] / [`Runner::poll_finished`].
    pub fn start(&mut self, mut device: Box<dyn Device>, rate: u64, mode: Mode) -> Result<(), (String, Box<dyn Device>)> {
        let nch = device.channel_count();
        let bps = device.bytes_per_sample();
        {
            let mut s = self.shared.lock().unwrap();
            s.capture = Capture::new(rate, nch);
            s.state = State::Running { waiting_for_trigger: matches!(mode, Mode::Trigger { .. }) };
            s.status = "Starting…".into();
            s.generation += 1;
        }
        let (tx, rx) = channel();
        if let Err(e) = device.start(&CaptureConfig { sample_rate: rate }, tx) {
            self.shared.lock().unwrap().state = State::Failed(e.clone());
            return Err((e, device));
        }
        let (stop_tx, stop_rx) = channel::<()>();
        let shared = self.shared.clone();
        self.thread = Some(std::thread::spawn(move || {
            run(device, rx, stop_rx, shared, rate, bps, mode)
        }));
        self.stop_tx = Some(stop_tx);
        Ok(())
    }

    /// Ask the capture to stop and wait for it; returns the device.
    pub fn stop(&mut self) -> Option<Box<dyn Device>> {
        if let Some(t) = self.stop_tx.take() {
            let _ = t.send(());
        }
        self.thread.take().and_then(|h| h.join().ok())
    }

    /// If the capture finished by itself, collect the device.
    pub fn poll_finished(&mut self) -> Option<Box<dyn Device>> {
        if self.thread.as_ref().is_some_and(|t| t.is_finished()) {
            self.stop_tx = None;
            return self.thread.take().and_then(|h| h.join().ok());
        }
        None
    }
}

fn run(
    mut device: Box<dyn Device>,
    rx: Receiver<DeviceEvent>,
    stop_rx: Receiver<()>,
    shared: Arc<Mutex<Shared>>,
    rate: u64,
    bps: usize,
    mode: Mode,
) -> Box<dyn Device> {
    let mut trigger_scan_from = 0u64;
    let mut failure = None;
    let mut stopped = false;
    loop {
        if stop_rx.try_recv().is_ok() {
            stopped = true;
            break;
        }
        let ev = match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(ev) => ev,
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => break,
        };
        let mut s = shared.lock().unwrap();
        match ev {
            DeviceEvent::Data(d) => {
                s.capture.push_raw(&d, bps);
                s.generation += 1;
                let (start, end) = (s.capture.start, s.capture.end);
                let secs = |x: f64| (x * rate as f64) as u64;
                let mut finished = false;
                match mode {
                    Mode::Looping { buffer_s } => {
                        let keep = secs(buffer_s).max(1);
                        if end - start > keep + keep / 10 {
                            s.capture.trim_before(end - keep);
                        }
                        s.status = format!("Looping — {:.2} s in buffer", s.capture.duration_s());
                    }
                    Mode::Timer { duration_s } => {
                        let want = secs(duration_s).max(1);
                        s.status = format!("Recording {:.1} / {:.1} s", (end - start) as f64 / rate as f64, duration_s);
                        if end - start >= want {
                            s.capture.end = start + want;
                            finished = true;
                        }
                    }
                    Mode::Trigger { ch, kind, after_s, pre_s } => {
                        if s.capture.trigger.is_none() {
                            if let Some(t) = s.capture.find_trigger(ch, kind, trigger_scan_from) {
                                s.capture.trigger = Some(t);
                                s.state = State::Running { waiting_for_trigger: false };
                            } else {
                                trigger_scan_from = end.saturating_sub(1);
                                let keep = secs(pre_s).max(1);
                                if end - start > keep * 2 {
                                    s.capture.trim_before(end - keep);
                                }
                                s.status = "Waiting for trigger…".into();
                            }
                        }
                        if let Some(t) = s.capture.trigger {
                            let pre = t.saturating_sub(secs(pre_s));
                            s.capture.trim_before(pre);
                            let stop_at = t + secs(after_s).max(1);
                            s.status = "Triggered — recording".into();
                            if end >= stop_at {
                                s.capture.end = stop_at;
                                finished = true;
                            }
                        }
                    }
                }
                if finished {
                    break;
                }
            }
            DeviceEvent::Status(m) => s.status = m,
            DeviceEvent::Error(e) => failure = Some(e),
            DeviceEvent::Ended => break,
        }
    }
    device.stop();
    if stopped {
        // Samples taken before the stop but not processed yet.
        let mut s = shared.lock().unwrap();
        for ev in rx.try_iter() {
            match ev {
                DeviceEvent::Data(d) => s.capture.push_raw(&d, bps),
                DeviceEvent::Error(e) => failure = Some(e),
                _ => {}
            }
        }
        let (start, end) = (s.capture.start, s.capture.end);
        if let Mode::Looping { buffer_s } = mode {
            let keep = ((buffer_s * rate as f64) as u64).max(1);
            if end - start > keep {
                s.capture.trim_before(end - keep);
            }
        }
    }
    // Drop edges recorded past the end point (Timer/Trigger cut).
    let mut s = shared.lock().unwrap();
    let end = s.capture.end;
    for c in &mut s.capture.channels {
        let k = c.edges.partition_point(|&e| e < end);
        c.edges.truncate(k);
    }
    s.generation += 1;
    if let Some(e) = failure {
        s.state = State::Failed(e.clone());
        s.status = e;
    } else {
        s.state = State::Done;
        s.status = format!("Captured {:.3} s", s.capture.duration_s());
    }
    device
}
