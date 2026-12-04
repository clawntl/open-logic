//! Protocol analyzers. To add one: implement [`Analyzer`] in its own file under `src/analyzers/`
//! and list it in [`KINDS`]; the Analyzers page picks it up from there.

use crate::capture::Capture;
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::Arc;

/// One decoded item.
#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    /// First sample, and one past the last.
    pub start: u64,
    pub end: u64,
    pub text: String,
    pub error: bool,
}

pub trait Analyzer: Send {
    /// Settings editor; returns true when something changed. `names` are the channel names.
    fn settings_ui(&mut self, ui: &mut egui::Ui, names: &[String]) -> bool;
    /// A copy with the current settings, to decode with on a thread.
    fn snapshot(&self) -> Box<dyn Analyzer>;
    fn decode(&self, cap: &Capture) -> Vec<Frame>;
}

pub struct Kind {
    pub name: &'static str,
    pub new: fn() -> Box<dyn Analyzer>,
}

/// Every analyzer the app offers, in menu order.
pub const KINDS: &[Kind] = &[];

/// An analyzer the user added.
pub struct Instance {
    pub name: String,
    pub analyzer: Box<dyn Analyzer>,
    pub frames: Vec<Frame>,
    pub error: Option<String>,
    rx: Option<Receiver<Vec<Frame>>>,
}

impl Instance {
    pub fn new(kind: &Kind) -> Self {
        Self { name: kind.name.into(), analyzer: (kind.new)(), frames: Vec::new(), error: None, rx: None }
    }
    pub fn busy(&self) -> bool {
        self.rx.is_some()
    }
    /// Decode on a thread. A decode still running is dropped: its result no longer applies.
    pub fn decode(&mut self, cap: Arc<Capture>, wake: impl FnOnce() + Send + 'static) {
        let (tx, rx) = channel();
        let a = self.analyzer.snapshot();
        std::thread::spawn(move || {
            let _ = tx.send(a.decode(&cap));
            drop(tx);
            wake();
        });
        self.frames.clear();
        self.error = None;
        self.rx = Some(rx);
    }
    pub fn poll(&mut self) {
        let Some(rx) = &self.rx else { return };
        match rx.try_recv() {
            Ok(f) => self.frames = f,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => self.error = Some("Decoding failed".into()),
        }
        self.rx = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Reports every edge of one channel, or panics.
    #[derive(Clone)]
    struct Edges(bool);
    impl Analyzer for Edges {
        fn settings_ui(&mut self, _: &mut egui::Ui, _: &[String]) -> bool {
            false
        }
        fn snapshot(&self) -> Box<dyn Analyzer> {
            Box::new(self.clone())
        }
        fn decode(&self, cap: &Capture) -> Vec<Frame> {
            assert!(!self.0);
            cap.edges_in(0, cap.start, cap.end).iter().map(|&e| Frame { start: e, end: e + 1, text: "edge".into(), error: false }).collect()
        }
    }

    fn run(k: &Kind) -> Instance {
        let mut cap = Capture::new(1000, 8);
        cap.push_raw(&[0, 1, 1, 0], 1);
        let mut i = Instance::new(k);
        let (tx, rx) = channel::<()>();
        i.decode(Arc::new(cap), move || drop(tx));
        assert!(i.busy());
        let _ = rx.recv_timeout(std::time::Duration::from_secs(5));
        i.poll();
        assert!(!i.busy());
        i
    }

    #[test]
    fn decodes_on_a_thread() {
        let i = run(&Kind { name: "Edges", new: || Box::new(Edges(false)) });
        assert_eq!(i.frames.iter().map(|f| f.start).collect::<Vec<_>>(), [1, 3]);
        assert!(i.error.is_none());
    }
    #[test]
    fn a_crash_is_reported() {
        let i = run(&Kind { name: "Edges", new: || Box::new(Edges(true)) });
        assert!(i.frames.is_empty() && i.error.is_some());
    }
}
