#![allow(dead_code)]
//! Logika osciloskopa (bez sučelja): okidanje, mjerenja, skaliranje 1-2-5.

/// Vrijednost kao tekst koji simulator razumije: 500u, 2m, 1, 10k, 1meg.
pub fn spice_str(v: f64) -> String {
    if v == 0.0 || !v.is_finite() {
        return "0".into();
    }
    let a = v.abs();
    let (m, s) = if a >= 1e9 {
        (1e9, "G")
    } else if a >= 1e6 {
        (1e6, "meg")
    } else if a >= 1e3 {
        (1e3, "k")
    } else if a >= 1.0 {
        (1.0, "")
    } else if a >= 1e-3 {
        (1e-3, "m")
    } else if a >= 1e-6 {
        (1e-6, "u")
    } else if a >= 1e-9 {
        (1e-9, "n")
    } else {
        (1e-12, "p")
    };
    let x = format!("{:.3}", v / m);
    let x = x.trim_end_matches('0').trim_end_matches('.');
    format!("{x}{s}")
}

/// Sljedeća (ili prethodna) vrijednost u nizu 1-2-5.
pub fn step_nice(v: f64, up: bool) -> f64 {
    let v = v.max(1e-12);
    let e = v.log10().floor();
    let base = 10f64.powf(e);
    let m = v / base; // [1, 10)
    let seq: [f64; 4] = [1.0, 2.0, 5.0, 10.0];
    // najbliži član niza
    let mut idx = 0;
    let mut best = f64::MAX;
    for (i, s) in seq.iter().enumerate() {
        let d = (m.ln() - s.ln()).abs();
        if d < best {
            best = d;
            idx = i;
        }
    }
    let ni = if up { idx as i32 + 1 } else { idx as i32 - 1 };
    let val = if ni < 0 {
        0.5 * base // 5 prethodne dekade
    } else if ni > 3 {
        2.0 * 10.0 * base
    } else {
        seq[ni as usize] * base
    };
    // zaokruži na točan član niza
    let ex = val.log10().floor();
    let mm = (val / 10f64.powf(ex) * 1000.0).round() / 1000.0;
    mm * 10f64.powf(ex)
}

/// Prvi prolaz signala kroz razinu (linearna interpolacija vremena) u [t_from, t_to].
pub fn cross_time(t: &[f64], v: &[f64], level: f64, rising: bool, t_from: f64, t_to: f64) -> Option<f64> {
    let n = t.len().min(v.len());
    for i in 1..n {
        if t[i] < t_from {
            continue;
        }
        if t[i - 1] > t_to {
            break;
        }
        let (p, c) = (v[i - 1], v[i]);
        let hit = if rising { p < level && c >= level } else { p > level && c <= level };
        if hit {
            let f = if (c - p).abs() < 1e-30 { 0.0 } else { (level - p) / (c - p) };
            let tc = t[i - 1] + f * (t[i] - t[i - 1]);
            if tc >= t_from && tc <= t_to {
                return Some(tc);
            }
        }
    }
    None
}

pub struct Window {
    /// vrijeme na lijevom rubu zaslona
    pub t_left: f64,
    pub triggered: bool,
}

/// Okidanje: okidna točka je 1 podjela od lijevog ruba. Bez okidanja zaslon počinje od `delay`.
pub fn window(t: &[f64], v: &[f64], level: f64, rising: bool, delay: f64, tdiv: f64) -> Window {
    let t_end = t.last().copied().unwrap_or(0.0);
    let from = delay + tdiv;
    let to = (t_end - 9.0 * tdiv).max(from);
    match cross_time(t, v, level, rising, from, to) {
        Some(tc) => Window { t_left: tc - tdiv, triggered: true },
        None => Window { t_left: delay, triggered: false },
    }
}

/// Vrijednost signala u trenutku x (linearna interpolacija).
pub fn value_at(t: &[f64], v: &[f64], x: f64) -> f64 {
    let n = t.len().min(v.len());
    if n == 0 {
        return 0.0;
    }
    if x <= t[0] {
        return v[0];
    }
    if x >= t[n - 1] {
        return v[n - 1];
    }
    let i = t.partition_point(|tt| *tt < x).clamp(1, n - 1);
    let f = (x - t[i - 1]) / (t[i] - t[i - 1]).max(1e-300);
    v[i - 1] + f * (v[i] - v[i - 1])
}

pub struct Stats {
    pub vmax: f64,
    pub vmin: f64,
    pub vpp: f64,
    pub vavg: f64,
    pub vrms: f64,
    pub freq: Option<f64>,
}

pub fn stats(t: &[f64], v: &[f64], t0: f64, t1: f64) -> Option<Stats> {
    let idx: Vec<usize> = (0..t.len().min(v.len())).filter(|i| t[*i] >= t0 && t[*i] <= t1).collect();
    if idx.len() < 3 {
        return None;
    }
    let (mut vmax, mut vmin) = (f64::MIN, f64::MAX);
    let (mut s, mut s2) = (0.0, 0.0);
    for i in &idx {
        vmax = vmax.max(v[*i]);
        vmin = vmin.min(v[*i]);
        s += v[*i];
        s2 += v[*i] * v[*i];
    }
    let n = idx.len() as f64;
    let vavg = s / n;
    let vpp = vmax - vmin;
    let mut freq = None;
    if vpp > 1e-9 {
        let mid = 0.5 * (vmax + vmin);
        let hys = 0.05 * vpp;
        let mut state = false;
        let mut cross: Vec<f64> = vec![];
        for i in &idx {
            if !state && v[*i] > mid + hys {
                state = true;
                // interpolacija prijelaza kroz sredinu
                let j = *i;
                let tc = if j > 0 && (v[j] - v[j - 1]).abs() > 1e-30 { t[j - 1] + (mid - v[j - 1]) / (v[j] - v[j - 1]) * (t[j] - t[j - 1]) } else { t[j] };
                cross.push(tc);
            } else if state && v[*i] < mid - hys {
                state = false;
            }
        }
        if cross.len() >= 2 {
            freq = Some((cross.len() - 1) as f64 / (cross[cross.len() - 1] - cross[0]));
        }
    }
    Some(Stats { vmax, vmin, vpp, vavg, vrms: (s2 / n).sqrt(), freq })
}

/// Automatsko skaliranje kanala: V/podjeli (niz 1-2-5) i položaj tako da je srednja vrijednost u sredini.
pub fn autoscale(v: &[f64]) -> (f64, f64) {
    if v.is_empty() {
        return (1.0, 0.0);
    }
    let vmax = v.iter().cloned().fold(f64::MIN, f64::max);
    let vmin = v.iter().cloned().fold(f64::MAX, f64::min);
    let vpp = vmax - vmin;
    let mean = 0.5 * (vmax + vmin);
    let want = if vpp < 1e-9 { (mean.abs() / 3.0).max(1e-3) } else { vpp / 6.0 };
    let mut d = 1e-6;
    while d < want * 0.999 && d < 1e6 {
        d = step_nice(d, true);
    }
    let pos = if vpp < 1e-9 { 0.0 } else { -mean / d };
    (d, pos)
}

/// Vrijeme/podjeli tako da su na zaslonu ~3 perioda.
pub fn auto_tdiv(freq: f64) -> f64 {
    let want = 3.0 / freq / 10.0;
    let mut d = 1e-9;
    while d < want * 0.999 && d < 100.0 {
        d = step_nice(d, true);
    }
    d
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim::parse_val;

    #[test]
    fn spice_strings_round_trip() {
        for v in [5e-4, 1e-3, 2e-3, 1.0, 5.0, 10.0, 2e3, 1e6, 2e-6, 5e-9, 1e9, 0.02] {
            let s = spice_str(v);
            let back = parse_val(&s).unwrap();
            assert!((back - v).abs() < v * 1e-9, "{v} -> {s} -> {back}");
        }
        assert_eq!(spice_str(5e-4), "500u");
        assert_eq!(spice_str(2e3), "2k");
    }

    #[test]
    fn nice_steps_follow_1_2_5() {
        let mut v = 1e-3;
        let mut got = vec![];
        for _ in 0..7 {
            got.push(v);
            v = step_nice(v, true);
        }
        let want = [1e-3, 2e-3, 5e-3, 1e-2, 2e-2, 5e-2, 1e-1];
        for (a, b) in got.iter().zip(want.iter()) {
            assert!((a - b).abs() < b * 1e-9, "{:?}", got);
        }
        assert!((step_nice(1e-2, false) - 5e-3).abs() < 1e-12);
        assert!((step_nice(2.0, false) - 1.0).abs() < 1e-12);
        assert!((step_nice(5.0, true) - 10.0).abs() < 1e-12);
    }

    fn sine(f: f64, amp: f64, off: f64, t_end: f64, n: usize) -> (Vec<f64>, Vec<f64>) {
        let t: Vec<f64> = (0..=n).map(|i| t_end * i as f64 / n as f64).collect();
        let v = t.iter().map(|x| off + amp * (2.0 * std::f64::consts::PI * f * x).sin()).collect();
        (t, v)
    }

    #[test]
    fn trigger_aligns_waveform() {
        let (t, v) = sine(1000.0, 2.0, 0.0, 20e-3, 4000);
        let w = window(&t, &v, 0.0, true, 0.0, 1e-3);
        assert!(w.triggered);
        // uzlazni prolaz kroz 0 je na k*1ms, ekran počinje 1 podjelu prije
        let tc = w.t_left + 1e-3;
        assert!(((tc / 1e-3).round() * 1e-3 - tc).abs() < 2e-6, "tc {tc}");
        // silazni prolaz je pola periode kasnije
        let w2 = window(&t, &v, 0.0, false, 0.0, 1e-3);
        let tc2 = w2.t_left + 1e-3;
        assert!(((tc2 / 1e-3 - 0.5).round() * 1e-3 + 0.5e-3 - tc2).abs() < 2e-6, "tc2 {tc2}");
        // razina iznad amplitude: nema okidanja, slobodan rad od odgode
        let w3 = window(&t, &v, 5.0, true, 2e-3, 1e-3);
        assert!(!w3.triggered);
        assert_eq!(w3.t_left, 2e-3);
    }

    #[test]
    fn stats_of_sine() {
        let (t, v) = sine(1000.0, 3.0, 1.0, 10e-3, 4000);
        let s = stats(&t, &v, 0.0, 10e-3).unwrap();
        assert!((s.vpp - 6.0).abs() < 0.01, "{}", s.vpp);
        assert!((s.vavg - 1.0).abs() < 0.01);
        assert!((s.vrms - (1.0f64 + 4.5).sqrt()).abs() < 0.01, "{}", s.vrms);
        assert!((s.freq.unwrap() - 1000.0).abs() < 2.0, "{:?}", s.freq);
    }

    #[test]
    fn autoscale_fits_signal() {
        let (_, v) = sine(1000.0, 3.0, 1.0, 10e-3, 2000);
        let (d, pos) = autoscale(&v);
        // 6 Vpp / 6 podjela = 1 V/pod
        assert!((d - 1.0).abs() < 1e-9, "{d}");
        assert!((pos + 1.0).abs() < 0.02, "{pos}");
        let td = auto_tdiv(1000.0);
        assert!((td - 0.5e-3).abs() < 1e-9, "{td}"); // 3 perioda / 10 podjela = 0.3 ms -> 0.5 ms
        assert_eq!(autoscale(&[2.0; 10]).1, 0.0);
    }

    #[test]
    fn value_at_interpolates() {
        let t = vec![0.0, 1.0, 2.0];
        let v = vec![0.0, 10.0, 0.0];
        assert!((value_at(&t, &v, 0.5) - 5.0).abs() < 1e-12);
        assert!((value_at(&t, &v, 1.5) - 5.0).abs() < 1e-12);
        assert_eq!(value_at(&t, &v, -1.0), 0.0);
    }
}
