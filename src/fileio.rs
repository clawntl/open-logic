//! Saving, loading and exporting captures.

use crate::capture::Capture;
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::Path;

#[derive(Serialize, Deserialize)]
pub struct CaptureFile {
    pub format: String,
    pub version: u32,
    pub names: Vec<String>,
    pub notes: String,
    pub capture: Capture,
}

pub fn save(path: &Path, cap: &Capture, names: &[String], notes: &str) -> Result<(), String> {
    let f = CaptureFile { format: "open-logic-capture".into(), version: 1, names: names.to_vec(), notes: notes.into(), capture: cap.clone() };
    let file = std::fs::File::create(path).map_err(|e| e.to_string())?;
    serde_json::to_writer(std::io::BufWriter::new(file), &f).map_err(|e| e.to_string())
}

pub fn load(path: &Path) -> Result<CaptureFile, String> {
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let f: CaptureFile = serde_json::from_reader(std::io::BufReader::new(file)).map_err(|e| format!("Not a capture file: {e}"))?;
    if f.format != "open-logic-capture" {
        return Err("Not an Open Logic capture".into());
    }
    Ok(f)
}

/// Raw digital export: one row per change, like the original's CSV export
/// ("Time [s]" then one column per channel).
pub fn export_csv(path: &Path, cap: &Capture, names: &[String]) -> Result<(), String> {
    let file = std::fs::File::create(path).map_err(|e| e.to_string())?;
    let mut w = std::io::BufWriter::new(file);
    let n = cap.num_channels();
    let mut header = String::from("Time [s]");
    for i in 0..n {
        header += &format!(",{}", names.get(i).cloned().unwrap_or(format!("Channel {i}")));
    }
    writeln!(w, "{header}").map_err(|e| e.to_string())?;
    let mut idx = vec![0usize; n];
    let mut levels: Vec<bool> = cap.channels.iter().map(|c| c.initial).collect();
    let mut t = cap.start;
    loop {
        let mut row = format!("{:.9}", (t - cap.start) as f64 / cap.sample_rate as f64);
        for l in &levels {
            row += if *l { ",1" } else { ",0" };
        }
        writeln!(w, "{row}").map_err(|e| e.to_string())?;
        let next = (0..n).filter_map(|c| cap.channels[c].edges.get(idx[c]).copied()).min();
        let Some(nt) = next else { break };
        for c in 0..n {
            while cap.channels[c].edges.get(idx[c]) == Some(&nt) {
                levels[c] = !levels[c];
                idx[c] += 1;
            }
        }
        t = nt;
    }
    Ok(())
}
