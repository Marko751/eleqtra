#![allow(dead_code)]
//! Žice: krajnje točke (pinovi i spojišta), usmjeravanje pod pravim kutom i razdvajanje žice.
use crate::components::P;
use serde::{Deserialize, Serialize};

pub const GRID: f32 = 20.0;
/// duljina "izlaza" iz pina prije skretanja
pub const STUB: f32 = 20.0;

pub fn snap(v: f32) -> f32 {
    (v / GRID).round() * GRID
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub struct PinRef {
    pub comp: u32,
    pub pin: usize,
}

/// Kraj žice: pin komponente ili slobodno spojište. (untagged: stari zapisi s pinovima i dalje se čitaju)
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Hash, Debug)]
#[serde(untagged)]
pub enum Endpoint {
    Pin(PinRef),
    Junction { junction: u32 },
}

impl Endpoint {
    pub fn pin(comp: u32, pin: usize) -> Self {
        Endpoint::Pin(PinRef { comp, pin })
    }
    pub fn as_pin(&self) -> Option<PinRef> {
        match self {
            Endpoint::Pin(p) => Some(*p),
            _ => None,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Junction {
    pub id: u32,
    pub x: f32,
    pub y: f32,
    /// nastalo razdvajanjem žice: smjer segmenta na kojem leži (true = vodoravno)
    #[serde(default)]
    pub axis: Option<bool>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Wire {
    pub id: u32,
    pub a: Endpoint,
    pub b: Endpoint,
    /// ručno pomaknuta srednja dionica (Z-oblik)
    #[serde(default)]
    pub mid: Option<f32>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Axis {
    H,
    V,
}

#[derive(Clone, Copy, Debug)]
pub struct Port {
    pub axis: Axis,
    /// smjer izlaza iz pina (+1/-1) ako ima "izlaz"
    pub sign: Option<f32>,
}

pub struct Route {
    pub pts: Vec<P>,
    /// srednja dionica koju korisnik može povlačiti: (indeks prve točke, os dionice)
    pub mid: Option<(usize, Axis)>,
}

fn same(a: P, b: P) -> bool {
    (a.0 - b.0).abs() < 1e-3 && (a.1 - b.1).abs() < 1e-3
}

fn collinear(a: P, b: P, c: P) -> bool {
    ((a.0 - b.0).abs() < 1e-3 && (b.0 - c.0).abs() < 1e-3) || ((a.1 - b.1).abs() < 1e-3 && (b.1 - c.1).abs() < 1e-3)
}

/// Smjer izlaza iz pina na položaju (px, py) komponente zakrenute za `rot_deg`.
pub fn pin_port(px: f32, py: f32, rot_deg: i32) -> Port {
    let (dx, dy) = if px.abs() < 0.5 && py.abs() < 0.5 {
        (0.0, -1.0)
    } else if px.abs() >= py.abs() {
        (px.signum(), 0.0)
    } else {
        (0.0, py.signum())
    };
    let (rx, ry) = match rot_deg.rem_euclid(360) {
        90 => (-dy, dx),
        180 => (-dx, -dy),
        270 => (dy, -dx),
        _ => (dx, dy),
    };
    if rx.abs() > 0.5 {
        Port { axis: Axis::H, sign: Some(rx.signum()) }
    } else {
        Port { axis: Axis::V, sign: Some(ry.signum()) }
    }
}

/// Usmjeravanje žice pod pravim kutom: izlaz iz pina, zatim L ili Z oblik.
pub fn route(pa: P, qa: Option<Port>, pb: P, qb: Option<Port>, mid: Option<f32>) -> Route {
    use Axis::*;
    let ext = |p: P, q: Option<Port>| -> P {
        match q {
            Some(Port { axis: H, sign: Some(s) }) => (p.0 + s * STUB, p.1),
            Some(Port { axis: V, sign: Some(s) }) => (p.0, p.1 + s * STUB),
            _ => p,
        }
    };
    let s1 = ext(pa, qa);
    let e1 = ext(pb, qb);
    let mut mids: Vec<P> = vec![];
    let mut zmid: Option<(f32, Axis)> = None;
    match (qa.map(|q| q.axis), qb.map(|q| q.axis)) {
        (Some(H), Some(H)) => {
            let xm = mid.unwrap_or_else(|| snap((s1.0 + e1.0) / 2.0));
            mids = vec![(xm, s1.1), (xm, e1.1)];
            zmid = Some((xm, V));
        }
        (Some(V), Some(V)) => {
            let ym = mid.unwrap_or_else(|| snap((s1.1 + e1.1) / 2.0));
            mids = vec![(s1.0, ym), (e1.0, ym)];
            zmid = Some((ym, H));
        }
        (Some(H), Some(V)) | (Some(H), None) | (None, Some(V)) | (None, None) => mids.push((e1.0, s1.1)),
        (Some(V), Some(H)) | (Some(V), None) | (None, Some(H)) => mids.push((s1.0, e1.1)),
    }
    let mut pts = vec![pa];
    if !same(s1, pa) {
        pts.push(s1);
    }
    pts.extend(mids);
    if !same(e1, pb) {
        pts.push(e1);
    }
    pts.push(pb);
    let mut out: Vec<P> = vec![];
    for p in pts {
        if let Some(l) = out.last() {
            if same(*l, p) {
                continue;
            }
        }
        while out.len() >= 2 && collinear(out[out.len() - 2], out[out.len() - 1], p) {
            out.pop();
        }
        out.push(p);
    }
    let mut mid_info = None;
    if let Some((c, ax)) = zmid {
        for i in 0..out.len().saturating_sub(1) {
            let (a, b) = (out[i], out[i + 1]);
            let hit = match ax {
                V => (a.0 - c).abs() < 1e-3 && (b.0 - c).abs() < 1e-3 && (a.1 - b.1).abs() > 1e-3,
                H => (a.1 - c).abs() < 1e-3 && (b.1 - c).abs() < 1e-3 && (a.0 - b.0).abs() > 1e-3,
            };
            if hit && out.len() > 2 {
                mid_info = Some((i, ax));
                break;
            }
        }
    }
    Route { pts: out, mid: mid_info }
}

fn dist_pt_seg(p: P, a: P, b: P) -> f32 {
    let (abx, aby) = (b.0 - a.0, b.1 - a.1);
    let l2 = abx * abx + aby * aby;
    if l2 == 0.0 {
        return ((p.0 - a.0).powi(2) + (p.1 - a.1).powi(2)).sqrt();
    }
    let t = (((p.0 - a.0) * abx + (p.1 - a.1) * aby) / l2).clamp(0.0, 1.0);
    let (cx, cy) = (a.0 + abx * t, a.1 + aby * t);
    ((p.0 - cx).powi(2) + (p.1 - cy).powi(2)).sqrt()
}

/// Najbliža dionica trase: (indeks dionice, točka spajanja poravnata na mrežu, os dionice).
pub fn split_point(pts: &[P], pt: P) -> Option<(usize, P, Axis)> {
    if pts.len() < 2 {
        return None;
    }
    let mut best = (f32::MAX, 0usize);
    for i in 0..pts.len() - 1 {
        let d = dist_pt_seg(pt, pts[i], pts[i + 1]);
        if d < best.0 {
            best = (d, i);
        }
    }
    let i = best.1;
    let (a, b) = (pts[i], pts[i + 1]);
    let horizontal = (a.1 - b.1).abs() < 1e-3;
    let sp = if horizontal {
        (snap(pt.0).clamp(a.0.min(b.0), a.0.max(b.0)), a.1)
    } else {
        (a.0, snap(pt.1).clamp(a.1.min(b.1), a.1.max(b.1)))
    };
    if same(sp, pts[0]) || same(sp, *pts.last().unwrap()) {
        return None;
    }
    Some((i, sp, if horizontal { Axis::H } else { Axis::V }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn orthogonal(pts: &[P]) -> bool {
        pts.windows(2).all(|w| (w[0].0 - w[1].0).abs() < 1e-3 || (w[0].1 - w[1].1).abs() < 1e-3)
    }

    #[test]
    fn straight_wire_between_facing_pins() {
        let r = route((0.0, 0.0), Some(Port { axis: Axis::H, sign: Some(1.0) }), (200.0, 0.0), Some(Port { axis: Axis::H, sign: Some(-1.0) }), None);
        assert_eq!(r.pts, vec![(0.0, 0.0), (200.0, 0.0)]);
        assert!(r.mid.is_none());
    }

    #[test]
    fn z_shape_has_draggable_middle_and_respects_it() {
        let a = Some(Port { axis: Axis::H, sign: Some(1.0) });
        let b = Some(Port { axis: Axis::H, sign: Some(-1.0) });
        let r = route((0.0, 0.0), a, (200.0, 100.0), b, None);
        assert!(orthogonal(&r.pts));
        let (i, ax) = r.mid.expect("Z oblik ima srednju dionicu");
        assert_eq!(ax, Axis::V);
        assert!((r.pts[i].0 - 100.0).abs() < 1e-3);
        let r2 = route((0.0, 0.0), a, (200.0, 100.0), b, Some(60.0));
        assert!(r2.pts.iter().any(|p| (p.0 - 60.0).abs() < 1e-3));
        assert_eq!(*r2.pts.first().unwrap(), (0.0, 0.0));
        assert_eq!(*r2.pts.last().unwrap(), (200.0, 100.0));
    }

    #[test]
    fn leaves_pin_along_its_direction() {
        // pin gleda gore: prvi dio žice mora ići okomito
        let r = route((100.0, 100.0), Some(Port { axis: Axis::V, sign: Some(-1.0) }), (300.0, 40.0), Some(Port { axis: Axis::H, sign: Some(-1.0) }), None);
        assert!(orthogonal(&r.pts));
        assert!((r.pts[0].0 - r.pts[1].0).abs() < 1e-3, "{:?}", r.pts);
        assert!(r.pts[1].1 < r.pts[0].1);
    }

    #[test]
    fn always_orthogonal_and_endpoints_exact() {
        let axes = [None, Some(Axis::H), Some(Axis::V)];
        for ax in axes {
            for bx in axes {
                for sa in [1.0, -1.0] {
                    for sb in [1.0, -1.0] {
                        for (x, y) in [(0.0, 0.0), (200.0, 0.0), (-160.0, 80.0), (40.0, -300.0), (20.0, 20.0)] {
                            let qa = ax.map(|a| Port { axis: a, sign: Some(sa) });
                            let qb = bx.map(|a| Port { axis: a, sign: if bx == Some(Axis::H) { Some(sb) } else { None } });
                            let r = route((20.0, 40.0), qa, (x, y), qb, None);
                            assert!(orthogonal(&r.pts), "{:?}", r.pts);
                            assert_eq!(*r.pts.first().unwrap(), (20.0, 40.0));
                            assert_eq!(*r.pts.last().unwrap(), (x, y));
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn pin_ports_follow_rotation() {
        let p = pin_port(40.0, 0.0, 0);
        assert_eq!((p.axis, p.sign), (Axis::H, Some(1.0)));
        let p = pin_port(40.0, 0.0, 90);
        assert_eq!((p.axis, p.sign), (Axis::V, Some(1.0)));
        let p = pin_port(0.0, 0.0, 0); // masa visi prema dolje, žica izlazi gore
        assert_eq!((p.axis, p.sign), (Axis::V, Some(-1.0)));
        let p = pin_port(20.0, -40.0, 0); // kolektor
        assert_eq!((p.axis, p.sign), (Axis::V, Some(-1.0)));
    }

    #[test]
    fn split_keeps_shape() {
        let a = Some(Port { axis: Axis::H, sign: Some(1.0) });
        let b = Some(Port { axis: Axis::H, sign: Some(-1.0) });
        let (pa, pb) = ((0.0, 0.0), (200.0, 100.0));
        let r = route(pa, a, pb, b, None);
        // klik blizu srednje (okomite) dionice
        let (_, sp, ax) = split_point(&r.pts, (101.0, 47.0)).unwrap();
        assert_eq!(ax, Axis::V);
        assert_eq!(sp, (100.0, 40.0));
        // prvi dio: pin -> spojište(os V): L; drugi: spojište -> pin
        let j = Some(Port { axis: ax, sign: None });
        let w1 = route(pa, a, sp, j, None);
        let w2 = route(sp, j, pb, b, None);
        for p in &w1.pts {
            assert!(r.pts.iter().any(|q| same(*q, *p)) || on_path(&r.pts, *p), "w1 točka {:?} nije na originalu {:?}", p, r.pts);
        }
        for p in &w2.pts {
            assert!(r.pts.iter().any(|q| same(*q, *p)) || on_path(&r.pts, *p), "w2 točka {:?} nije na originalu {:?}", p, r.pts);
        }
    }

    fn on_path(path: &[P], p: P) -> bool {
        path.windows(2).any(|w| dist_pt_seg(p, w[0], w[1]) < 1e-3)
    }

    #[test]
    fn split_refuses_at_pins() {
        let pts = vec![(0.0, 0.0), (100.0, 0.0)];
        assert!(split_point(&pts, (2.0, 1.0)).is_none());
        assert!(split_point(&pts, (50.0, 3.0)).is_some());
    }

    #[test]
    fn old_save_format_still_loads() {
        let w: Wire = serde_json::from_str(r#"{"id":5,"a":{"comp":1,"pin":0},"b":{"comp":2,"pin":1}}"#).unwrap();
        assert_eq!(w.a, Endpoint::pin(1, 0));
        assert!(w.mid.is_none());
        let w: Wire = serde_json::from_str(r#"{"id":6,"a":{"junction":3},"b":{"comp":2,"pin":1},"mid":40.0}"#).unwrap();
        assert_eq!(w.a, Endpoint::Junction { junction: 3 });
        assert_eq!(w.mid, Some(40.0));
        let back = serde_json::to_string(&w).unwrap();
        let w2: Wire = serde_json::from_str(&back).unwrap();
        assert_eq!(w2.b, Endpoint::pin(2, 1));
    }
}
