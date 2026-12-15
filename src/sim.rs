#![allow(dead_code)]
//! Simulator krugova: modificirana nodalna analiza (MNA) + Newton-Raphson.
//! DC radna točka i vremenska (transient) analiza, trapezna integracija.
use std::collections::HashMap;

#[derive(Clone)]
pub struct SComp {
    pub id: u32,
    pub def: String,
    pub p: HashMap<String, String>,
    pub nets: Vec<usize>,
    pub pins: Vec<String>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Fail {
    Open,
    Short,
}

#[derive(Default)]
pub struct Settings {
    pub ideal: bool,
    pub temp_c: f64,
    /// temperatura pojedinih komponenti (samo u načinu Stvarno)
    pub comp_temp: HashMap<u32, f64>,
    /// komponente koje su zbog pregrijavanja otkazale
    pub failed: HashMap<u32, Fail>,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Analysis {
    Op,
    Tran,
}

#[derive(Default, Clone)]
pub struct ScopeTrace {
    pub a: Vec<f64>,
    pub b: Vec<f64>,
    pub a_on: bool,
    pub b_on: bool,
}

#[derive(Default)]
pub struct Output {
    pub readings: HashMap<u32, String>,
    pub scopes: HashMap<u32, ScopeTrace>,
    pub t: Vec<f64>,
    pub net_v: Vec<f64>,
    pub warnings: Vec<String>,
    pub tran: bool,
    pub tstop: f64,
    pub steps: usize,
    /// struja koja ulazi u komponentu kroz svaki pin: [okvir][pin]; okvir 0 = DC radna točka
    pub pin_keys: Vec<(u32, usize)>,
    pub pin_index: HashMap<(u32, usize), usize>,
    pub frames_t: Vec<f64>,
    pub frames_i: Vec<Vec<f64>>,
    /// srednja snaga koju komponenta pretvara u toplinu [W]
    pub power: HashMap<u32, f64>,
}

const GMIN: f64 = 1e-12;
const K_B: f64 = 1.380649e-23;
const Q_E: f64 = 1.602176634e-19;
const TNOM: f64 = 300.15;
const VLIM: f64 = 1.5;

fn vth(tk: f64) -> f64 {
    K_B * tk / Q_E
}

// ---------- parsiranje i ispis vrijednosti ----------
pub fn parse_val(s: &str) -> Option<f64> {
    let s = s.trim().replace(',', ".");
    let c: Vec<char> = s.chars().collect();
    let mut i = 0;
    if i < c.len() && (c[i] == '+' || c[i] == '-') {
        i += 1;
    }
    let ds = i;
    while i < c.len() && (c[i].is_ascii_digit() || c[i] == '.') {
        i += 1;
    }
    if i == ds {
        return None;
    }
    if i < c.len() && (c[i] == 'e' || c[i] == 'E') {
        let mut j = i + 1;
        if j < c.len() && (c[j] == '+' || c[j] == '-') {
            j += 1;
        }
        if j < c.len() && c[j].is_ascii_digit() {
            while j < c.len() && c[j].is_ascii_digit() {
                j += 1;
            }
            i = j;
        }
    }
    let num: f64 = c[..i].iter().collect::<String>().parse().ok()?;
    let rest: String = c[i..].iter().collect();
    let low = rest.to_lowercase();
    let mult = if low.starts_with("meg") {
        1e6
    } else {
        match rest.chars().next() {
            Some('T') => 1e12,
            Some('G') => 1e9,
            Some('M') => 1e6,
            Some('k') | Some('K') => 1e3,
            Some('m') => 1e-3,
            Some('u') | Some('µ') | Some('μ') => 1e-6,
            Some('n') | Some('N') => 1e-9,
            Some('p') | Some('P') => 1e-12,
            Some('f') => 1e-15,
            _ => 1.0,
        }
    };
    Some(num * mult)
}

pub fn fmt_si(v: f64, unit: &str) -> String {
    if !v.is_finite() {
        return format!("— {unit}");
    }
    let a = v.abs();
    if a < 1e-15 {
        return format!("0.000 {unit}");
    }
    let (m, p) = if a >= 1e12 {
        (1e12, "T")
    } else if a >= 1e9 {
        (1e9, "G")
    } else if a >= 1e6 {
        (1e6, "M")
    } else if a >= 1e3 {
        (1e3, "k")
    } else if a >= 1.0 {
        (1.0, "")
    } else if a >= 1e-3 {
        (1e-3, "m")
    } else if a >= 1e-6 {
        (1e-6, "µ")
    } else if a >= 1e-9 {
        (1e-9, "n")
    } else {
        (1e-12, "p")
    };
    let x = v / m;
    let d = if x.abs() < 10.0 { 3 } else if x.abs() < 100.0 { 2 } else { 1 };
    format!("{:.*} {}{}", d, x, p, unit)
}

// ---------- valni oblici ----------
#[derive(Clone)]
enum Wave {
    Dc(f64),
    Sin { off: f64, amp: f64, f: f64, ph: f64 },
    Pulse { v1: f64, v2: f64, f: f64, duty: f64, tr: f64 },
    Tri { off: f64, amp: f64, f: f64 },
}

impl Wave {
    fn eval(&self, t: Option<f64>) -> f64 {
        match (self, t) {
            (Wave::Dc(v), _) => *v,
            (Wave::Sin { off, .. }, None) => *off,
            (Wave::Pulse { v1, .. }, None) => *v1,
            (Wave::Tri { off, .. }, None) => *off,
            (Wave::Sin { off, amp, f, ph }, Some(t)) => off + amp * (2.0 * std::f64::consts::PI * f * t + ph.to_radians()).sin(),
            (Wave::Pulse { v1, v2, f, duty, tr }, Some(t)) => {
                let per = 1.0 / f;
                let tt = t % per;
                let w = (duty * per).clamp(per * 1e-4, per * 0.9999);
                let tr = tr.max(1e-12).min(w * 0.5).min((per - w) * 0.5);
                if tt < tr {
                    v1 + (v2 - v1) * tt / tr
                } else if tt < w {
                    *v2
                } else if tt < w + tr {
                    v2 - (v2 - v1) * (tt - w) / tr
                } else {
                    *v1
                }
            }
            (Wave::Tri { off, amp, f }, Some(t)) => {
                let p = (t * f).fract();
                let tri = if p < 0.25 { 4.0 * p } else if p < 0.75 { 2.0 - 4.0 * p } else { 4.0 * p - 4.0 };
                off + amp * tri
            }
        }
    }
    fn freq(&self) -> Option<f64> {
        match self {
            Wave::Sin { f, .. } | Wave::Pulse { f, .. } | Wave::Tri { f, .. } if *f > 0.0 => Some(*f),
            _ => None,
        }
    }
}

// ---------- modeli poluvodiča ----------
#[derive(Clone)]
struct Dio {
    is: f64,
    n: f64,
    vt: f64,
    bv: Option<f64>,
    izt: f64,
    vtz: f64,
}

fn sexp(x: f64) -> (f64, f64) {
    if x > 40.0 {
        let e = 40f64.exp();
        (e * (1.0 + x - 40.0), e)
    } else {
        let e = x.exp();
        (e, e)
    }
}

impl Dio {
    fn eval(&self, vd: f64) -> (f64, f64) {
        let nvt = self.n * self.vt;
        let (e, de) = sexp(vd / nvt);
        let mut i = self.is * (e - 1.0);
        let mut g = self.is * de / nvt;
        if let Some(bv) = self.bv {
            let (e2, de2) = sexp(-(vd + bv) / self.vtz);
            i -= self.izt * e2;
            g += self.izt * de2 / self.vtz;
        }
        (i + GMIN * vd, g + GMIN)
    }
}

#[derive(Clone)]
struct Bjt {
    is: f64,
    bf: f64,
    br: f64,
    vt: f64,
    pnp: bool,
}

#[derive(Clone)]
struct Mos {
    vto: f64,
    k: f64,
    lambda: f64,
    pmos: bool,
}

impl Mos {
    fn lvl1(&self, vgs: f64, vds: f64) -> (f64, f64, f64) {
        let vov = vgs - self.vto;
        if vov <= 0.0 {
            return (0.0, 0.0, 0.0);
        }
        let cl = 1.0 + self.lambda * vds;
        if vds < vov {
            let core = vov * vds - vds * vds / 2.0;
            (self.k * core * cl, self.k * vds * cl, self.k * (vov - vds) * cl + self.k * core * self.lambda)
        } else {
            let core = 0.5 * vov * vov;
            (self.k * core * cl, self.k * vov * cl, self.k * core * self.lambda)
        }
    }
}

fn dio_model(name: &str) -> (f64, f64, f64, Option<f64>) {
    // (Is, n, Rs, BV)  tipični parametri
    let bv = name
        .split('(')
        .nth(1)
        .and_then(|s| s.trim_end_matches(|c| c == ')' || c == 'V').parse::<f64>().ok());
    let base = name.split(' ').next().unwrap_or(name);
    match base {
        "1N4148" => (2.52e-9, 1.752, 0.568, None),
        "1N4007" | "1N4001" => (14.11e-9, 1.984, 0.03389, None),
        "1N5819" => (2.0e-7, 1.1, 0.04, None),
        "1N5817" => (3.0e-7, 1.1, 0.05, None),
        "BAT54" => (1.0e-8, 1.06, 0.4, None),
        "1N4733" | "1N4742" | "1N4728" => (1.0e-14, 1.0, 0.5, bv),
        _ => (1e-14, 1.0, 0.0, None),
    }
}

fn led_vf(color: &str) -> f64 {
    match color {
        "Crvena" => 1.9,
        "Zelena" => 2.1,
        "Plava" => 3.0,
        "Bijela" => 3.1,
        _ => 2.0,
    }
}

fn bjt_model(name: &str) -> (f64, f64, f64) {
    match name {
        "2N2222" => (14.34e-15, 255.9, 6.092),
        "BC547" => (7.05e-15, 375.0, 3.0),
        "2N3904" => (6.734e-15, 416.4, 0.7371),
        "2N2907" => (650.6e-18, 231.7, 3.563),
        "BC557" => (1.8e-14, 307.0, 4.0),
        "2N3906" => (1.41e-15, 180.0, 4.0),
        _ => (1e-14, 100.0, 1.0),
    }
}

fn mos_model(name: &str) -> (f64, f64, f64) {
    // (|Vto|, K [A/V²], lambda)
    match name {
        "2N7000" => (2.1, 0.2, 0.01),
        "IRF540" => (3.0, 4.0, 0.005),
        "BS170" => (2.0, 0.1, 0.01),
        "IRF9540" => (3.5, 3.0, 0.005),
        "BS250" => (2.0, 0.1, 0.01),
        "IRF4905" => (3.5, 8.0, 0.005),
        _ => (2.0, 0.1, 0.01),
    }
}

// (Rin, Rout, pad gornji, pad donji)
fn opamp_model(name: &str) -> (f64, f64, f64, f64) {
    match name {
        "LM741" => (2e6, 75.0, 1.5, 1.5),
        "TL072" => (1e12, 100.0, 1.5, 1.5),
        "LM358" => (1e6, 50.0, 1.5, 0.05),
        "NE5532" => (3e5, 10.0, 1.5, 1.5),
        "LM311" | "LM339" | "LM393" => (1e7, 100.0, 0.5, 0.2),
        _ => (1e12, 1e-3, 0.0, 0.0),
    }
}

// ---------- elementi ----------
#[derive(Clone, Copy)]
enum Rail {
    Const(f64),
    Node(usize),
}

enum El {
    R { a: usize, b: usize, g: f64 },
    C { a: usize, b: usize, c: f64, st: usize },
    L { a: usize, b: usize, l: f64, r: f64, br: usize, st: usize },
    V { p: usize, n: usize, w: Wave, br: usize },
    Vm { p: usize, n: usize, r: f64, br: usize },
    I { p: usize, n: usize, w: Wave },
    It { p: usize, n: usize, i: f64 },
    D { a: usize, k: usize, m: Dio },
    Q { c: usize, b: usize, e: usize, m: Bjt },
    M { d: usize, g: usize, s: usize, m: Mos },
    Op { out: usize, inp: usize, inn: usize, vp: Rail, vn: Rail, a: f64, rout: f64, dhi: f64, dlo: f64 },
}

#[derive(Clone, Copy)]
enum PK {
    V(usize, usize),
    I(usize),
}

#[derive(Clone, Copy, PartialEq)]
enum Role {
    Volt,
    Curr,
    ScopeA,
    ScopeB,
}

struct Probe {
    comp: u32,
    role: Role,
    kind: PK,
    ac: bool,
}

struct Sys {
    n: usize,
    a: Vec<f64>,
    b: Vec<f64>,
}

fn nd(n: usize) -> Option<usize> {
    if n == 0 {
        None
    } else {
        Some(n - 1)
    }
}

impl Sys {
    fn new(n: usize) -> Self {
        Sys { n, a: vec![0.0; n * n], b: vec![0.0; n] }
    }
    fn g(&mut self, i: Option<usize>, j: Option<usize>, v: f64) {
        if let (Some(i), Some(j)) = (i, j) {
            self.a[i * self.n + j] += v;
        }
    }
    fn rhs(&mut self, i: Option<usize>, v: f64) {
        if let Some(i) = i {
            self.b[i] += v;
        }
    }
    fn cond(&mut self, a: usize, b: usize, g: f64) {
        let (ia, ib) = (nd(a), nd(b));
        self.g(ia, ia, g);
        self.g(ib, ib, g);
        self.g(ia, ib, -g);
        self.g(ib, ia, -g);
    }
    fn nl(&mut self, nodes: &[usize], i0: &[f64], jac: &[&[f64]], v0: &[f64]) {
        for k in 0..nodes.len() {
            let ik = nd(nodes[k]);
            self.rhs(ik, -i0[k]);
            for j in 0..nodes.len() {
                self.g(ik, nd(nodes[j]), jac[k][j]);
                self.rhs(ik, jac[k][j] * v0[j]);
            }
        }
    }
}

fn solve(mut a: Vec<f64>, mut b: Vec<f64>, n: usize) -> Result<Vec<f64>, String> {
    for col in 0..n {
        let mut piv = col;
        let mut best = a[col * n + col].abs();
        for r in col + 1..n {
            let v = a[r * n + col].abs();
            if v > best {
                best = v;
                piv = r;
            }
        }
        if best < 1e-18 {
            return Err("Matrica je singularna: provjeri izvore napona u petlji, kratki spoj izvora ili nespojene dijelove.".into());
        }
        if piv != col {
            for c in 0..n {
                a.swap(col * n + c, piv * n + c);
            }
            b.swap(col, piv);
        }
        let d = a[col * n + col];
        for r in col + 1..n {
            let f = a[r * n + col] / d;
            if f != 0.0 {
                for c in col..n {
                    a[r * n + c] -= f * a[col * n + c];
                }
                b[r] -= f * b[col];
            }
        }
    }
    let mut x = vec![0.0; n];
    for r in (0..n).rev() {
        let mut s = b[r];
        for c in r + 1..n {
            s -= a[r * n + c] * x[c];
        }
        x[r] = s / a[r * n + r];
    }
    if x.iter().any(|v| !v.is_finite()) {
        return Err("Rješenje nije konačno (neispravan krug).".into());
    }
    Ok(x)
}

struct Circuit {
    els: Vec<El>,
    owner: Vec<u32>,
    cur: u32,
    nn: usize,
    nbr: usize,
    nst: usize,
    nonlinear: bool,
    probes: Vec<Probe>,
    ohm: Vec<(u32, usize, usize)>,
    checks: Vec<Check>,
}

struct Check {
    comp: u32,
    name: String,
    kind: CK,
}
enum CK {
    Power { a: usize, b: usize, r: f64, max: f64 },
    Volt { a: usize, b: usize, max: f64 },
}

impl Circuit {
    fn add(&mut self, el: El) {
        self.owner.push(self.cur);
        self.els.push(el);
    }
    fn node(&mut self) -> usize {
        self.nn += 1;
        self.nn
    }
    fn branch(&mut self) -> usize {
        self.nbr += 1;
        self.nbr - 1
    }
    fn state(&mut self) -> usize {
        self.nst += 1;
        self.nst - 1
    }
    fn dim(&self) -> usize {
        self.nn + self.nbr
    }

    fn stamp(&self, sys: &mut Sys, x: &[f64], tr: Option<(f64, f64)>, st: &[[f64; 2]], scale: f64) {
        let nn = self.nn;
        let v = |node: usize| if node == 0 { 0.0 } else { x[node - 1] };
        for k in 0..nn {
            sys.a[k * sys.n + k] += GMIN;
        }
        let tnow = tr.map(|t| t.0);
        for el in &self.els {
            match el {
                El::R { a, b, g } => sys.cond(*a, *b, *g),
                El::C { a, b, c, st: s } => {
                    if let Some((_, h)) = tr {
                        let g = 2.0 * c / h;
                        sys.cond(*a, *b, g);
                        let ieq = g * st[*s][0] + st[*s][1];
                        sys.rhs(nd(*a), ieq);
                        sys.rhs(nd(*b), -ieq);
                    } else {
                        sys.cond(*a, *b, GMIN);
                    }
                }
                El::L { a, b, l, r, br, st: s } => {
                    let row = Some(nn + br);
                    sys.g(nd(*a), row, 1.0);
                    sys.g(nd(*b), row, -1.0);
                    sys.g(row, nd(*a), 1.0);
                    sys.g(row, nd(*b), -1.0);
                    if let Some((_, h)) = tr {
                        let k = 2.0 * l / h;
                        sys.g(row, row, -(k + r));
                        sys.rhs(row, -k * st[*s][0] - st[*s][1]);
                    } else {
                        sys.g(row, row, -r);
                    }
                }
                El::V { p, n, w, br } => {
                    let row = Some(nn + br);
                    sys.g(nd(*p), row, 1.0);
                    sys.g(nd(*n), row, -1.0);
                    sys.g(row, nd(*p), 1.0);
                    sys.g(row, nd(*n), -1.0);
                    sys.rhs(row, scale * w.eval(tnow));
                }
                El::Vm { p, n, r, br } => {
                    let row = Some(nn + br);
                    sys.g(nd(*p), row, 1.0);
                    sys.g(nd(*n), row, -1.0);
                    sys.g(row, nd(*p), 1.0);
                    sys.g(row, nd(*n), -1.0);
                    sys.g(row, row, -r);
                }
                El::I { p, n, w } => {
                    let i = scale * w.eval(tnow);
                    sys.rhs(nd(*p), -i);
                    sys.rhs(nd(*n), i);
                }
                El::It { p, n, i } => {
                    sys.rhs(nd(*p), -*i);
                    sys.rhs(nd(*n), *i);
                }
                El::D { a, k, m } => {
                    let vd = v(*a) - v(*k);
                    let (i, g) = m.eval(vd);
                    sys.nl(&[*a, *k], &[i, -i], &[&[g, -g], &[-g, g]], &[v(*a), v(*k)]);
                }
                El::Q { c, b, e, m } => {
                    let s = if m.pnp { -1.0 } else { 1.0 };
                    let vbe = s * (v(*b) - v(*e));
                    let vbc = s * (v(*b) - v(*c));
                    let (ebe, debe) = sexp(vbe / m.vt);
                    let (ebc, debc) = sexp(vbc / m.vt);
                    let ibe = m.is * (ebe - 1.0);
                    let ibc = m.is * (ebc - 1.0);
                    let ic = s * (ibe - ibc * (1.0 + 1.0 / m.br));
                    let ib = s * (ibe / m.bf + ibc / m.br);
                    let gbe = m.is * debe / m.vt;
                    let gbc = m.is * debc / m.vt;
                    let dic_vbe = gbe;
                    let dic_vbc = -gbc * (1.0 + 1.0 / m.br);
                    let dib_vbe = gbe / m.bf;
                    let dib_vbc = gbc / m.br;
                    // redoslijed čvorova: c, b, e
                    let jc = [-dic_vbc, dic_vbe + dic_vbc, -dic_vbe];
                    let jb = [-dib_vbc, dib_vbe + dib_vbc, -dib_vbe];
                    let je = [-(jc[0] + jb[0]), -(jc[1] + jb[1]), -(jc[2] + jb[2])];
                    sys.nl(&[*c, *b, *e], &[ic, ib, -(ic + ib)], &[&jc, &jb, &je], &[v(*c), v(*b), v(*e)]);
                }
                El::M { d, g, s, m } => {
                    let sg = if m.pmos { -1.0 } else { 1.0 };
                    let vgs = sg * (v(*g) - v(*s));
                    let vds = sg * (v(*d) - v(*s));
                    let (idp, jd) = if vds >= 0.0 {
                        let (id, gm, gds) = m.lvl1(vgs, vds);
                        // [d, g, s]
                        (id, [gds, gm, -(gm + gds)])
                    } else {
                        let vgd = vgs - vds;
                        let (id2, gm2, gds2) = m.lvl1(vgd, -vds);
                        (-id2, [gm2 + gds2, -gm2, -gds2])
                    };
                    let id = sg * idp;
                    let gz = [0.0, 0.0, 0.0];
                    let js = [-jd[0], -jd[1], -jd[2]];
                    sys.nl(&[*d, *g, *s], &[id, 0.0, -id], &[&jd, &gz, &js], &[v(*d), v(*g), v(*s)]);
                    sys.cond(*d, *s, GMIN);
                }
                El::Op { out, inp, inn, vp, vn, a, rout, dhi, dlo } => {
                    let rv = |r: &Rail| match r {
                        Rail::Const(c) => *c,
                        Rail::Node(n) => v(*n),
                    };
                    let hi = rv(vp) - dhi;
                    let lo = rv(vn) + dlo;
                    let mid = 0.5 * (hi + lo);
                    let vr = (0.5 * (hi - lo)).max(1e-3);
                    let vd = v(*inp) - v(*inn);
                    let xx = (a * vd / vr).clamp(-50.0, 50.0);
                    let th = xx.tanh();
                    let target = mid + vr * th;
                    let gg = a * (1.0 - th * th);
                    let iout = (v(*out) - target) / rout;
                    let gr = 1.0 / rout;
                    let j = [gr, -gg * gr, gg * gr];
                    let nj = [-j[0], -j[1], -j[2]];
                    let mut ex: Vec<(usize, f64, [f64; 3])> = vec![];
                    if let Rail::Node(nv) = vp {
                        ex.push(if iout < 0.0 { (*nv, -iout, nj) } else { (*nv, 0.0, [0.0; 3]) });
                    }
                    if let Rail::Node(nv) = vn {
                        ex.push(if iout > 0.0 { (*nv, -iout, nj) } else { (*nv, 0.0, [0.0; 3]) });
                    }
                    let tot = 3 + ex.len();
                    let mut nodes = vec![*out, *inp, *inn];
                    let mut i0 = vec![iout, 0.0, 0.0];
                    let mut v0 = vec![v(*out), v(*inp), v(*inn)];
                    let mut rows: Vec<Vec<f64>> = vec![vec![0.0; tot]; tot];
                    rows[0][..3].copy_from_slice(&j);
                    for (k, (nv, iv, jr)) in ex.iter().enumerate() {
                        nodes.push(*nv);
                        i0.push(*iv);
                        v0.push(v(*nv));
                        rows[3 + k][..3].copy_from_slice(jr);
                    }
                    let rr: Vec<&[f64]> = rows.iter().map(|r| r.as_slice()).collect();
                    sys.nl(&nodes, &i0, &rr, &v0);
                }
            }
        }
    }

    fn newton(&self, x0: Vec<f64>, tr: Option<(f64, f64)>, st: &[[f64; 2]], scale: f64) -> Result<Vec<f64>, String> {
        let n = self.dim();
        let mut x = x0;
        let max_it = if self.nonlinear { 300 } else { 1 };
        for _ in 0..max_it {
            let mut sys = Sys::new(n);
            self.stamp(&mut sys, &x, tr, st, scale);
            let xn = solve(sys.a, sys.b, n)?;
            if !self.nonlinear {
                return Ok(xn);
            }
            let mut maxdv = 0.0f64;
            for i in 0..self.nn {
                maxdv = maxdv.max((xn[i] - x[i]).abs());
            }
            let alpha = if maxdv > VLIM { VLIM / maxdv } else { 1.0 };
            let mut conv = true;
            for i in 0..n {
                let old = x[i];
                let new = old + alpha * (xn[i] - old);
                let tol = 1e-6 * old.abs().max(new.abs()) + if i < self.nn { 1e-9 } else { 1e-12 };
                if (new - old).abs() > tol {
                    conv = false;
                }
                x[i] = new;
            }
            if conv && alpha >= 1.0 {
                return Ok(x);
            }
        }
        Err("Simulacija nije konvergirala (provjeri krug: povratne veze, nespojeni pinovi, izvori).".into())
    }

    /// DC radna točka: izravni Newton, a ako ne uspije, postupno podizanje izvora (source stepping).
    fn op_solve(&self, st: &[[f64; 2]], scale: f64) -> Result<Vec<f64>, String> {
        let n = self.dim();
        match self.newton(vec![0.0; n], None, st, scale) {
            Ok(x) => Ok(x),
            Err(e) => {
                if !self.nonlinear {
                    return Err(e);
                }
                let mut x = vec![0.0; n];
                let steps = 40;
                for k in 1..=steps {
                    x = self.newton(x, None, st, scale * k as f64 / steps as f64)?;
                }
                Ok(x)
            }
        }
    }

    fn update_state(&self, x: &[f64], h: f64, st: &mut [[f64; 2]]) {
        let v = |node: usize| if node == 0 { 0.0 } else { x[node - 1] };
        for el in &self.els {
            match el {
                El::C { a, b, c, st: s } => {
                    let g = 2.0 * c / h;
                    let vn = v(*a) - v(*b);
                    let ieq = g * st[*s][0] + st[*s][1];
                    st[*s] = [vn, g * vn - ieq];
                }
                El::L { a, b, r, br, st: s, .. } => {
                    let i = x[self.nn + br];
                    st[*s] = [i, v(*a) - v(*b) - r * i];
                }
                _ => {}
            }
        }
    }

    fn init_state(&self, x: &[f64]) -> Vec<[f64; 2]> {
        let v = |node: usize| if node == 0 { 0.0 } else { x[node - 1] };
        let mut st = vec![[0.0; 2]; self.nst];
        for el in &self.els {
            match el {
                El::C { a, b, st: s, .. } => st[*s] = [v(*a) - v(*b), 0.0],
                El::L { br, st: s, .. } => st[*s] = [x[self.nn + br], 0.0],
                _ => {}
            }
        }
        st
    }

    /// Struje koje iz čvorova ulaze u element: (čvor, struja)
    fn terms(&self, el: &El, x: &[f64], st: &[[f64; 2]], t: Option<f64>) -> Vec<(usize, f64)> {
        let v = |node: usize| if node == 0 { 0.0 } else { x[node - 1] };
        match el {
            El::R { a, b, g } => {
                let i = g * (v(*a) - v(*b));
                vec![(*a, i), (*b, -i)]
            }
            El::C { a, b, st: s, .. } => {
                let i = st[*s][1];
                vec![(*a, i), (*b, -i)]
            }
            El::L { a, b, br, .. } | El::Vm { p: a, n: b, br, .. } | El::V { p: a, n: b, br, .. } => {
                let i = x[self.nn + br];
                vec![(*a, i), (*b, -i)]
            }
            El::I { p, n, w } => {
                let i = w.eval(t);
                vec![(*p, i), (*n, -i)]
            }
            El::It { p, n, i } => vec![(*p, *i), (*n, -*i)],
            El::D { a, k, m } => {
                let (i, _) = m.eval(v(*a) - v(*k));
                vec![(*a, i), (*k, -i)]
            }
            El::Q { c, b, e, m } => {
                let sg = if m.pnp { -1.0 } else { 1.0 };
                let (ebe, _) = sexp(sg * (v(*b) - v(*e)) / m.vt);
                let (ebc, _) = sexp(sg * (v(*b) - v(*c)) / m.vt);
                let ibe = m.is * (ebe - 1.0);
                let ibc = m.is * (ebc - 1.0);
                let ic = sg * (ibe - ibc * (1.0 + 1.0 / m.br));
                let ib = sg * (ibe / m.bf + ibc / m.br);
                vec![(*c, ic), (*b, ib), (*e, -(ic + ib))]
            }
            El::M { d, g, s, m } => {
                let sg = if m.pmos { -1.0 } else { 1.0 };
                let vgs = sg * (v(*g) - v(*s));
                let vds = sg * (v(*d) - v(*s));
                let idp = if vds >= 0.0 { m.lvl1(vgs, vds).0 } else { -m.lvl1(vgs - vds, -vds).0 };
                let id = sg * idp + GMIN * (v(*d) - v(*s));
                vec![(*d, id), (*s, -id)]
            }
            El::Op { out, inp, inn, vp, vn, a, rout, dhi, dlo } => {
                let rv = |r: &Rail| match r {
                    Rail::Const(c) => *c,
                    Rail::Node(n) => v(*n),
                };
                let (target, _) = opamp_target(rv(vp) - dhi, rv(vn) + dlo, *a, v(*inp) - v(*inn));
                let iout = (v(*out) - target) / rout;
                let mut r = vec![(*out, iout)];
                if let Rail::Node(nv) = vp {
                    r.push((*nv, (-iout).max(0.0)));
                }
                if let Rail::Node(nv) = vn {
                    r.push((*nv, -iout.max(0.0)));
                }
                r
            }
        }
    }

    /// Struja koja ulazi u komponentu kroz svaki pin (redoslijed: komponente, pa pinovi).
    fn pin_currents(&self, comps: &[SComp], node_of: &[usize], nnets: usize, x: &[f64], st: &[[f64; 2]], t: Option<f64>) -> Vec<f64> {
        let mut acc: HashMap<(u32, usize), f64> = HashMap::new();
        for (el, owner) in self.els.iter().zip(self.owner.iter()) {
            for (node, i) in self.terms(el, x, st, t) {
                *acc.entry((*owner, node)).or_insert(0.0) += i;
            }
        }
        let mut out = Vec::new();
        let mut net_sum = vec![0.0; nnets];
        for c in comps {
            let nodes: Vec<usize> = c.nets.iter().map(|k| node_of[*k]).collect();
            for k in 0..c.nets.len() {
                let first = !nodes[..k].contains(&nodes[k]);
                let i = if first && c.def != "gnd" { *acc.get(&(c.id, nodes[k])).unwrap_or(&0.0) } else { 0.0 };
                net_sum[c.nets[k]] += i;
                out.push(i);
            }
        }
        // masa preuzima ravnotežu struje svog čvora
        let mut pos = 0;
        let mut taken = vec![false; nnets];
        for c in comps {
            for k in 0..c.nets.len() {
                if c.def == "gnd" && !taken[c.nets[k]] {
                    taken[c.nets[k]] = true;
                    out[pos] = -net_sum[c.nets[k]];
                }
                pos += 1;
            }
        }
        out
    }

    fn probe_val(&self, p: &Probe, x: &[f64]) -> f64 {
        let v = |node: usize| if node == 0 { 0.0 } else { x[node - 1] };
        match p.kind {
            PK::V(a, b) => v(a) - v(b),
            PK::I(br) => x[self.nn + br],
        }
    }
}

// ---------- gradnja kruga ----------
fn pv(c: &SComp, key: &str, def: f64) -> f64 {
    c.p.get(key).and_then(|s| parse_val(s)).unwrap_or(def)
}
fn ps<'a>(c: &'a SComp, key: &str) -> &'a str {
    c.p.get(key).map(|s| s.as_str()).unwrap_or("")
}

fn build(comps: &[SComp], nnets: usize, set: &Settings) -> Result<(Circuit, Vec<usize>), String> {
    let real = !set.ideal;

    // ground
    let mut is_gnd = vec![false; nnets];
    let mut has_gnd = false;
    let mut count = vec![0usize; nnets];
    for c in comps {
        for n in &c.nets {
            count[*n] += 1;
        }
        if c.def == "gnd" {
            has_gnd = true;
            for n in &c.nets {
                is_gnd[*n] = true;
            }
        }
    }
    if !has_gnd {
        return Err("Dodaj masu (GND): svaki krug mora imati referentnu točku.".into());
    }
    let mut node_of = vec![0usize; nnets];
    let mut cir = Circuit { els: vec![], owner: vec![], cur: 0, nn: 0, nbr: 0, nst: 0, nonlinear: false, probes: vec![], ohm: vec![], checks: vec![] };
    for n in 0..nnets {
        if !is_gnd[n] {
            node_of[n] = cir.node();
        }
    }

    for c in comps {
        let n: Vec<usize> = c.nets.iter().map(|k| node_of[*k]).collect();
        cir.cur = c.id;
        let temp_c = if real { set.comp_temp.get(&c.id).copied().unwrap_or(set.temp_c) } else { 27.0 };
        let tk = temp_c + 273.15;
        let vt = vth(tk);
        match set.failed.get(&c.id) {
            Some(Fail::Open) => continue,
            Some(Fail::Short) => {
                if n.len() == 2 {
                    cir.add(El::R { a: n[0], b: n[1], g: 1e3 });
                }
                continue;
            }
            None => {}
        }
        let name = format!("{}", ps(c, "__name"));
        match c.def.as_str() {
            "r_metal" | "r_carbon" | "r_wire" | "r_smd" | "r_prec" => {
                let r0 = pv(c, "resistance", 1000.0).max(1e-9);
                let tc = if real { pv(c, "tc", 0.0) } else { 0.0 };
                let r = (r0 * (1.0 + tc * 1e-6 * (temp_c - 27.0))).max(1e-9);
                cir.add(El::R { a: n[0], b: n[1], g: 1.0 / r });
                cir.checks.push(Check { comp: c.id, name, kind: CK::Power { a: n[0], b: n[1], r, max: pv(c, "power", 0.25) } });
            }
            "pot" => {
                let r0 = pv(c, "resistance", 10e3).max(1e-6);
                let mut f = (pv(c, "pos", 50.0) / 100.0).clamp(0.0, 1.0);
                if ps(c, "taper") == "Logaritamska" {
                    f = (100f64.powf(f) - 1.0) / 99.0;
                }
                let r1 = (r0 * f).max(1e-3);
                let r2 = (r0 * (1.0 - f)).max(1e-3);
                cir.add(El::R { a: n[0], b: n[2], g: 1.0 / r1 });
                cir.add(El::R { a: n[2], b: n[1], g: 1.0 / r2 });
            }
            "ntc" | "ptc" => {
                let r25 = pv(c, "r25", 10e3).max(1e-6);
                let t = pv(c, "temp", 25.0);
                let r = if c.def == "ntc" {
                    r25 * (pv(c, "beta", 3950.0) * (1.0 / (t + 273.15) - 1.0 / 298.15)).exp()
                } else {
                    r25 * (1.0 + pv(c, "alpha", 0.4) / 100.0 * (t - 25.0)).max(0.01)
                };
                cir.add(El::R { a: n[0], b: n[1], g: 1.0 / r.max(1e-6) });
            }
            "ldr" => {
                let rl = pv(c, "rlight", 10e3).max(1.0);
                let rd = pv(c, "rdark", 1e6).max(rl);
                let gamma = (rd / rl).log10().max(0.1) / 2.0; // od 0.1 do 10 lux
                let lux = pv(c, "lux", 100.0).max(1e-3);
                let r = (rl * (lux / 10.0).powf(-gamma)).clamp(1.0, rd);
                cir.add(El::R { a: n[0], b: n[1], g: 1.0 / r });
            }
            "c_c0g" | "c_x7r" | "c_film" | "c_elec" | "c_tant" => {
                let cv = pv(c, "cap", 1e-6).max(1e-15);
                let esr = if real { pv(c, "esr", 0.0) } else { 0.0 };
                let st = cir.state();
                if esr > 1e-9 {
                    let mid = cir.node();
                    cir.add(El::R { a: n[0], b: mid, g: 1.0 / esr });
                    cir.add(El::C { a: mid, b: n[1], c: cv, st });
                } else {
                    cir.add(El::C { a: n[0], b: n[1], c: cv, st });
                }
                cir.checks.push(Check { comp: c.id, name, kind: CK::Volt { a: n[0], b: n[1], max: pv(c, "volt", 1e9) } });
            }
            "l_air" | "l_ferrite" => {
                let l = pv(c, "ind", 1e-3).max(1e-12);
                let r = if real { pv(c, "dcr", 0.0) } else { 0.0 };
                let br = cir.branch();
                let st = cir.state();
                cir.add(El::L { a: n[0], b: n[1], l, r, br, st });
            }
            "vdc" => {
                let rint = if real { pv(c, "rint", 0.0) } else { 0.0 };
                let br = cir.branch();
                let w = Wave::Dc(pv(c, "voltage", 5.0));
                if rint > 1e-9 {
                    let mid = cir.node();
                    cir.add(El::V { p: mid, n: n[0], w, br });
                    cir.add(El::R { a: mid, b: n[1], g: 1.0 / rint });
                } else {
                    cir.add(El::V { p: n[1], n: n[0], w, br });
                }
            }
            "vac" => {
                let br = cir.branch();
                cir.add(El::V {
                    p: n[1], n: n[0], br,
                    w: Wave::Sin { off: pv(c, "offset", 0.0), amp: pv(c, "amp", 5.0), f: pv(c, "freq", 1e3).max(1e-6), ph: pv(c, "phase", 0.0) },
                });
            }
            "vpulse" => {
                let br = cir.branch();
                cir.add(El::V {
                    p: n[1], n: n[0], br,
                    w: Wave::Pulse {
                        v1: pv(c, "v1", 0.0), v2: pv(c, "v2", 5.0), f: pv(c, "freq", 1e3).max(1e-6),
                        duty: pv(c, "duty", 50.0) / 100.0, tr: pv(c, "tr", 1e-9),
                    },
                });
            }
            "funcgen" => {
                let br = cir.branch();
                let f = pv(c, "freq", 1e3).max(1e-6);
                let off = pv(c, "offset", 0.0);
                let amp = pv(c, "amp", 1.0);
                let w = match ps(c, "wave") {
                    "Pravokutni" => Wave::Pulse { v1: off - amp, v2: off + amp, f, duty: pv(c, "duty", 50.0) / 100.0, tr: 1e-9 },
                    "Trokutasti" => Wave::Tri { off, amp, f },
                    _ => Wave::Sin { off, amp, f, ph: 0.0 },
                };
                cir.add(El::V { p: n[1], n: n[0], w, br });
            }
            "idc" => cir.add(El::I { p: n[0], n: n[1], w: Wave::Dc(pv(c, "current", 1e-3)) }),
            "d_std" | "d_schottky" | "d_zener" | "d_led" => {
                let model = ps(c, "model");
                let (is0, nn, rs, bv, eg, xti) = if c.def == "d_led" {
                    let vf = led_vf(model);
                    let nn = 2.0;
                    let is = 0.02 * (-vf / (nn * vth(TNOM))).exp();
                    (is, nn, 3.0, None, 1.6, 3.0)
                } else {
                    let (is, nn, rs, bv) = dio_model(model);
                    let (eg, xti) = if c.def == "d_schottky" { (0.69, 2.0) } else { (1.11, 3.0) };
                    (is, nn, rs, bv, eg, xti)
                };
                let ratio = tk / TNOM;
                let is = is0 * ratio.powf(xti / nn) * (eg / (nn * vt) * (ratio - 1.0)).exp();
                let dio = Dio { is, n: nn, vt, bv, izt: 0.02, vtz: 0.05 };
                if real && rs > 1e-9 {
                    let mid = cir.node();
                    cir.add(El::R { a: n[0], b: mid, g: 1.0 / rs });
                    cir.add(El::D { a: mid, k: n[1], m: dio });
                } else {
                    cir.add(El::D { a: n[0], k: n[1], m: dio });
                }
                cir.nonlinear = true;
            }
            "q_npn" | "q_pnp" => {
                let (is0, bf0, br) = bjt_model(ps(c, "model"));
                let ratio = tk / TNOM;
                let is = is0 * ratio.powi(3) * (1.11 / vt * (ratio - 1.0)).exp();
                let bf = bf0 * ratio.powf(1.5);
                cir.add(El::Q { c: n[1], b: n[0], e: n[2], m: Bjt { is, bf, br, vt, pnp: c.def == "q_pnp" } });
                cir.add(El::R { a: n[0], b: n[2], g: GMIN });
                cir.add(El::R { a: n[0], b: n[1], g: GMIN });
                cir.nonlinear = true;
            }
            "q_nmos" | "q_pmos" => {
                let (vto0, k0, lambda) = mos_model(ps(c, "model"));
                let dt = temp_c - 27.0;
                let vto = (vto0 - 0.002 * dt).max(0.1);
                let k = k0 * (tk / TNOM).powf(-1.5);
                cir.add(El::M { d: n[1], g: n[0], s: n[2], m: Mos { vto, k, lambda, pmos: c.def == "q_pmos" } });
                cir.nonlinear = true;
            }
            "opamp" | "comp" => {
                let model = ps(c, "model");
                let ideal_op = !real || model == "Idealni";
                let (rin, rout, dhi, dlo) = if ideal_op { (1e12, 1e-3, 0.0, 0.0) } else { opamp_model(model) };
                let a = if ideal_op { pv(c, "a0", 1e5).max(1e6) } else if c.def == "comp" { 1e5 } else { pv(c, "a0", 1e5) };
                let rail = |net: usize, node: usize, default: f64| if count[net] <= 1 { Rail::Const(default) } else { Rail::Node(node) };
                let vp = rail(c.nets[3], n[3], 15.0);
                let vn = rail(c.nets[4], n[4], -15.0);
                if rin < 1e11 {
                    cir.add(El::R { a: n[1], b: n[0], g: 1.0 / rin });
                }
                cir.add(El::Op { out: n[2], inp: n[1], inn: n[0], vp, vn, a, rout, dhi, dlo });
                cir.nonlinear = true;
            }
            "sw" => {
                if ps(c, "state") == "Zatvorena" {
                    cir.add(El::R { a: n[0], b: n[1], g: 1e3 });
                }
            }
            "voltmeter" | "ammeter" | "dmm" => {
                let mode = ps(c, "mode");
                let ac = mode.contains("AC");
                let kind = if c.def == "voltmeter" {
                    "V"
                } else if c.def == "ammeter" {
                    "I"
                } else if mode.starts_with("Napon") {
                    "V"
                } else if mode.starts_with("Struja") {
                    "I"
                } else {
                    "R"
                };
                match kind {
                    "V" => {
                        if real {
                            cir.add(El::R { a: n[0], b: n[1], g: 1.0 / pv(c, "rin", 10e6).max(1.0) });
                        }
                        cir.probes.push(Probe { comp: c.id, role: Role::Volt, kind: PK::V(n[0], n[1]), ac });
                    }
                    "I" => {
                        let r = if real { pv(c, "rshunt", 1e-9) } else { 0.0 };
                        let br = cir.branch();
                        cir.add(El::Vm { p: n[0], n: n[1], r, br });
                        cir.probes.push(Probe { comp: c.id, role: Role::Curr, kind: PK::I(br), ac });
                    }
                    _ => cir.ohm.push((c.id, n[0], n[1])),
                }
            }
            "scope" => {
                if real {
                    cir.add(El::R { a: n[0], b: n[2], g: 1e-6 });
                    cir.add(El::R { a: n[1], b: n[2], g: 1e-6 });
                }
                let ac = ps(c, "coupling") == "AC";
                cir.probes.push(Probe { comp: c.id, role: Role::ScopeA, kind: PK::V(n[0], n[2]), ac });
                cir.probes.push(Probe { comp: c.id, role: Role::ScopeB, kind: PK::V(n[1], n[2]), ac });
            }
            _ => {}
        }
    }
    Ok((cir, node_of))
}

/// Snaga koju komponenta pretvara u toplinu: zbroj (napon pina × struja u pin).
fn comp_powers(comps: &[SComp], node_of: &[usize], x: &[f64], pin_i: &[f64]) -> Vec<f64> {
    let v = |node: usize| if node == 0 { 0.0 } else { x[node - 1] };
    let mut out = Vec::with_capacity(comps.len());
    let mut pos = 0;
    for c in comps {
        let mut p = 0.0;
        if c.def != "gnd" {
            for k in 0..c.nets.len() {
                p += v(node_of[c.nets[k]]) * pin_i[pos + k];
            }
        }
        out.push(p);
        pos += c.nets.len();
    }
    out
}

fn opamp_target(hi: f64, lo: f64, a: f64, vd: f64) -> (f64, f64) {
    let mid = 0.5 * (hi + lo);
    let vr = (0.5 * (hi - lo)).max(1e-3);
    let xx = (a * vd / vr).clamp(-50.0, 50.0);
    let th = xx.tanh();
    (mid + vr * th, a * (1.0 - th * th))
}

fn fmt_reading(role: Role, val: f64, ac: bool, is_dmm_r: bool) -> String {
    let unit = match role {
        Role::Curr => "A",
        _ => "V",
    };
    let _ = is_dmm_r;
    if ac {
        format!("~ {}", fmt_si(val, unit))
    } else {
        fmt_si(val, unit)
    }
}

/// Glavna funkcija: simulira krug i vraća očitanja instrumenata.
pub fn simulate(comps: &[SComp], nnets: usize, set: &Settings, analysis: Analysis) -> Result<Output, String> {
    let (cir, node_of) = build(comps, nnets, set)?;
    let st0 = vec![[0.0; 2]; cir.nst];
    let x_op = cir.op_solve(&st0, 1.0)?;

    let mut out = Output::default();
    let v = |node: usize| if node == 0 { 0.0 } else { x_op[node - 1] };
    out.net_v = (0..nnets).map(|k| v(node_of[k])).collect();
    for c in comps {
        for k in 0..c.nets.len() {
            out.pin_index.insert((c.id, k), out.pin_keys.len());
            out.pin_keys.push((c.id, k));
        }
    }
    let st_op = cir.init_state(&x_op);
    out.frames_t.push(0.0);
    out.frames_i.push(cir.pin_currents(comps, &node_of, nnets, &x_op, &st_op, None));
    let mut frames_p: Vec<Vec<f64>> = vec![comp_powers(comps, &node_of, &x_op, &out.frames_i[0])];
    for (c, p) in comps.iter().zip(frames_p[0].iter()) {
        out.power.insert(c.id, *p);
    }

    // upozorenja (statička provjera na radnoj točki)
    for ck in &cir.checks {
        match &ck.kind {
            CK::Power { a, b, r, max } => {
                let vv = v(*a) - v(*b);
                let p = vv * vv / r;
                if p > *max * 1.0001 {
                    out.warnings.push(format!("{}: snaga {} prelazi nazivnih {}", ck.name, fmt_si(p, "W"), fmt_si(*max, "W")));
                }
            }
            CK::Volt { a, b, max } => {
                let vv = (v(*a) - v(*b)).abs();
                if vv > *max * 1.0001 {
                    out.warnings.push(format!("{}: napon {} prelazi nazivnih {}", ck.name, fmt_si(vv, "V"), fmt_si(*max, "V")));
                }
            }
        }
    }

    // očitanja u radnoj točki
    for p in &cir.probes {
        match p.role {
            Role::Volt | Role::Curr => {
                let val = cir.probe_val(p, &x_op);
                out.readings.insert(p.comp, if p.ac { "~ pokreni transient".to_string() } else { fmt_reading(p.role, val, false, false) });
            }
            _ => {}
        }
    }
    // otpor: zasebno rješenje s ugašenim izvorima i testnom strujom 1 mA
    for (id, a, b) in &cir.ohm {
        let mut c2 = build(comps, nnets, set)?.0;
        c2.add(El::It { p: *b, n: *a, i: 1e-3 });
        let x = c2.op_solve(&vec![[0.0; 2]; c2.nst], 0.0)?;
        let vv = |node: usize| if node == 0 { 0.0 } else { x[node - 1] };
        let r = (vv(*a) - vv(*b)) / 1e-3;
        out.readings.insert(*id, if r > 1e9 { "OL (otvoreno)".to_string() } else { fmt_si(r, "Ω") });
    }

    if analysis == Analysis::Op {
        return Ok(out);
    }

    // ---------- vremenska analiza ----------
    let mut fmin: Option<f64> = None;
    let mut fmax: Option<f64> = None;
    for el in &cir.els {
        if let El::V { w, .. } | El::I { w, .. } = el {
            if let Some(f) = w.freq() {
                fmin = Some(fmin.map_or(f, |m: f64| m.min(f)));
                fmax = Some(fmax.map_or(f, |m: f64| m.max(f)));
            }
        }
    }
    let scope_t = comps.iter().find(|c| c.def == "scope").map(|c| pv(c, "delay", 0.0).max(0.0) + pv(c, "tdiv", 1e-3).max(1e-12) * 20.0);
    let tstop = scope_t.or(fmin.map(|f| 10.0 / f)).unwrap_or(10e-3).max(1e-12);
    let mut steps = if scope_t.is_some() { 4000usize } else { 2000usize };
    if let Some(fm) = fmax {
        let need = (tstop * fm * 50.0).ceil() as usize;
        steps = steps.max(need).min(100_000);
    }
    let h = tstop / steps as f64;

    let mut st = cir.init_state(&x_op);
    let mut x = x_op.clone();
    let mut t_vec = vec![0.0];
    let mut traces: Vec<Vec<f64>> = cir.probes.iter().map(|p| vec![cir.probe_val(p, &x)]).collect();
    let stride = (steps / 1500).max(1);
    for k in 1..=steps {
        let t = k as f64 * h;
        x = cir.newton(x, Some((t, h)), &st, 1.0)?;
        cir.update_state(&x, h, &mut st);
        if k % stride == 0 || k == steps {
            let pi = cir.pin_currents(comps, &node_of, nnets, &x, &st, Some(t));
            frames_p.push(comp_powers(comps, &node_of, &x, &pi));
            out.frames_t.push(t);
            out.frames_i.push(pi);
        }
        t_vec.push(t);
        for (i, p) in cir.probes.iter().enumerate() {
            traces[i].push(cir.probe_val(p, &x));
        }
    }
    // srednja snaga u drugoj polovici zapisa (cijeli broj perioda)
    let half = frames_p.len() / 2;
    let n = (frames_p.len() - half).max(1) as f64;
    for (ci, c) in comps.iter().enumerate() {
        let avg: f64 = frames_p[half..].iter().map(|f| f[ci]).sum::<f64>() / n;
        out.power.insert(c.id, avg);
    }
    out.t = t_vec;
    out.tran = true;
    out.tstop = tstop;
    out.steps = steps;

    // očitanja: srednja vrijednost (DC) ili RMS izmjenične komponente (AC) u drugoj polovici
    let half = traces.first().map(|v| v.len() / 2).unwrap_or(0);
    let mut scope_map: HashMap<u32, ScopeTrace> = HashMap::new();
    for (i, p) in cir.probes.iter().enumerate() {
        let tr = &traces[i];
        match p.role {
            Role::Volt | Role::Curr => {
                let w = &tr[half..];
                let mean = w.iter().sum::<f64>() / w.len() as f64;
                let val = if p.ac {
                    (w.iter().map(|y| (y - mean) * (y - mean)).sum::<f64>() / w.len() as f64).sqrt()
                } else {
                    mean
                };
                out.readings.insert(p.comp, fmt_reading(p.role, val, p.ac, false));
            }
            Role::ScopeA | Role::ScopeB => {
                let e = scope_map.entry(p.comp).or_default();
                let data: Vec<f64> = tr.clone();
                let comp = comps.iter().find(|c| c.id == p.comp).unwrap();
                let pin = if p.role == Role::ScopeA { 0 } else { 1 };
                let wired = comps.iter().map(|c| c.nets.iter().filter(|nn| **nn == comp.nets[pin]).count()).sum::<usize>() > 1;
                if p.role == Role::ScopeA {
                    e.a = data;
                    e.a_on = wired;
                } else {
                    e.b = data;
                    e.b_on = wired;
                }
            }
        }
    }
    out.scopes = scope_map;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(id: u32, def: &str, params: &[(&str, &str)], nets: &[usize]) -> SComp {
        SComp { id, def: def.into(), p: params.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(), nets: nets.to_vec(), pins: vec![] }
    }
    fn ideal() -> Settings {
        Settings { ideal: true, temp_c: 27.0, ..Default::default() }
    }
    fn real(t: f64) -> Settings {
        Settings { ideal: false, temp_c: t, ..Default::default() }
    }
    fn num(s: &str) -> f64 {
        // npr. "5.000 V", "1.500 mA"
        let p: Vec<&str> = s.trim_start_matches("~ ").split(' ').collect();
        let m = match p[1].chars().next().unwrap() {
            'k' => 1e3,
            'M' => 1e6,
            'm' => 1e-3,
            'µ' => 1e-6,
            'n' => 1e-9,
            _ => 1.0,
        };
        p[0].parse::<f64>().unwrap() * m
    }

    #[test]
    fn parse() {
        assert_eq!(parse_val("1k"), Some(1000.0));
        assert_eq!(parse_val("4.7k"), Some(4700.0));
        assert_eq!(parse_val("10M"), Some(1e7));
        assert_eq!(parse_val("1meg"), Some(1e6));
        assert!((parse_val("100n").unwrap() - 1e-7).abs() < 1e-20);
        assert_eq!(parse_val("2e3"), Some(2000.0));
        assert_eq!(parse_val("5"), Some(5.0));
        assert_eq!(parse_val("1m"), Some(1e-3));
        assert_eq!(parse_val("abc"), None);
    }

    // nets: 0=GND, 1=Vin, 2=mid
    fn divider(meter_def: &str, set: &Settings) -> Output {
        let comps = vec![
            c(1, "gnd", &[], &[0]),
            c(2, "vdc", &[("voltage", "10")], &[0, 1]),
            c(3, "r_metal", &[("resistance", "1k"), ("tc", "0"), ("power", "0.25")], &[1, 2]),
            c(4, "r_metal", &[("resistance", "1k"), ("tc", "0"), ("power", "0.25")], &[2, 0]),
            c(5, meter_def, &[("mode", "DC"), ("rin", "10M")], &[2, 0]),
        ];
        simulate(&comps, 3, set, Analysis::Op).unwrap()
    }

    #[test]
    fn divider_ideal() {
        let o = divider("voltmeter", &ideal());
        assert_eq!(num(&o.readings[&5]), 5.0);
    }

    #[test]
    fn divider_real_voltmeter_loads_circuit() {
        // 10 MΩ paralelno s 1 kΩ: 500 Ω||10M -> 4.99975 V
        let o = divider("voltmeter", &real(27.0));
        let v = num(&o.readings[&5]);
        assert!((v - 4.99975).abs() < 0.01, "v={v}");
    }

    #[test]
    fn ammeter_series() {
        let comps = vec![
            c(1, "gnd", &[], &[0]),
            c(2, "vdc", &[("voltage", "5")], &[0, 1]),
            c(3, "ammeter", &[("mode", "DC"), ("rshunt", "1n")], &[1, 2]),
            c(4, "r_metal", &[("resistance", "1k")], &[2, 0]),
        ];
        let o = simulate(&comps, 3, &ideal(), Analysis::Op).unwrap();
        assert!((num(&o.readings[&3]) - 5e-3).abs() < 1e-6, "{}", o.readings[&3]);
    }

    #[test]
    fn resistor_temp_coefficient() {
        // tc = 500 ppm/°C, +73 °C -> +3.65 %
        let mk = |t: f64| {
            let comps = vec![
                c(1, "gnd", &[], &[0]),
                c(2, "vdc", &[("voltage", "1")], &[0, 1]),
                c(3, "r_carbon", &[("resistance", "1k"), ("tc", "500")], &[1, 2]),
                c(4, "ammeter", &[("mode", "DC"), ("rshunt", "0")], &[2, 0]),
            ];
            let o = simulate(&comps, 3, &real(t), Analysis::Op).unwrap();
            num(&o.readings[&4])
        };
        let i27 = mk(27.0);
        let i100 = mk(100.0);
        let r27 = 1.0 / i27;
        let r100 = 1.0 / i100;
        assert!((r100 / r27 - (1.0 + 500e-6 * 73.0)).abs() < 1e-3, "{} {}", r27, r100);
    }

    #[test]
    fn diode_drop() {
        // 5 V, 1 kΩ, 1N4148: Vd ≈ 0.6-0.75 V
        let comps = vec![
            c(1, "gnd", &[], &[0]),
            c(2, "vdc", &[("voltage", "5")], &[0, 1]),
            c(3, "r_metal", &[("resistance", "1k")], &[1, 2]),
            c(4, "d_std", &[("model", "1N4148")], &[2, 0]),
            c(5, "voltmeter", &[("mode", "DC")], &[2, 0]),
        ];
        let o = simulate(&comps, 3, &ideal(), Analysis::Op).unwrap();
        let vd = num(&o.readings[&5]);
        assert!(vd > 0.6 && vd < 0.8, "vd={vd}");
    }

    #[test]
    fn diode_temperature_drift() {
        // Vf pada ~ -2 mV/°C
        let mk = |t: f64| {
            let comps = vec![
                c(1, "gnd", &[], &[0]),
                c(2, "vdc", &[("voltage", "5")], &[0, 1]),
                c(3, "r_metal", &[("resistance", "1k")], &[1, 2]),
                c(4, "d_std", &[("model", "1N4007")], &[2, 0]),
                c(5, "voltmeter", &[("mode", "DC")], &[2, 0]),
            ];
            num(&simulate(&comps, 3, &real(t), Analysis::Op).unwrap().readings[&5])
        };
        let d = (mk(77.0) - mk(27.0)) / 50.0;
        assert!(d < -1.0e-3 && d > -3.5e-3, "dV/dT={d}");
    }

    #[test]
    fn zener_clamps() {
        let comps = vec![
            c(1, "gnd", &[], &[0]),
            c(2, "vdc", &[("voltage", "12")], &[0, 1]),
            c(3, "r_metal", &[("resistance", "470")], &[1, 2]),
            c(4, "d_zener", &[("model", "1N4733 (5.1V)")], &[0, 2]),
            c(5, "voltmeter", &[("mode", "DC")], &[2, 0]),
        ];
        let o = simulate(&comps, 3, &ideal(), Analysis::Op).unwrap();
        let v = num(&o.readings[&5]);
        assert!(v > 4.9 && v < 5.5, "vz={v}");
    }

    #[test]
    fn bjt_common_emitter_bias() {
        // Vcc=12, RB=100k, RC=1k, 2N2222: Ib≈(12-0.65)/100k≈113µA, Ic≈beta*Ib (zasićenje ograničeno na ~12 mA)
        let comps = vec![
            c(1, "gnd", &[], &[0]),
            c(2, "vdc", &[("voltage", "12")], &[0, 1]),
            c(3, "r_metal", &[("resistance", "100k")], &[1, 2]),
            c(4, "r_metal", &[("resistance", "1k")], &[1, 3]),
            c(5, "q_npn", &[("model", "2N2222")], &[2, 3, 0]),
            c(6, "voltmeter", &[("mode", "DC")], &[2, 0]),
            c(7, "voltmeter", &[("mode", "DC")], &[3, 0]),
        ];
        let o = simulate(&comps, 4, &ideal(), Analysis::Op).unwrap();
        let vbe = num(&o.readings[&6]);
        let vce = num(&o.readings[&7]);
        assert!(vbe > 0.55 && vbe < 0.8, "vbe={vbe}");
        assert!(vce >= 0.0 && vce < 1.0, "vce={vce}"); // zasićen
    }

    #[test]
    fn opamp_inverting_gain() {
        // Vin 1 V, R1 1k, Rf 10k -> Vout = -10 V
        let comps = vec![
            c(1, "gnd", &[], &[0]),
            c(2, "vdc", &[("voltage", "1")], &[0, 1]),
            c(3, "r_metal", &[("resistance", "1k")], &[1, 2]),
            c(4, "r_metal", &[("resistance", "10k")], &[2, 3]),
            c(5, "opamp", &[("model", "Idealni"), ("a0", "100k")], &[2, 0, 3, 4, 5]),
            c(6, "voltmeter", &[("mode", "DC")], &[3, 0]),
        ];
        let o = simulate(&comps, 6, &ideal(), Analysis::Op).unwrap();
        let v = num(&o.readings[&6]);
        assert!((v + 10.0).abs() < 0.01, "vout={v}");
    }

    #[test]
    fn opamp_saturates_at_rails() {
        // pojačanje 100 s ulazom 1 V -> ograničenje na ±15 V (nespojena napajanja)
        let comps = vec![
            c(1, "gnd", &[], &[0]),
            c(2, "vdc", &[("voltage", "1")], &[0, 1]),
            c(3, "r_metal", &[("resistance", "1k")], &[1, 2]),
            c(4, "r_metal", &[("resistance", "100k")], &[2, 3]),
            c(5, "opamp", &[("model", "Idealni"), ("a0", "100k")], &[2, 0, 3, 4, 5]),
            c(6, "voltmeter", &[("mode", "DC")], &[3, 0]),
        ];
        let o = simulate(&comps, 6, &ideal(), Analysis::Op).unwrap();
        let v = num(&o.readings[&6]);
        assert!((v + 15.0).abs() < 0.2, "vout={v}");
    }

    #[test]
    fn rc_step_response() {
        // R=1k, C=1µ, tau=1 ms; pravokutni 0..5 V, f=100 Hz -> nakon 1 tau ~63% od 5 V
        let comps = vec![
            c(1, "gnd", &[], &[0]),
            c(2, "vpulse", &[("v1", "0"), ("v2", "5"), ("freq", "100"), ("duty", "50"), ("tr", "1n")], &[0, 1]),
            c(3, "r_metal", &[("resistance", "1k")], &[1, 2]),
            c(4, "c_film", &[("cap", "1u")], &[2, 0]),
            c(5, "scope", &[("tdiv", "1m"), ("coupling", "DC")], &[2, 2, 0]),
        ];
        let o = simulate(&comps, 3, &ideal(), Analysis::Tran).unwrap();
        let tr = &o.scopes[&5];
        let ia = o.t.iter().position(|t| *t >= 1e-3).unwrap();
        let v = tr.a[ia];
        assert!((v - 5.0 * (1.0 - (-1.0f64).exp())).abs() < 0.05, "v(tau)={v}");
    }

    #[test]
    fn ac_rms_of_sine() {
        // sinus 10 V amplitude -> RMS 7.071 V
        let comps = vec![
            c(1, "gnd", &[], &[0]),
            c(2, "vac", &[("amp", "10"), ("freq", "50"), ("offset", "0"), ("phase", "0")], &[0, 1]),
            c(3, "r_metal", &[("resistance", "1k")], &[1, 0]),
            c(4, "voltmeter", &[("mode", "AC (RMS)")], &[1, 0]),
            c(5, "voltmeter", &[("mode", "DC")], &[1, 0]),
        ];
        let o = simulate(&comps, 2, &ideal(), Analysis::Tran).unwrap();
        assert!((num(&o.readings[&4]) - 7.071).abs() < 0.05, "{}", o.readings[&4]);
        assert!(num(&o.readings[&5]).abs() < 0.05, "{}", o.readings[&5]);
    }

    #[test]
    fn rectifier_with_cap() {
        // polu-val ispravljač s filtrom: istosmjerni napon blizu vrha - pad na diodi
        let comps = vec![
            c(1, "gnd", &[], &[0]),
            c(2, "vac", &[("amp", "10"), ("freq", "50"), ("offset", "0"), ("phase", "0")], &[0, 1]),
            c(3, "d_std", &[("model", "1N4007")], &[1, 2]),
            c(4, "c_elec", &[("cap", "1m"), ("esr", "0")], &[2, 0]),
            c(5, "r_metal", &[("resistance", "10k")], &[2, 0]),
            c(6, "voltmeter", &[("mode", "DC")], &[2, 0]),
        ];
        let o = simulate(&comps, 3, &ideal(), Analysis::Tran).unwrap();
        let v = num(&o.readings[&6]);
        assert!(v > 8.5 && v < 9.7, "vdc={v}");
    }

    #[test]
    fn rlc_resonance_energy() {
        // LC bez gubitaka: trapezna integracija čuva amplitudu
        let comps = vec![
            c(1, "gnd", &[], &[0]),
            c(2, "vpulse", &[("v1", "0"), ("v2", "1"), ("freq", "1"), ("duty", "99"), ("tr", "1n")], &[0, 1]),
            c(3, "r_metal", &[("resistance", "1")], &[1, 2]),
            c(4, "l_air", &[("ind", "1m"), ("dcr", "0")], &[2, 3]),
            c(5, "c_film", &[("cap", "1u")], &[3, 0]),
            c(6, "scope", &[("tdiv", "1m"), ("coupling", "DC")], &[3, 3, 0]),
        ];
        let o = simulate(&comps, 4, &ideal(), Analysis::Tran).unwrap();
        let mx = o.scopes[&6].a.iter().cloned().fold(f64::MIN, f64::max);
        assert!(mx > 1.5 && mx < 2.1, "max={mx}"); // prebačaj prema ~2 V (R mali)
    }

    #[test]
    fn dmm_resistance_mode() {
        let comps = vec![
            c(1, "gnd", &[], &[0]),
            c(2, "r_metal", &[("resistance", "4.7k")], &[1, 2]),
            c(3, "dmm", &[("mode", "Otpor")], &[1, 2]),
            c(4, "r_metal", &[("resistance", "1")], &[2, 0]),
        ];
        let o = simulate(&comps, 3, &ideal(), Analysis::Op).unwrap();
        // 4.7k + 1 Ω do mase, ali mjeri se između čvorova 1 i 2 (4.7k paralelno s ostatkom preko mase = ništa)
        assert!(num(&o.readings[&3]) > 4000.0, "{}", o.readings[&3]);
    }

    fn kcl_ok(comps: &[SComp], nnets: usize, o: &Output) {
        for (f, fr) in o.frames_i.iter().enumerate() {
            let mut sum = vec![0.0f64; nnets];
            let mut mag = vec![0.0f64; nnets];
            for ((cid, pin), idx) in o.pin_keys.iter().zip(0..) {
                let c = comps.iter().find(|c| c.id == *cid).unwrap();
                sum[c.nets[*pin]] += fr[idx];
                mag[c.nets[*pin]] += fr[idx].abs();
            }
            for n in 0..nnets {
                assert!(sum[n].abs() < 1e-7 + 1e-5 * mag[n], "KCL narušen: okvir {f}, mreža {n}: suma {} (|I| {})", sum[n], mag[n]);
            }
        }
    }

    #[test]
    fn kcl_divider_and_currents() {
        let comps = vec![
            c(1, "gnd", &[], &[0]),
            c(2, "vdc", &[("voltage", "10")], &[0, 1]),
            c(3, "r_metal", &[("resistance", "1k")], &[1, 2]),
            c(4, "r_metal", &[("resistance", "1k")], &[2, 0]),
        ];
        let o = simulate(&comps, 3, &ideal(), Analysis::Op).unwrap();
        kcl_ok(&comps, 3, &o);
        let i = |cid: u32, pin: usize| o.frames_i[0][o.pin_index[&(cid, pin)]];
        assert!((i(3, 0) - 5e-3).abs() < 1e-9, "struja u R1: {}", i(3, 0)); // ulazi u R1 kod pina A
        assert!((i(2, 1) + 5e-3).abs() < 1e-9, "izvor daje 5 mA: {}", i(2, 1)); // + pol daje struju u krug
        assert!(i(1, 0).abs() < 1e-9, "kroz simbol mase ne teče struja (petlja je zatvorena): {}", i(1, 0));
    }

    #[test]
    fn kcl_nonlinear_and_tran() {
        let comps = vec![
            c(1, "gnd", &[], &[0]),
            c(2, "vdc", &[("voltage", "12")], &[0, 1]),
            c(3, "r_metal", &[("resistance", "100k")], &[1, 2]),
            c(4, "r_metal", &[("resistance", "1k")], &[1, 3]),
            c(5, "q_npn", &[("model", "2N2222")], &[2, 3, 0]),
        ];
        let o = simulate(&comps, 4, &ideal(), Analysis::Op).unwrap();
        kcl_ok(&comps, 4, &o);
        let comps = vec![
            c(1, "gnd", &[], &[0]),
            c(2, "vac", &[("amp", "10"), ("freq", "50")], &[0, 1]),
            c(3, "d_std", &[("model", "1N4007")], &[1, 2]),
            c(4, "c_elec", &[("cap", "100u"), ("esr", "0.5")], &[2, 0]),
            c(5, "r_metal", &[("resistance", "1k")], &[2, 0]),
        ];
        let o = simulate(&comps, 3, &real(27.0), Analysis::Tran).unwrap();
        assert!(o.frames_i.len() > 100);
        kcl_ok(&comps, 3, &o);
    }

    #[test]
    fn kcl_opamp_with_supplies() {
        // op-amp sa spojenim napajanjem ±12 V: struja izlaza dolazi iz napajanja
        let comps = vec![
            c(1, "gnd", &[], &[0]),
            c(2, "vdc", &[("voltage", "1")], &[0, 1]),
            c(3, "r_metal", &[("resistance", "1k")], &[1, 2]),
            c(4, "r_metal", &[("resistance", "10k")], &[2, 3]),
            c(5, "opamp", &[("model", "Idealni"), ("a0", "100k")], &[2, 0, 3, 4, 5]),
            c(6, "vdc", &[("voltage", "12")], &[0, 4]),
            c(7, "vdc", &[("voltage", "12")], &[5, 0]),
            c(8, "r_metal", &[("resistance", "1k")], &[3, 0]),
        ];
        let o = simulate(&comps, 6, &ideal(), Analysis::Op).unwrap();
        kcl_ok(&comps, 6, &o);
    }

    #[test]
    fn power_balance_and_resistor_heat() {
        let comps = vec![
            c(1, "gnd", &[], &[0]),
            c(2, "vdc", &[("voltage", "10")], &[0, 1]),
            c(3, "r_metal", &[("resistance", "100")], &[1, 0]),
        ];
        let o = simulate(&comps, 2, &ideal(), Analysis::Op).unwrap();
        assert!((o.power[&3] - 1.0).abs() < 1e-9, "{}", o.power[&3]);
        assert!((o.power[&2] + 1.0).abs() < 1e-9, "{}", o.power[&2]);
        assert!(o.power[&1].abs() < 1e-12);
    }

    #[test]
    fn capacitor_esr_heats_only_with_ripple_current() {
        let dc = vec![
            c(1, "gnd", &[], &[0]),
            c(2, "vdc", &[("voltage", "10")], &[0, 1]),
            c(3, "r_metal", &[("resistance", "100")], &[1, 2]),
            c(4, "c_elec", &[("cap", "100u"), ("esr", "1")], &[2, 0]),
        ];
        let o = simulate(&dc, 3, &real(27.0), Analysis::Op).unwrap();
        assert!(o.power[&4].abs() < 1e-9, "{}", o.power[&4]);
        let ac = vec![
            c(1, "gnd", &[], &[0]),
            c(2, "vac", &[("amp", "10"), ("freq", "50")], &[0, 1]),
            c(3, "r_metal", &[("resistance", "10")], &[1, 2]),
            c(4, "c_elec", &[("cap", "1m"), ("esr", "1")], &[2, 0]),
        ];
        let o = simulate(&ac, 3, &real(27.0), Analysis::Tran).unwrap();
        let z2 = 11.0f64 * 11.0 + 3.183f64 * 3.183;
        let expect = (10.0f64 * 10.0 / 2.0) / z2 * 1.0;
        assert!((o.power[&4] - expect).abs() < expect * 0.03, "P={} očekivano {}", o.power[&4], expect);
    }

    #[test]
    fn per_component_temperature_and_failures() {
        let mk = |t: f64, failed: Option<Fail>| {
            let comps = vec![
                c(1, "gnd", &[], &[0]),
                c(2, "vdc", &[("voltage", "1")], &[0, 1]),
                c(3, "r_carbon", &[("resistance", "1k"), ("tc", "500")], &[1, 2]),
                c(4, "ammeter", &[("mode", "DC"), ("rshunt", "0")], &[2, 0]),
            ];
            let mut set = Settings { ideal: false, temp_c: 27.0, ..Default::default() };
            set.comp_temp.insert(3, t);
            if let Some(f) = failed {
                set.failed.insert(3, f);
            }
            let o = simulate(&comps, 3, &set, Analysis::Op).unwrap();
            num(&o.readings[&4])
        };
        let (cold, hot) = (mk(27.0, None), mk(127.0, None));
        assert!((cold / hot - (1.0 + 500e-6 * 100.0)).abs() < 1e-3, "{cold} {hot}");
        assert!(mk(27.0, Some(Fail::Open)).abs() < 1e-9);
        assert!(mk(27.0, Some(Fail::Short)) > 0.5);
    }

    #[test]
    fn no_ground_error() {
        let comps = vec![c(2, "vdc", &[("voltage", "5")], &[0, 1])];
        assert!(simulate(&comps, 2, &ideal(), Analysis::Op).is_err());
    }
}

