//! Protocol analysers. To add one: implement [`Decoder`] in a file under `src/analysers/` and list
//! it in [`KINDS`]; the Analysers page and the graph pick it up from there.
//!
//! A decoder runs on its own thread, straight through the signal from the start. While a capture
//! runs it waits for more signal (see [`Signal`]), so results appear as they happen.

use crate::session::Shared;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

mod can;
mod cec;
mod common;
mod dali;
mod dht;
mod dmx;
mod dshot;
mod eeprom;
mod flash;
mod halves;
mod hd44780;
mod hdlc;
mod hdr;
mod i2c;
mod i2s;
mod i3c;
mod jtag;
mod lin;
mod manchester;
mod mdio;
mod microwire;
mod midi;
mod modbus;
mod nec;
mod nmea;
mod onewire;
mod parallel;
mod ppm;
mod ps2;
mod pwm;
mod quadrature;
mod rc5;
mod rc6;
mod sbus;
mod sd;
mod sent;
mod serial;
mod signal;
mod sirc;
mod smbus;
mod spdif;
mod spi;
mod ssi;
mod stepdir;
mod swd;
mod tm1637;
mod usb;
mod wiegand;
mod ws2812;
#[cfg(test)]
mod testing;

use common::Fields;
use signal::{Signal, Stop, R};

/// A decode stops here: one analyser's results then use about 200 MB.
pub const MAX_FRAMES: usize = 4_000_000;

/// Fixed texts of results, by number, which keeps results small.
static WORDS: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());

fn word(text: &'static str) -> u16 {
    let mut w = WORDS.lock().unwrap();
    let k = w.iter().position(|x| std::ptr::eq(*x, text)).or_else(|| w.iter().position(|x| *x == text));
    k.unwrap_or_else(|| {
        w.push(text);
        w.len() - 1
    }) as u16
}
fn text(word: u16) -> &'static str {
    WORDS.lock().unwrap()[word as usize]
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Style {
    /// As the display setting says.
    Plain,
    /// A number, never a character.
    Number,
    /// Two's complement in decimal.
    Signed,
    /// Colour: bits 24 to 31 are white.
    Colour,
}

const NO_INDEX: u16 = u16::MAX;

#[derive(Clone, Debug, PartialEq)]
enum Text {
    /// The value, with words around it: "before index: value after".
    Value { bits: u8, style: Style, before: u16, after: u16, index: u16 },
    Word(u16),
    Own(Box<String>),
}

/// One decoded item.
#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    /// First sample, and how many.
    pub start: u64,
    len: u32,
    channel: u8,
    has_value: bool,
    pub error: bool,
    kind: u16,
    value: u64,
    text: Text,
}

impl Frame {
    /// One past the last sample.
    pub fn end(&self) -> u64 {
        self.start + self.len as u64
    }
    /// Channel it is drawn on.
    pub fn channel(&self) -> usize {
        self.channel as usize
    }
    pub fn kind(&self) -> &'static str {
        text(self.kind)
    }
    pub fn value(&self) -> Option<u64> {
        Some(self.value).filter(|_| self.has_value)
    }
    pub fn text(&self, display: Display) -> String {
        match &self.text {
            Text::Word(w) => text(*w).into(),
            Text::Own(s) => s.to_string(),
            Text::Value { bits, style, before, after, index } => {
                let (v, bits) = (self.value, *bits as u32);
                let value = match style {
                    Style::Number if display == Display::Ascii => Display::Hex.fmt(v, bits),
                    Style::Signed if display == Display::Dec => (((v << (64 - bits)) as i64) >> (64 - bits)).to_string(),
                    Style::Colour if bits == 32 => format!("#{:06X} W {:02X}", v & 0xFF_FFFF, v >> 24),
                    Style::Colour => format!("#{v:06X}"),
                    _ => display.fmt(v, bits),
                };
                let mut s = text(*before).to_string();
                if *index != NO_INDEX {
                    s += &format!("{index}: ");
                }
                s + &value + text(*after)
            }
        }
    }
}

/// A result being put together.
pub struct Draft {
    frame: Frame,
    end: u64,
}

/// A result on `channel` from `start` to `end`.
pub fn frame(channel: usize, start: u64, end: u64, kind: &'static str) -> Draft {
    Draft { frame: Frame { start, len: 0, channel: channel as u8, has_value: false, error: false, kind: word(kind), value: 0, text: Text::Word(word("")) }, end }
}

impl Draft {
    /// A value shown as the display setting says.
    pub fn num(mut self, v: u64, bits: u32) -> Self {
        (self.frame.value, self.frame.has_value) = (v, true);
        self.frame.text = Text::Value { bits: bits.clamp(1, 64) as u8, style: Style::Plain, before: word(""), after: word(""), index: NO_INDEX };
        self
    }
    fn style(mut self, to: Style) -> Self {
        if let Text::Value { style, .. } = &mut self.frame.text {
            *style = to;
        }
        self
    }
    /// The value is a number: never shown as a character.
    pub fn number(self) -> Self {
        self.style(Style::Number)
    }
    pub fn signed(self) -> Self {
        self.style(Style::Signed)
    }
    pub fn colour(self) -> Self {
        self.style(Style::Colour)
    }
    pub fn before(mut self, text: &'static str) -> Self {
        if let Text::Value { before, .. } = &mut self.frame.text {
            *before = word(text);
        }
        self
    }
    pub fn after(mut self, text: &'static str) -> Self {
        if let Text::Value { after, .. } = &mut self.frame.text {
            *after = word(text);
        }
        self
    }
    pub fn index(mut self, n: usize) -> Self {
        if let Text::Value { index, .. } = &mut self.frame.text {
            *index = n.min(NO_INDEX as usize - 1) as u16;
        }
        self
    }
    /// The value, for exports, of a result with a text of its own.
    pub fn value(mut self, v: u64) -> Self {
        (self.frame.value, self.frame.has_value) = (v, true);
        self
    }
    pub fn word(mut self, text: &'static str) -> Self {
        self.frame.text = Text::Word(word(text));
        self
    }
    pub fn text(mut self, text: String) -> Self {
        self.frame.text = Text::Own(Box::new(text));
        self
    }
    pub fn error(self) -> Self {
        self.bad(true)
    }
    pub fn bad(mut self, error: bool) -> Self {
        self.frame.error = error;
        self
    }
    /// For a value that failed a check: says so.
    pub fn check(self, ok: bool) -> Self {
        if ok { self } else { self.after(" (wrong)").error() }
    }
}

/// How values are shown.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Display {
    Hex,
    Dec,
    Bin,
    Ascii,
}

impl Display {
    pub const ALL: [Display; 4] = [Self::Hex, Self::Dec, Self::Bin, Self::Ascii];
    pub fn label(self) -> &'static str {
        match self {
            Self::Hex => "Hex",
            Self::Dec => "Decimal",
            Self::Bin => "Binary",
            Self::Ascii => "ASCII",
        }
    }
    fn fmt(self, v: u64, bits: u32) -> String {
        match self {
            Self::Dec => v.to_string(),
            Self::Bin => format!("0b{v:0w$b}", w = bits as usize),
            Self::Ascii if v == 0x0A => "\\n".into(),
            Self::Ascii if v == 0x0D => "\\r".into(),
            Self::Ascii if v == 0x09 => "\\t".into(),
            Self::Ascii if v == 0x20 => "' '".into(),
            Self::Ascii if (0x21..=0x7E).contains(&v) => (v as u8 as char).to_string(),
            _ => format!("0x{v:0w$X}", w = bits.div_ceil(4) as usize),
        }
    }
}

/// What an analyser found so far.
#[derive(Default)]
pub struct Results {
    /// In order of their starts.
    pub frames: VecDeque<Frame>,
    /// How many were dropped from the front, as looping drops the signal.
    pub dropped: u64,
    pub errors: usize,
    /// Why there are no (more) results.
    pub error: Option<String>,
    /// Some signal was dropped before it could be decoded.
    pub skipped: bool,
    pub done: bool,
    /// Channels with results, one bit each.
    pub channels: u64,
}

impl Results {
    fn add(&mut self, f: Frame) {
        self.errors += f.error as usize;
        self.channels |= 1u64.checked_shl(f.channel as u32).unwrap_or(0);
        let mut i = self.frames.len();
        while i > 0 && self.frames[i - 1].start > f.start {
            i -= 1;
        }
        self.frames.insert(i, f);
    }
    fn drop_before(&mut self, start: u64) {
        while let Some(f) = self.frames.front() {
            if f.start >= start {
                break;
            }
            self.errors -= f.error as usize;
            self.dropped += 1;
            self.frames.pop_front();
        }
    }
    /// Nothing reaches past the end of the capture.
    fn cut(&mut self, end: u64) {
        while self.frames.back().is_some_and(|f| f.start >= end) {
            let f = self.frames.pop_back().unwrap();
            self.errors -= f.error as usize;
        }
        for f in self.frames.iter_mut().rev().take(10_000) {
            f.len = f.len.min((end - f.start).min(u32::MAX as u64) as u32);
        }
    }
}

/// A protocol. The settings are its fields.
pub trait Decoder: Clone + Default + Serialize + DeserializeOwned + Send + 'static {
    /// Lists the settings.
    fn fields(&mut self, f: &mut Fields);
    /// Read the signal and put results. Runs until the signal stops.
    fn decode(&self, s: &mut Signal) -> R<()>;
}

/// Any [`Decoder`].
pub trait Analyser: Send {
    fn fields(&mut self, f: &mut Fields);
    fn copy(&self) -> Box<dyn Analyser>;
    fn settings(&self) -> serde_json::Value;
    fn decode(&self, s: &mut Signal) -> R<()>;
}

impl<D: Decoder> Analyser for D {
    fn fields(&mut self, f: &mut Fields) {
        Decoder::fields(self, f);
    }
    fn copy(&self) -> Box<dyn Analyser> {
        Box::new(self.clone())
    }
    fn settings(&self) -> serde_json::Value {
        serde_json::to_value(self).unwrap_or_default()
    }
    fn decode(&self, s: &mut Signal) -> R<()> {
        Decoder::decode(self, s)
    }
}

pub struct Kind {
    pub name: &'static str,
    /// Heading in the menu.
    pub group: &'static str,
    new: fn() -> Box<dyn Analyser>,
    /// From saved settings.
    load: fn(serde_json::Value) -> Result<Box<dyn Analyser>, String>,
}

const fn kind<D: Decoder>(group: &'static str, name: &'static str) -> Kind {
    Kind {
        name,
        group,
        new: || Box::new(D::default()),
        load: |v| {
            let mut d: D = serde_json::from_value(v).map_err(|e| e.to_string())?;
            Decoder::fields(&mut d, &mut Fields::Tidy);
            Ok(Box::new(d))
        },
    }
}

/// An analyser as saved in a workspace.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Saved {
    kind: String,
    settings: serde_json::Value,
    display: Display,
    on_graph: bool,
}

/// Every analyser the app offers, in menu order.
pub const KINDS: &[Kind] = &[
    kind::<serial::Serial>("Serial", "Async Serial"),
    kind::<nmea::Nmea>("Serial", "NMEA 0183 and Text"),
    kind::<modbus::Modbus>("Serial", "Modbus RTU"),
    kind::<lin::Lin>("Serial", "LIN"),
    kind::<midi::Midi>("Serial", "MIDI"),
    kind::<dmx::Dmx>("Serial", "DMX512"),
    kind::<sbus::Sbus>("Serial", "S.BUS"),
    kind::<i2c::I2c>("I2C and SPI", "I2C"),
    kind::<smbus::Smbus>("I2C and SPI", "SMBus"),
    kind::<eeprom::Eeprom>("I2C and SPI", "I2C EEPROM"),
    kind::<i3c::I3c>("I2C and SPI", "I3C"),
    kind::<tm1637::Tm1637>("I2C and SPI", "TM1637"),
    kind::<spi::Spi>("I2C and SPI", "SPI"),
    kind::<flash::Flash>("I2C and SPI", "SPI Flash"),
    kind::<microwire::Microwire>("I2C and SPI", "Microwire EEPROM"),
    kind::<ssi::Ssi>("I2C and SPI", "SSI Encoder"),
    kind::<can::Can>("Buses", "CAN"),
    kind::<onewire::OneWire>("Buses", "1-Wire"),
    kind::<usb::Usb>("Buses", "USB"),
    kind::<ps2::Ps2>("Buses", "PS/2"),
    kind::<mdio::Mdio>("Buses", "MDIO"),
    kind::<sd::Sd>("Buses", "SD Card Command"),
    kind::<hdlc::Hdlc>("Buses", "HDLC"),
    kind::<parallel::Parallel>("Buses", "Parallel"),
    kind::<hd44780::Hd44780>("Buses", "HD44780"),
    kind::<jtag::Jtag>("Debug", "JTAG"),
    kind::<swd::Swd>("Debug", "SWD"),
    kind::<i2s::I2s>("Audio and Video", "I2S and PCM"),
    kind::<spdif::Spdif>("Audio and Video", "S/PDIF"),
    kind::<cec::Cec>("Audio and Video", "HDMI CEC"),
    kind::<ws2812::Ws2812>("Lighting and Remotes", "WS2812 LEDs"),
    kind::<dali::Dali>("Lighting and Remotes", "DALI"),
    kind::<nec::Nec>("Lighting and Remotes", "IR NEC"),
    kind::<rc5::Rc5>("Lighting and Remotes", "IR RC-5"),
    kind::<rc6::Rc6>("Lighting and Remotes", "IR RC-6"),
    kind::<sirc::Sirc>("Lighting and Remotes", "IR SIRC"),
    kind::<dht::Dht>("Sensors and Motors", "DHT11 and DHT22"),
    kind::<sent::Sent>("Sensors and Motors", "SENT"),
    kind::<wiegand::Wiegand>("Sensors and Motors", "Wiegand"),
    kind::<quadrature::Quadrature>("Sensors and Motors", "Quadrature"),
    kind::<stepdir::StepDir>("Sensors and Motors", "Step and Direction"),
    kind::<pwm::Pwm>("Sensors and Motors", "PWM"),
    kind::<ppm::Ppm>("Sensors and Motors", "PPM"),
    kind::<dshot::Dshot>("Sensors and Motors", "DShot"),
    kind::<manchester::Manchester>("Line Codes", "Manchester"),
];

/// An analyser the user added.
pub struct Instance {
    pub name: String,
    analyser: Box<dyn Analyser>,
    pub display: Display,
    pub on_graph: bool,
    results: Arc<Mutex<Results>>,
    /// Tells the decoder's thread to stop.
    stop: Arc<AtomicBool>,
}

impl Drop for Instance {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Instance {
    pub fn new(kind: &Kind) -> Self {
        Self::with(kind.name.into(), (kind.new)())
    }
    fn with(name: String, analyser: Box<dyn Analyser>) -> Self {
        Self { name, analyser, display: Display::Hex, on_graph: true, results: Arc::new(Mutex::new(Results { done: true, ..Default::default() })), stop: Default::default() }
    }
    /// The same analyser and settings, without results.
    pub fn copy(&self) -> Self {
        let mut i = Self::with(self.name.clone(), self.analyser.copy());
        (i.display, i.on_graph) = (self.display, self.on_graph);
        i
    }
    pub fn save(&self) -> Saved {
        Saved { kind: self.name.clone(), settings: self.analyser.settings(), display: self.display, on_graph: self.on_graph }
    }
    pub fn load(s: &Saved) -> Result<Self, String> {
        let k = KINDS.iter().find(|k| k.name == s.kind).ok_or_else(|| format!("There is no analyser called {}", s.kind))?;
        let mut i = Self::with(s.kind.clone(), (k.load)(s.settings.clone()).map_err(|e| format!("{}: {e}", s.kind))?);
        (i.display, i.on_graph) = (s.display, s.on_graph);
        Ok(i)
    }
    /// Settings editor; true when something changed. `names` are the channel names.
    pub fn settings_ui(&mut self, ui: &mut egui::Ui, names: &[String]) -> bool {
        egui::Grid::new("settings")
            .num_columns(2)
            .spacing([16.0, 5.0])
            .show(ui, |ui| {
                let mut f = Fields::Ui { ui, names, changed: false };
                self.analyser.fields(&mut f);
                matches!(f, Fields::Ui { changed: true, .. })
            })
            .inner
    }
    pub fn results(&self) -> MutexGuard<'_, Results> {
        self.results.lock().unwrap()
    }
    pub fn shared_results(&self) -> Arc<Mutex<Results>> {
        self.results.clone()
    }
    pub fn busy(&self) -> bool {
        !self.results().done
    }
    /// Drop the results, and stop the decoder.
    pub fn clear(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        self.results = Arc::new(Mutex::new(Results { done: true, ..Default::default() }));
    }
    /// Decode the capture, and what is added to it. `wake` is called when that is finished.
    pub fn decode(&mut self, shared: Arc<Mutex<Shared>>, wake: impl FnOnce() + Send + 'static) {
        self.clear();
        self.stop = Default::default();
        self.results = Default::default();
        let (a, results, stop) = (self.analyser.copy(), self.results.clone(), self.stop.clone());
        std::thread::spawn(move || {
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(&*a, &shared, &results, &stop))).map_err(|_| {
                let mut r = results.lock().unwrap_or_else(|e| e.into_inner());
                r.error = Some("Decoding failed".into());
                r.done = true;
            });
            wake();
        });
    }
}

fn run(a: &dyn Analyser, shared: &Arc<Mutex<Shared>>, results: &Arc<Mutex<Results>>, stop: &Arc<AtomicBool>) {
    loop {
        let mut s = Signal::new(shared.clone(), results.clone(), stop.clone());
        let error = match a.decode(&mut s) {
            Ok(()) | Err(Stop::End) => None,
            Err(Stop::Lost) if !stop.load(Ordering::Relaxed) => {
                results.lock().unwrap().skipped = true;
                continue;
            }
            Err(Stop::Lost) => None,
            Err(Stop::Config(e)) => Some(e),
            Err(Stop::Full) => Some(format!("Stopped after {MAX_FRAMES} results.")),
        };
        let (start, end) = {
            let g = shared.lock().unwrap();
            (g.capture.start, g.capture.end)
        };
        let mut r = results.lock().unwrap();
        r.error = error;
        r.drop_before(start);
        r.cut(end);
        r.done = true;
        return;
    }
}

pub const CSV_HEAD: &str = "Start [s],Duration [s],Channel,Type,Value,Text,Error\n";

/// One result as a row of a table. Times are from the trigger or the start, like on the graph.
pub fn csv(f: &Frame, display: Display, names: &[String], rate: f64, reference: u64) -> String {
    let q = |s: &str| format!("\"{}\"", s.replace('"', "\"\""));
    format!(
        "{:.9},{:.9},{},{},{},{},{}\n",
        (f.start as f64 - reference as f64) / rate,
        f.len as f64 / rate,
        q(names.get(f.channel()).map(|s| s.as_str()).unwrap_or("")),
        f.kind(),
        f.value().map(|v| format!("0x{v:X}")).unwrap_or_default(),
        q(&f.text(display)),
        if f.error { "1" } else { "" }
    )
}

#[cfg(test)]
mod tests {
    use super::testing::{live, results, Rng};
    use super::*;
    use crate::capture::Capture;
    use crate::session::{Runner, State};

    /// Reports every edge of one channel, or panics.
    #[derive(Clone, Default, Serialize, Deserialize)]
    struct Edges {
        crash: bool,
    }
    impl Decoder for Edges {
        fn fields(&mut self, _: &mut Fields) {}
        fn decode(&self, s: &mut Signal) -> R<()> {
            assert!(!self.crash);
            s.open(&[0])?;
            let mut e = s.start();
            loop {
                e = s.next_edge(0, e)?;
                s.put(common::frame(0, e, e + 1, "edge").text("a \"b\"".into()))?;
            }
        }
    }
    const EDGES: Kind = kind::<Edges>("", "Edges");

    fn wait(i: &Instance, done: impl Fn(&Results) -> bool) {
        for _ in 0..300 {
            if done(&i.results()) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("no result");
    }
    fn capture(data: &[u8]) -> Capture {
        let mut cap = Capture::new(1000, 8);
        cap.push_raw(data, 1);
        cap
    }

    #[test]
    fn decodes_on_a_thread() {
        let mut i = Instance::new(&EDGES);
        assert!(!i.busy());
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        i.decode(Runner::new(capture(&[0, 1, 1, 0])).shared, move || drop(tx));
        let _ = rx.recv_timeout(std::time::Duration::from_secs(5));
        assert!(!i.busy());
        let r = i.results();
        assert_eq!(r.frames.iter().map(|f| f.start).collect::<Vec<_>>(), [1, 3]);
        assert!(r.error.is_none());
        assert_eq!(csv(&r.frames[1], Display::Hex, &["x".into()], 1000.0, 1), "0.002000000,0.001000000,\"x\",edge,,\"a \"\"b\"\"\",\n");
    }
    #[test]
    fn a_crash_is_reported() {
        let mut i = Instance::new(&EDGES);
        i.analyser = Box::new(Edges { crash: true });
        i.decode(Runner::new(capture(&[0, 1])).shared, || {});
        wait(&i, |r| r.done);
        assert!(i.results().error.is_some());
    }
    /// Results appear during a capture, and go when looping drops their signal.
    #[test]
    fn while_capturing() {
        let shared = Runner::new(Capture::new(1000, 8)).shared;
        shared.lock().unwrap().state = State::Running { waiting_for_trigger: true };
        let mut i = Instance::new(&EDGES);
        i.decode(shared.clone(), || {});
        shared.lock().unwrap().capture.push_raw(&[0, 1, 0], 1);
        std::thread::sleep(std::time::Duration::from_millis(60));
        assert!(i.results().frames.is_empty() && i.busy());
        shared.lock().unwrap().state = State::Running { waiting_for_trigger: false };
        wait(&i, |r| r.frames.len() == 2);
        shared.lock().unwrap().capture.push_raw(&[1, 0], 1);
        wait(&i, |r| r.frames.len() == 4);
        shared.lock().unwrap().capture.trim_before(2);
        wait(&i, |r| r.frames.len() == 3 && r.dropped == 1);
        assert!(i.busy() && !i.results().skipped);
        // dropped before it was decoded
        {
            let mut g = shared.lock().unwrap();
            g.capture.push_raw(&[1; 50], 1);
            g.capture.trim_before(20);
            g.capture.push_raw(&[0, 1, 0, 1], 1);
        }
        wait(&i, |r| r.skipped && r.frames.len() == 4);
        // the last sample is cut off at the end
        {
            let mut g = shared.lock().unwrap();
            g.capture.end -= 1;
            g.state = State::Done;
        }
        wait(&i, |r| r.done && r.frames.len() == 3);
    }

    #[test]
    fn saved_settings() {
        for (n, k) in KINDS.iter().enumerate() {
            assert!(KINDS[..n].iter().all(|o| o.name != k.name));
            let i = Instance::new(k);
            let back = Instance::load(&i.save()).unwrap();
            // the defaults are in range, and come back
            assert_eq!(back.analyser.settings(), i.analyser.settings(), "{}", k.name);
        }
        let mut s = Instance::new(KINDS.iter().find(|k| k.name == "SPI").unwrap()).save();
        // None, values out of range, and settings this version doesn't know
        s.settings = serde_json::json!({ "cs": null, "bits": 0, "mode": 9, "new": 1 });
        let v = Instance::load(&s).unwrap().analyser.settings();
        assert_eq!((&v["cs"], &v["bits"], &v["mode"], &v["clk"]), (&serde_json::Value::Null, &1.into(), &0.into(), &3.into()));
        s.kind = "Nope".into();
        assert!(Instance::load(&s).is_err());
    }

    #[test]
    fn small_results() {
        assert!(std::mem::size_of::<Frame>() <= 48, "{}", std::mem::size_of::<Frame>());
    }

    /// The demo device's signals, decoded with the default settings (and 1 Mbit/s serial).
    #[test]
    fn demo_signals() {
        for rate in [24_000_000, 12_000_000, 8_000_000] {
            let mut cap = Capture::new(rate, 8);
            let pattern = crate::devices::demo::pattern(rate);
            cap.push_raw(&pattern, 1);
            cap.push_raw(&pattern, 1);
            let texts = |a: &dyn Analyser, d: Display| results(a, &cap).frames.iter().inspect(|f| assert!(!f.error, "{rate} {f:?}")).map(|f| f.text(d)).collect::<Vec<_>>().join(" ");
            let s = serial::Serial { baud: 1_000_000, ..Default::default() };
            assert_eq!(texts(&s, Display::Ascii), "H i ' ' L o g i c ! H i ' ' L o g i c !");
            let one = "Start Write 0x50 ACK 0x10 ACK 0x42 ACK Stop Start Read 0x50 ACK 0x7F NAK Stop";
            assert_eq!(texts(&i2c::I2c::default(), Display::Hex), format!("{one} {one}"));
            let one = "0x9F 0xFF 0x00 0xEF 0x00 0x40 0x00 0x18";
            assert_eq!(texts(&spi::Spi::default(), Display::Hex), format!("{one} {one}"));
        }
    }

    fn noise_signal(run: u32, rnd: &mut Rng) -> Capture {
        let mut data = Vec::new();
        let mut v = 0u8;
        while data.len() < 20_000 {
            let x = rnd.next();
            v ^= 1 << (x & 7);
            data.extend(std::iter::repeat_n(v, 1 + ((x >> 8) as usize % (1 << (run % 9)))));
        }
        let rate = [50_000, 1_000_000, 24_000_000][run as usize % 3];
        let mut cap = Capture::new(rate, 8);
        cap.push_raw(&data, 1);
        if run % 2 == 0 {
            cap.trim_before(777);
        }
        cap
    }

    /// Any signal: no panic, frames in order and inside the capture.
    #[test]
    fn noise() {
        let mut rnd = Rng(1);
        for run in 0..60u32 {
            let cap = noise_signal(run, &mut rnd);
            for k in KINDS {
                let f = results(&*(k.new)(), &cap).frames;
                for f in &f {
                    assert!(f.start >= cap.start && f.end() <= cap.end && f.start < cap.end, "{} {f:?}", k.name);
                }
                assert!(f.iter().zip(f.iter().skip(1)).all(|(a, b)| a.start <= b.start), "{}", k.name);
            }
        }
    }
    /// Decoding a growing capture finds the same as decoding all of it.
    #[test]
    fn live_is_the_same() {
        let mut rnd = Rng(2);
        for run in [1, 5, 8, 13, 16] {
            let cap = noise_signal(run, &mut rnd);
            std::thread::scope(|s| {
                for k in KINDS {
                    let cap = &cap;
                    s.spawn(move || {
                        let a = (k.new)();
                        let (x, y) = (results(&*a, cap), live(&*a, cap, 23));
                        assert!(x.frames == y.frames && x.error == y.error && x.errors == y.errors, "{} run {run}", k.name);
                    });
                }
            });
        }
    }
}
