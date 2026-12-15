//! Toplinski model komponenti: prvi red (RC), točno rješenje za konstantnu snagu.

/// Temperatura nakon `dt` sekundi: T teži prema T_amb + P·Rθ s vremenskom konstantom Rθ·Cθ.
pub fn step(t: f64, p: f64, amb: f64, rth: f64, cth: f64, dt: f64) -> f64 {
    let tss = amb + p.max(0.0) * rth;
    let tau = (rth * cth).max(1e-6);
    tss + (t - tss) * (-dt / tau).exp()
}

/// Sat: 00:12.4, 12:05.0 ili 1:02:03
pub fn fmt_clock(s: f64) -> String {
    let s = s.max(0.0);
    if s < 3600.0 {
        let m = (s / 60.0).floor() as u32;
        format!("{:02}:{:04.1}", m, s - m as f64 * 60.0)
    } else {
        let h = (s / 3600.0).floor() as u32;
        let m = ((s - h as f64 * 3600.0) / 60.0).floor() as u32;
        let sec = (s - h as f64 * 3600.0 - m as f64 * 60.0).floor() as u32;
        format!("{h}:{m:02}:{sec:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exponential_heating() {
        // Rθ = 100 K/W, Cθ = 2 J/K -> τ = 200 s; P = 1 W -> +100 K
        let (rth, cth) = (100.0, 2.0);
        let t = step(27.0, 1.0, 27.0, rth, cth, 200.0);
        assert!((t - (27.0 + 100.0 * (1.0 - (-1.0f64).exp()))).abs() < 1e-9, "{t}");
        assert!((step(27.0, 1.0, 27.0, rth, cth, 1e6) - 127.0).abs() < 1e-6);
        let hot = step(127.0, 0.0, 27.0, rth, cth, 200.0);
        assert!((hot - (27.0 + 100.0 * (-1.0f64).exp())).abs() < 1e-9);
    }

    #[test]
    fn step_is_composable_and_stable() {
        let a = step(step(27.0, 2.0, 27.0, 50.0, 1.0, 50.0), 2.0, 27.0, 50.0, 1.0, 50.0);
        let b = step(27.0, 2.0, 27.0, 50.0, 1.0, 100.0);
        assert!((a - b).abs() < 1e-9);
        let c = step(27.0, 2.0, 27.0, 50.0, 1.0, 1e9);
        assert!(c <= 127.0 + 1e-9 && c >= 126.99);
    }

    #[test]
    fn clock_format() {
        assert_eq!(fmt_clock(12.34), "00:12.3");
        assert_eq!(fmt_clock(125.0), "02:05.0");
        assert_eq!(fmt_clock(3723.0), "1:02:03");
    }
}
