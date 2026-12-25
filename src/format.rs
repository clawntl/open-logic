//! Number formatting helpers.

pub fn rate(hz: u64) -> String {
    if hz >= 1_000_000 && hz % 1_000_000 == 0 {
        format!("{} MS/s", hz / 1_000_000)
    } else if hz >= 1_000_000 {
        format!("{:.3} MS/s", hz as f64 / 1e6)
    } else if hz >= 1000 {
        format!("{} kS/s", hz / 1000)
    } else {
        format!("{hz} S/s")
    }
}

/// Time with a unit and about 4 significant digits, for how long something is.
pub fn time(s: f64) -> String {
    with_unit(s, 4)
}

/// Time with a unit, exact enough to tell neighbours apart, for when something is.
pub fn moment(s: f64) -> String {
    with_unit(s, 7)
}

fn with_unit(s: f64, digits: i32) -> String {
    let a = s.abs();
    let (v, u) = if a == 0.0 {
        return "0 s".into();
    } else if a >= 1.0 {
        (s, "s")
    } else if a >= 1e-3 {
        (s * 1e3, "ms")
    } else if a >= 1e-6 {
        (s * 1e6, "µs")
    } else {
        (s * 1e9, "ns")
    };
    format!("{} {u}", trim(v, digits))
}

pub fn freq(hz: f64) -> String {
    let (v, u) = if hz >= 1e6 {
        (hz / 1e6, "MHz")
    } else if hz >= 1e3 {
        (hz / 1e3, "kHz")
    } else {
        (hz, "Hz")
    };
    format!("{} {u}", trim(v, 4))
}

fn trim(v: f64, sig: i32) -> String {
    let a = v.abs();
    let digits = if a == 0.0 { 0 } else { (sig - 1 - a.log10().floor() as i32).clamp(0, 6) };
    let s = format!("{:.*}", digits as usize, v);
    if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    } else {
        s
    }
}

/// Pick a "nice" tick step (1, 2, 5 × 10^n seconds) near `approx`.
pub fn nice_step(approx: f64) -> f64 {
    let p = 10f64.powf(approx.log10().floor());
    for m in [1.0, 2.0, 5.0, 10.0] {
        if p * m >= approx {
            return p * m;
        }
    }
    p * 10.0
}
