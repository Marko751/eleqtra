#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod analysis;
mod components;
mod scope;
mod sim;
mod theme;
mod thermal;
mod wires;

use components::*;
use theme::*;
use wires::{pin_port, route, split_point, Axis, Endpoint, Junction, PinRef, Port, Route, Wire};
use eframe::egui::{self, Align, Align2, Color32, FontId, Layout, Pos2, Rect, Sense, Stroke, Vec2};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

const GRID: f32 = 20.0;

fn snap(v: f32) -> f32 {
    (v / GRID).round() * GRID
}

fn rot(p: P, r: i32) -> P {
    match r.rem_euclid(360) {
        90 => (-p.1, p.0),
        180 => (-p.0, -p.1),
        270 => (p.1, -p.0),
        _ => p,
    }
}

// ---------- podaci koji se spremaju ----------
#[derive(Serialize, Deserialize, Clone)]
struct Comp {
    id: u32,
    def: String,
    name: String,
    x: f32,
    y: f32,
    rot: i32,
    params: Vec<String>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum RunState {
    Stopped,
    Running,
    Paused,
}

struct Thermal {
    rth: f64,
    cth: f64,
    tmax: f64,
    fail: Option<sim::Fail>,
}

/// Problem koji sprječava simulaciju (npr. uzemljenje nije spojeno).
#[derive(Clone)]
struct Problem {
    title: String,
    msg: String,
    comps: Vec<u32>,
}

struct SimInputs {
    comps: Vec<sim::SComp>,
    nnets: usize,
    pin_net: HashMap<(u32, usize), usize>,
    junction_net: HashMap<u32, usize>,
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
struct Doc {
    comps: Vec<Comp>,
    wires: Vec<Wire>,
    junctions: Vec<Junction>,
    next_id: u32,
    counters: HashMap<String, u32>,
    ideal: bool,
    temp: f32,
    origin: [f32; 2],
    zoom: f32,
    last_seen: u64,
    autowipe_min: u32,
}

impl Default for Doc {
    fn default() -> Self {
        Self {
            comps: vec![],
            wires: vec![],
            junctions: vec![],
            next_id: 1,
            counters: HashMap::new(),
            ideal: true,
            temp: 27.0,
            origin: [500.0, 300.0],
            zoom: 1.0,
            last_seen: 0,
            autowipe_min: 5,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Sel {
    Comp(u32),
    Wire(u32),
    Junction(u32),
}

enum Drag {
    Comp { id: u32, off: Vec2 },
    Junction { id: u32, off: Vec2 },
    WireMid { id: u32, vertical: bool },
    Pan,
}

struct App {
    doc: Doc,
    lib: Vec<Def>,
    idx: HashMap<&'static str, usize>,
    tool: Option<usize>,
    sel: Option<Sel>,
    pending: Option<Endpoint>,
    open_cat: Option<&'static str>,
    search: String,
    drag: Option<Drag>,
    logo: egui::TextureHandle,
    sim_out: Option<sim::Output>,
    sim_err: Option<String>,
    sig: u64,
    pin_net: HashMap<(u32, usize), usize>,
    scope_open: Option<u32>,
    run_state: RunState,
    sim_clock: f64,
    speed_idx: usize,
    anim_clock: f32,
    comp_temp: HashMap<u32, f64>,
    failed: HashMap<u32, sim::Fail>,
    heat_warn: HashSet<u32>,
    temps_at_solve: HashMap<u32, f64>,
    since_solve: f64,
    alert_active: bool,
    wire_modern: bool,
    wordmark: egui::TextureHandle,
    show_flow: bool,
    electron: bool,
    show_nodes: bool,
    frame: usize,
    frame_f: f32,
    playing: bool,
    analysis_open: bool,
    an_tab: usize,
    millman_node: usize,
    save_win: bool,
    open_win: bool,
    file_name: String,
    files: Vec<String>,
    net_names: Vec<String>,
    an_comps: Vec<sim::SComp>,
    an_nnets: usize,
    notice: String,
    show_heat: bool,
    show_minimap: bool,
    ansi: bool,
    anim_fps: u8,
    sim_gen: u64,
    flows_cache: Option<((u64, usize), f64, HashMap<u32, f64>)>,
    ansi_lib: Vec<Option<Vec<Prim>>>,
    chain_w: Vec<u32>,
    chain_j: Vec<u32>,
    junction_net: HashMap<u32, usize>,
    problems: Vec<Problem>,
    alert_win: bool,
    unwired: usize,
    temp_open: bool,
    temp_anchor: Rect,
    scope_hold: Option<(u32, sim::ScopeTrace, Vec<f64>)>,
    scope_cursors: bool,
    scope_cur: [f32; 2],
    scope_cur_sel: usize,
    scope_show: [bool; 2],
}

// ---------- crtanje komponente (isto za ploču i za ikone) ----------
fn draw_def(painter: &egui::Painter, shapes: &[Prim], center: Pos2, scale: f32, r: i32, color: Color32, width: f32) {
    let pt = |q: P| {
        let q = rot(q, r);
        center + Vec2::new(q.0, q.1) * scale
    };
    let stroke = Stroke::new(width, color);
    for s in shapes {
        match s {
            Prim::Line(a, b) => {
                painter.line_segment([pt(*a), pt(*b)], stroke);
            }
            Prim::Poly(pts, closed) => {
                let mut v: Vec<Pos2> = pts.iter().map(|q| pt(*q)).collect();
                if *closed {
                    v.push(v[0]);
                }
                painter.add(egui::Shape::line(v, stroke));
            }
            Prim::Fill(pts) => {
                let v: Vec<Pos2> = pts.iter().map(|q| pt(*q)).collect();
                painter.add(egui::Shape::convex_polygon(v, color, Stroke::NONE));
            }
            Prim::Circle(c, rad) => {
                painter.circle_stroke(pt(*c), rad * scale, stroke);
            }
            Prim::Rect(a, b) => {
                let v = vec![pt(*a), pt((b.0, a.1)), pt(*b), pt((a.0, b.1)), pt(*a)];
                painter.add(egui::Shape::line(v, stroke));
            }
            Prim::Text(c, s, size) => {
                painter.text(pt(*c), Align2::CENTER_CENTER, s, FontId::proportional(size * scale), color);
            }
        }
    }
}

/// Treba li obrisati krug: program je bio zatvoren dulje od zadanog vremena.
fn should_wipe(doc: &Doc, now: u64) -> bool {
    doc.autowipe_min > 0 && doc.last_seen > 0 && !doc.comps.is_empty() && now.saturating_sub(doc.last_seen) > doc.autowipe_min as u64 * 60
}

fn unix_now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn save_dir() -> std::path::PathBuf {
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).unwrap_or_default();
    std::path::PathBuf::from(home).join("Documents").join("Eleqtra")
}

fn list_saves() -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(save_dir())
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .filter_map(|e| {
                    let p = e.path();
                    if p.extension().and_then(|x| x.to_str()) == Some("json") {
                        p.file_stem().and_then(|x| x.to_str()).map(|s| s.to_string())
                    } else {
                        None
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

/// Čisti učitani dokument: nepoznate komponente, novi parametri, žice bez kraja.
fn sanitize(doc: &mut Doc, lib: &[Def], idx: &HashMap<&'static str, usize>) {
    doc.comps.retain(|c| idx.contains_key(c.def.as_str()));
    for c in doc.comps.iter_mut() {
        let d = &lib[idx[c.def.as_str()]];
        let mut np: Vec<String> = d.params.iter().map(|q| q.def.clone()).collect();
        for (i, v) in c.params.iter().enumerate().take(np.len()) {
            np[i] = v.clone();
        }
        c.params = np;
    }
    let comps = doc.comps.clone();
    let jids: HashSet<u32> = doc.junctions.iter().map(|j| j.id).collect();
    let ok = |e: &Endpoint| match e {
        Endpoint::Pin(r) => comps.iter().find(|c| c.id == r.comp).map(|c| r.pin < lib[idx[c.def.as_str()]].pins.len()).unwrap_or(false),
        Endpoint::Junction { junction } => jids.contains(junction),
    };
    doc.wires.retain(|w| ok(&w.a) && ok(&w.b));
    // spojišta bez ijedne žice nisu potrebna
    let used: HashSet<u32> = doc
        .wires
        .iter()
        .flat_map(|w| [w.a, w.b])
        .filter_map(|e| if let Endpoint::Junction { junction } = e { Some(junction) } else { None })
        .collect();
    doc.junctions.retain(|j| used.contains(&j.id));
    let max_id = doc
        .comps
        .iter()
        .map(|c| c.id)
        .chain(doc.wires.iter().map(|w| w.id))
        .chain(doc.junctions.iter().map(|j| j.id))
        .max()
        .unwrap_or(0);
    doc.next_id = doc.next_id.max(max_id + 1);
}

fn node_label(painter: &egui::Painter, pos: Pos2, text: &str) {
    let g = painter.layout_no_wrap(text.to_string(), FontId::monospace(12.0), Color32::from_rgb(165, 243, 252));
    let r = Rect::from_min_size(pos, g.size() + Vec2::new(14.0, 7.0));
    painter.rect(r, 6.0, Color32::from_rgba_unmultiplied(8, 40, 52, 235), Stroke::new(1.0, ACCENT.gamma_multiply(0.55)), egui::StrokeKind::Inside);
    painter.galley(r.min + Vec2::new(7.0, 3.5), g, Color32::WHITE);
}

fn point_at(pts: &[Pos2], mut s: f32) -> Pos2 {
    for w in pts.windows(2) {
        let l = (w[1] - w[0]).length();
        if s <= l || l == 0.0 {
            return if l == 0.0 { w[0] } else { w[0] + (w[1] - w[0]) * (s / l) };
        }
        s -= l;
    }
    *pts.last().unwrap()
}

/// Animirane točke (struja) duž izlomljene linije. dir = +1 od prve prema zadnjoj točki.
fn flow_dots(painter: &egui::Painter, pts: &[Pos2], dir: f32, t: f32, color: Color32, radius: f32, spacing: f32, speed: f32) {
    let total: f32 = pts.windows(2).map(|w| (w[1] - w[0]).length()).sum();
    if total < 2.0 || spacing < 3.0 {
        return;
    }
    let n = (total / spacing).ceil() as i32 + 1;
    let phase = (t * speed * dir).rem_euclid(spacing);
    for k in 0..n {
        let s = (k as f32 * spacing + phase).rem_euclid(total);
        painter.circle_filled(point_at(pts, s), radius, color);
    }
}

/// Struje po žicama: stablo razapinjanja svake mreže, tokovi iz zbroja struja pinova.
fn wire_flows(wires: &[Wire], pin_cur: &dyn Fn(Endpoint) -> f64) -> HashMap<u32, f64> {
    type K = Endpoint;
    let key = |e: &Endpoint| match e {
        Endpoint::Pin(p) => (0u8, p.comp, p.pin as u32),
        Endpoint::Junction { junction } => (1u8, *junction, 0),
    };
    let mut adj: HashMap<K, Vec<(u32, K, bool)>> = HashMap::new();
    for w in wires {
        adj.entry(w.a).or_default().push((w.id, w.b, true));
        adj.entry(w.b).or_default().push((w.id, w.a, false));
    }
    let mut keys: Vec<K> = adj.keys().copied().collect();
    keys.sort_by_key(|k| key(k));
    let mut seen: HashSet<K> = HashSet::new();
    let mut out = HashMap::new();
    for start in keys {
        if seen.contains(&start) {
            continue;
        }
        let mut order = vec![];
        let mut parent: HashMap<K, (u32, K, bool)> = HashMap::new();
        let mut stack = vec![start];
        seen.insert(start);
        while let Some(u) = stack.pop() {
            order.push(u);
            for (wid, v, u_is_a) in &adj[&u] {
                if !seen.contains(v) {
                    seen.insert(*v);
                    parent.insert(*v, (*wid, u, *u_is_a));
                    stack.push(*v);
                }
            }
        }
        let mut sum: HashMap<K, f64> = order.iter().map(|p| (*p, pin_cur(*p))).collect();
        for p in order.iter().rev() {
            if let Some((wid, par, par_is_a)) = parent.get(p) {
                let sub = sum[p];
                *sum.get_mut(par).unwrap() += sub;
                out.insert(*wid, if *par_is_a { sub } else { -sub });
            }
        }
    }
    out
}

fn temp_label(painter: &egui::Painter, pos: Pos2, text: &str, col: Color32) {
    let g = painter.layout_no_wrap(text.to_string(), bold(11.5), col);
    let r = Rect::from_center_size(pos, g.size() + Vec2::new(14.0, 6.0));
    painter.rect(r, 9.0, col.gamma_multiply(0.14), Stroke::new(1.0, col.gamma_multiply(0.55)), egui::StrokeKind::Inside);
    painter.galley(r.min + Vec2::new(7.0, 3.0), g, col);
}

fn lerp_c(c: Color32) -> Color32 {
    Color32::from_rgb((c.r() as u16 + 40).min(255) as u8, (c.g() as u16 + 30).min(255) as u8, (c.b() as u16 + 20).min(255) as u8)
}

fn readout(painter: &egui::Painter, pos: Pos2, text: &str, zoom: f32) {
    let font = FontId::monospace((12.5 * zoom).clamp(10.5, 18.0));
    let g = painter.layout_no_wrap(text.to_string(), font, Color32::from_rgb(110, 255, 170));
    let r = Rect::from_center_size(pos, g.size() + Vec2::new(16.0, 9.0));
    painter.rect_filled(r.translate(Vec2::new(0.0, 2.0)).expand(1.0), 7.0, Color32::from_black_alpha(90));
    painter.rect(r, 7.0, Color32::from_rgb(5, 22, 16), Stroke::new(1.0, Color32::from_rgb(28, 96, 64)), egui::StrokeKind::Inside);
    painter.galley(r.min + Vec2::new(8.0, 4.5), g, Color32::WHITE);
}

/// Žica pod pravim kutom sa zaobljenim zavojem (u ekranskim koordinatama).


/// Mreža točaka kao jedna mreža (mesh): vrlo jeftino za procesor i grafičku karticu.
fn draw_grid(painter: &egui::Painter, rect: Rect, origin: Vec2, zoom: f32) {
    let mut step = GRID;
    while step * zoom < 12.0 && step < 20000.0 {
        step *= 5.0;
    }
    let sp = step * zoom;
    let ix0 = (-origin.x / sp).floor() as i32;
    let iy0 = (-origin.y / sp).floor() as i32;
    let nx = (rect.width() / sp).ceil() as i32 + 2;
    let ny = (rect.height() / sp).ceil() as i32 + 2;
    if (nx as i64) * (ny as i64) > 20000 {
        return;
    }
    let mut mesh = egui::Mesh::default();
    mesh.reserve_triangles((nx * ny * 2) as usize);
    mesh.reserve_vertices((nx * ny * 4) as usize);
    for j in 0..ny {
        let iy = iy0 + j;
        let y = rect.min.y + origin.y + iy as f32 * sp;
        if y < rect.min.y - 3.0 || y > rect.max.y + 3.0 {
            continue;
        }
        for i in 0..nx {
            let ix = ix0 + i;
            let x = rect.min.x + origin.x + ix as f32 * sp;
            if x < rect.min.x - 3.0 || x > rect.max.x + 3.0 {
                continue;
            }
            let major = ix.rem_euclid(5) == 0 && iy.rem_euclid(5) == 0;
            let (h, c) = if major { (1.6, DOT_MAJOR) } else { (0.9, DOT) };
            mesh.add_colored_rect(Rect::from_center_size(Pos2::new(x, y), Vec2::splat(h * 2.0)), c);
        }
    }
    painter.add(egui::Shape::mesh(mesh));
}

/// Oznaka u dvije boje: ime (bijelo) + vrijednost (boja vrste komponente).
fn draw_label2(painter: &egui::Painter, pos: Pos2, name: &str, val: &str, zoom: f32, vcol: Color32) {
    let sz = (12.0 * zoom).clamp(9.5, 17.0);
    let g1 = painter.layout_no_wrap(name.to_string(), bold(sz), TEXT);
    let g2 = painter.layout_no_wrap(val.to_string(), FontId::proportional(sz), vcol);
    let gap = if val.is_empty() { 0.0 } else { 5.0 };
    let (w1, w2, h) = (g1.size().x, g2.size().x, g1.size().y);
    let x0 = pos.x - (w1 + gap + w2) / 2.0;
    let y = pos.y - h / 2.0;
    painter.galley(Pos2::new(x0, y), g1, TEXT);
    painter.galley(Pos2::new(x0 + w1 + gap, y), g2, vcol);
}

/// Strelica smjera struje na sredini žice.
fn chevron(painter: &egui::Painter, pts: &[Pos2], dir: f32, color: Color32, size: f32) {
    let total: f32 = pts.windows(2).map(|w| (w[1] - w[0]).length()).sum();
    if total < 44.0 {
        return;
    }
    let mid = point_at(pts, total / 2.0);
    let d = (point_at(pts, total / 2.0 + 3.0) - point_at(pts, total / 2.0 - 3.0)).normalized() * dir;
    if !d.x.is_finite() {
        return;
    }
    let n = Vec2::new(-d.y, d.x);
    let tip = mid + d * size;
    let base = mid - d * size * 0.5;
    painter.add(egui::Shape::convex_polygon(vec![tip, base + n * size * 0.75, base - n * size * 0.75], color, Stroke::NONE));
}

fn dist_to_seg(p: Pos2, a: Pos2, b: Pos2) -> f32 {
    let ab = b - a;
    let l2 = ab.length_sq();
    if l2 == 0.0 {
        return (p - a).length();
    }
    let t = (((p - a).x * ab.x + (p - a).y * ab.y) / l2).clamp(0.0, 1.0);
    (p - (a + ab * t)).length()
}

fn round_poly(pts: &[Pos2], zoom: f32) -> Vec<Pos2> {
    if pts.len() < 3 {
        return pts.to_vec();
    }
    let mut out = vec![pts[0]];
    for i in 1..pts.len() - 1 {
        let (a, c, b) = (pts[i - 1], pts[i], pts[i + 1]);
        let (d1, d2) = ((c - a).length(), (b - c).length());
        if d1 < 1.0 || d2 < 1.0 {
            out.push(c);
            continue;
        }
        let r = (11.0 * zoom).min(d1 * 0.5).min(d2 * 0.5);
        let (p0, p1) = (c + (a - c) / d1 * r, c + (b - c) / d2 * r);
        out.push(p0);
        for k in 1..=5 {
            let t = k as f32 / 6.0;
            let u = 1.0 - t;
            out.push(Pos2::new(u * u * p0.x + 2.0 * u * t * c.x + t * t * p1.x, u * u * p0.y + 2.0 * u * t * c.y + t * t * p1.y));
        }
        out.push(p1);
    }
    out.push(*pts.last().unwrap());
    out
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let doc: Doc = cc.storage.and_then(|s| eframe::get_value(s, eframe::APP_KEY)).unwrap_or_default();
        Self::build(&cc.egui_ctx, doc)
    }

    fn build(ctx: &egui::Context, mut doc: Doc) -> Self {
        let lib = library();
        let idx: HashMap<&'static str, usize> = lib.iter().enumerate().map(|(i, d)| (d.id, i)).collect();
        sanitize(&mut doc, &lib, &idx);
        // Automatsko brisanje: ako je program bio zatvoren dulje od zadanog vremena, krug se briše
        let now = unix_now();
        let mut notice = String::new();
        if should_wipe(&doc, now) {
            notice = format!("Prethodni krug je automatski obrisan (program je bio zatvoren dulje od {} min).", doc.autowipe_min);
            let (ideal, temp, aw) = (doc.ideal, doc.temp, doc.autowipe_min);
            doc = Doc::default();
            doc.ideal = ideal;
            doc.temp = temp;
            doc.autowipe_min = aw;
        }
        doc.last_seen = now;

        theme::apply(ctx);
        let ansi_lib: Vec<Option<Vec<Prim>>> = lib.iter().map(ansi_shapes).collect();

        let load = |name: &str, bytes: &[u8]| {
            let img = eframe::icon_data::from_png_bytes(bytes).expect("slika");
            ctx.load_texture(name, egui::ColorImage::from_rgba_unmultiplied([img.width as usize, img.height as usize], &img.rgba), egui::TextureOptions::LINEAR)
        };
        let logo = load("mark", include_bytes!("../assets/mark.png"));
        let wordmark = load("wordmark", include_bytes!("../assets/wordmark.png"));

        Self {
            doc, lib, idx, tool: None, sel: None, pending: None, open_cat: None,
            search: String::new(), drag: None, logo,
            sim_out: None, sim_err: None, sig: 0, pin_net: HashMap::new(), scope_open: None,
            run_state: RunState::Stopped, sim_clock: 0.0, speed_idx: 0, anim_clock: 0.0, comp_temp: HashMap::new(), failed: HashMap::new(),
            heat_warn: HashSet::new(), temps_at_solve: HashMap::new(), since_solve: 0.0, alert_active: false, wire_modern: false, wordmark,
            show_flow: true, electron: false, show_nodes: false, frame: 0, frame_f: 0.0, playing: false,
            analysis_open: false, an_tab: 0, millman_node: 1, save_win: false, open_win: false,
            file_name: String::from("krug"), files: vec![], net_names: vec![], an_comps: vec![], an_nnets: 0, notice,
            show_heat: true, show_minimap: true, ansi: false, anim_fps: 2, sim_gen: 0, flows_cache: None, ansi_lib,
            chain_w: vec![], chain_j: vec![], junction_net: HashMap::new(), problems: vec![], alert_win: false, unwired: 0,
            temp_open: false, temp_anchor: Rect::NOTHING,
            scope_hold: None, scope_cursors: false, scope_cur: [2.0, 8.0], scope_cur_sel: 0, scope_show: [true, true],
        }
    }

    fn def_of(&self, c: &Comp) -> &Def {
        &self.lib[self.idx[c.def.as_str()]]
    }

    fn pin_world(&self, r: PinRef) -> P {
        let c = self.doc.comps.iter().find(|c| c.id == r.comp).unwrap();
        let d = self.def_of(c);
        let q = rot((d.pins[r.pin].x, d.pins[r.pin].y), c.rot);
        (c.x + q.0, c.y + q.1)
    }

    fn alloc_id(&mut self) -> u32 {
        let id = self.doc.next_id;
        self.doc.next_id += 1;
        id
    }

    fn ep_world(&self, e: &Endpoint) -> P {
        match e {
            Endpoint::Pin(p) => self.pin_world(*p),
            Endpoint::Junction { junction } => self.doc.junctions.iter().find(|j| j.id == *junction).map(|j| (j.x, j.y)).unwrap_or((0.0, 0.0)),
        }
    }

    fn ep_port(&self, e: &Endpoint) -> Option<Port> {
        match e {
            Endpoint::Pin(p) => {
                let c = self.doc.comps.iter().find(|c| c.id == p.comp)?;
                let d = self.def_of(c);
                Some(pin_port(d.pins[p.pin].x, d.pins[p.pin].y, c.rot))
            }
            Endpoint::Junction { junction } => {
                let j = self.doc.junctions.iter().find(|j| j.id == *junction)?;
                j.axis.map(|h| Port { axis: if h { Axis::H } else { Axis::V }, sign: None })
            }
        }
    }

    fn wire_route(&self, w: &Wire) -> Route {
        route(self.ep_world(&w.a), self.ep_port(&w.a), self.ep_world(&w.b), self.ep_port(&w.b), w.mid)
    }

    fn ep_net(&self, e: &Endpoint) -> Option<usize> {
        match e {
            Endpoint::Pin(p) => self.pin_net.get(&(p.comp, p.pin)).copied(),
            Endpoint::Junction { junction } => self.junction_net.get(junction).copied(),
        }
    }

    fn new_junction(&mut self, x: f32, y: f32, axis: Option<bool>) -> u32 {
        let id = self.alloc_id();
        self.doc.junctions.push(Junction { id, x, y, axis });
        id
    }

    /// Razdvoji žicu u točki `pt` i vrati novo spojište (za spajanje žice na žicu).
    fn split_wire(&mut self, wid: u32, pt: P) -> Option<Endpoint> {
        let wi = self.doc.wires.iter().position(|w| w.id == wid)?;
        let w = self.doc.wires[wi].clone();
        let r = self.wire_route(&w);
        let (_, sp, ax) = split_point(&r.pts, pt)?;
        let jid = self.new_junction(sp.0, sp.1, Some(ax == Axis::H));
        let (id1, id2) = (self.alloc_id(), self.alloc_id());
        self.doc.wires.remove(wi);
        self.doc.wires.push(Wire { id: id1, a: w.a, b: Endpoint::Junction { junction: jid }, mid: w.mid });
        self.doc.wires.push(Wire { id: id2, a: Endpoint::Junction { junction: jid }, b: w.b, mid: w.mid });
        if matches!(self.sel, Some(Sel::Wire(x)) if x == wid) {
            self.sel = None;
        }
        Some(Endpoint::Junction { junction: jid })
    }

    /// Ukloni spojišta koja su ostala bez žica ili slijepa (stupanj 1), počevši od zadanih.
    fn prune_from(&mut self, mut queue: Vec<u32>) {
        while let Some(jid) = queue.pop() {
            let je = Endpoint::Junction { junction: jid };
            let deg = self.doc.wires.iter().filter(|w| w.a == je || w.b == je).count();
            if deg == 0 {
                self.doc.junctions.retain(|j| j.id != jid);
            } else if deg == 1 {
                if let Some(w) = self.doc.wires.iter().find(|w| w.a == je || w.b == je).cloned() {
                    for e in [w.a, w.b] {
                        if let Endpoint::Junction { junction } = e {
                            if junction != jid {
                                queue.push(junction);
                            }
                        }
                    }
                    self.doc.wires.retain(|x| x.id != w.id);
                }
                self.doc.junctions.retain(|j| j.id != jid);
            }
        }
    }

    fn junctions_of(wires: &[Wire]) -> Vec<u32> {
        wires
            .iter()
            .flat_map(|w| [w.a, w.b])
            .filter_map(|e| if let Endpoint::Junction { junction } = e { Some(junction) } else { None })
            .collect()
    }

    fn delete_wire(&mut self, id: u32) {
        let gone: Vec<Wire> = self.doc.wires.iter().filter(|w| w.id == id).cloned().collect();
        self.doc.wires.retain(|w| w.id != id);
        self.prune_from(Self::junctions_of(&gone));
        self.sel = None;
    }

    fn delete_junction(&mut self, id: u32) {
        let je = Endpoint::Junction { junction: id };
        let gone: Vec<Wire> = self.doc.wires.iter().filter(|w| w.a == je || w.b == je).cloned().collect();
        self.doc.wires.retain(|w| w.a != je && w.b != je);
        self.doc.junctions.retain(|j| j.id != id);
        self.prune_from(Self::junctions_of(&gone));
        self.sel = None;
    }

    fn delete_comp(&mut self, id: u32) {
        self.doc.comps.retain(|c| c.id != id);
        let touches = |w: &Wire| [w.a, w.b].iter().any(|e| matches!(e, Endpoint::Pin(p) if p.comp == id));
        let gone: Vec<Wire> = self.doc.wires.iter().filter(|w| touches(w)).cloned().collect();
        self.doc.wires.retain(|w| !touches(w));
        self.prune_from(Self::junctions_of(&gone));
        self.sel = None;
    }

    /// Prekini žicu koja se crta i ukloni dionice napravljene u tom potezu.
    fn cancel_pending(&mut self) {
        if self.pending.is_some() {
            let ws = std::mem::take(&mut self.chain_w);
            let js = std::mem::take(&mut self.chain_j);
            self.doc.wires.retain(|w| !ws.contains(&w.id));
            self.prune_from(js);
        }
        self.pending = None;
        self.chain_w.clear();
        self.chain_j.clear();
    }

    /// Klik na pin, spojište ili točku žice.
    fn wire_click(&mut self, ep: Endpoint) {
        match self.pending {
            None => {
                self.pending = Some(ep);
                self.chain_w.clear();
                self.chain_j.clear();
            }
            Some(a) => {
                if a != ep {
                    let id = self.alloc_id();
                    self.doc.wires.push(Wire { id, a, b: ep, mid: None });
                }
                self.pending = None;
                self.chain_w.clear();
                self.chain_j.clear();
            }
        }
    }

    /// Klik na slobodno mjesto tijekom crtanja: zavoj žice (ili završetak ako je klik na istu točku).
    fn wire_click_free(&mut self, x: f32, y: f32) {
        let Some(a) = self.pending else { return };
        let (ax, ay) = self.ep_world(&a);
        if (ax - x).abs() < 1.0 && (ay - y).abs() < 1.0 {
            self.pending = None;
            self.chain_w.clear();
            self.chain_j.clear();
            return;
        }
        let j = self.new_junction(x, y, None);
        let id = self.alloc_id();
        self.doc.wires.push(Wire { id, a, b: Endpoint::Junction { junction: j }, mid: None });
        self.chain_w.push(id);
        self.chain_j.push(j);
        self.pending = Some(Endpoint::Junction { junction: j });
    }

    fn rotate_comp(&mut self, id: u32) {
        if let Some(c) = self.doc.comps.iter_mut().find(|c| c.id == id) {
            c.rot = (c.rot + 90) % 360;
        }
    }

    fn place(&mut self, tool: usize, x: f32, y: f32) {
        let d = &self.lib[tool];
        let n = self.doc.counters.entry(d.prefix.to_string()).or_insert(0);
        *n += 1;
        let c = Comp {
            id: self.doc.next_id,
            def: d.id.to_string(),
            name: format!("{}{}", d.prefix, n),
            x, y, rot: 0,
            params: d.params.iter().map(|q| q.def.clone()).collect(),
        };
        self.doc.next_id += 1;
        self.doc.comps.push(c);
        self.notice.clear();
    }

    fn label_parts(&self, c: &Comp) -> (String, String) {
        let d = self.def_of(c);
        let mut val = String::new();
        if let Some(key) = d.show {
            if let Some(i) = d.params.iter().position(|q| q.key == key) {
                val.push_str(&c.params[i]);
                if !d.params[i].unit.is_empty() && d.params[i].options.is_empty() {
                    val.push(' ');
                    val.push_str(d.params[i].unit);
                }
            }
        }
        (c.name.clone(), val)
    }

    fn shapes_of(&self, di: usize) -> &[Prim] {
        if self.ansi {
            if let Some(v) = &self.ansi_lib[di] {
                return v;
            }
        }
        &self.lib[di].shapes
    }

    // ---------- simulacija ----------
    fn signature(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        for c in &self.doc.comps {
            c.id.hash(&mut h);
            c.def.hash(&mut h);
            c.name.hash(&mut h);
            let d = self.def_of(c);
            for (i, p) in d.params.iter().enumerate() {
                if d.id == "scope" && matches!(p.key, "adiv" | "bdiv" | "trig" | "coupling" | "apos" | "bpos" | "trig_src" | "trig_edge") {
                    continue;
                }
                c.params[i].hash(&mut h);
            }
        }
        for w in &self.doc.wires {
            (w.a, w.b).hash(&mut h);
        }
        self.doc.ideal.hash(&mut h);
        self.doc.temp.to_bits().hash(&mut h);
        (self.run_state != RunState::Stopped).hash(&mut h);
        h.finish().max(1)
    }

    fn sim_inputs(&self) -> SimInputs {
        fn find(uf: &mut Vec<usize>, x: usize) -> usize {
            let mut r = x;
            while uf[r] != r {
                r = uf[r];
            }
            let mut y = x;
            while uf[y] != r {
                let n = uf[y];
                uf[y] = r;
                y = n;
            }
            r
        }
        let mut off: HashMap<u32, usize> = HashMap::new();
        let mut total = 0;
        for c in &self.doc.comps {
            off.insert(c.id, total);
            total += self.def_of(c).pins.len();
        }
        let jidx: HashMap<u32, usize> = self.doc.junctions.iter().enumerate().map(|(k, j)| (j.id, total + k)).collect();
        let mut uf: Vec<usize> = (0..total + self.doc.junctions.len()).collect();
        let index_of = |e: &Endpoint| -> Option<usize> {
            match e {
                Endpoint::Pin(p) => off.get(&p.comp).map(|o| o + p.pin),
                Endpoint::Junction { junction } => jidx.get(junction).copied(),
            }
        };
        for w in &self.doc.wires {
            if let (Some(a), Some(b)) = (index_of(&w.a), index_of(&w.b)) {
                let (ra, rb) = (find(&mut uf, a), find(&mut uf, b));
                uf[ra] = rb;
            }
        }
        let mut ids: HashMap<usize, usize> = HashMap::new();
        let mut pin_net = HashMap::new();
        let mut comps = Vec::new();
        for c in &self.doc.comps {
            let d = self.def_of(c);
            let mut nets = Vec::new();
            for pi in 0..d.pins.len() {
                let r = find(&mut uf, off[&c.id] + pi);
                let next = ids.len();
                let net = *ids.entry(r).or_insert(next);
                nets.push(net);
                pin_net.insert((c.id, pi), net);
            }
            let mut p: HashMap<String, String> = d.params.iter().enumerate().map(|(i, q)| (q.key.to_string(), c.params[i].clone())).collect();
            p.insert("__name".into(), c.name.clone());
            comps.push(sim::SComp { id: c.id, def: c.def.clone(), p, nets, pins: d.pins.iter().map(|q| q.name.to_string()).collect() });
        }
        let mut junction_net = HashMap::new();
        for (jid, k) in &jidx {
            let r = find(&mut uf, *k);
            if let Some(n) = ids.get(&r) {
                junction_net.insert(*jid, *n);
            }
        }
        SimInputs { nnets: ids.len(), comps, pin_net, junction_net }
    }

    /// Provjera sheme prije simulacije: uzemljenje mora biti stvarno spojeno u shemi.
    fn validate(&self, si: &SimInputs) -> Vec<Problem> {
        let wired: HashSet<(u32, usize)> = self
            .doc
            .wires
            .iter()
            .flat_map(|w| [w.a, w.b])
            .filter_map(|e| e.as_pin().map(|p| (p.comp, p.pin)))
            .collect();
        let is_wired = |c: &sim::SComp, pin: usize| wired.contains(&(c.id, pin));
        let name = |c: &sim::SComp| c.p.get("__name").cloned().unwrap_or_else(|| c.def.clone());
        let circuit: Vec<&sim::SComp> = si.comps.iter().filter(|c| c.def != "gnd" && (0..c.nets.len()).any(|k| is_wired(c, k))).collect();
        if circuit.is_empty() {
            return vec![];
        }
        let gnds: Vec<&sim::SComp> = si.comps.iter().filter(|c| c.def == "gnd").collect();
        let mut out = vec![];
        let gnd_wired: Vec<&&sim::SComp> = gnds.iter().filter(|c| is_wired(c, 0)).collect();
        if gnds.is_empty() {
            out.push(Problem {
                title: "Nedostaje uzemljenje".into(),
                msg: "U shemi nema uzemljenja. Dodaj GND (kategorija Izvori) i spoji ga žicom na krug.".into(),
                comps: vec![],
            });
        } else if gnd_wired.is_empty() {
            out.push(Problem {
                title: "Uzemljenje nije spojeno".into(),
                msg: "GND je samo postavljen na ploču. Spoji njegov pin žicom na krug.".into(),
                comps: gnds.iter().map(|c| c.id).collect(),
            });
        } else {
            // otoci kruga bez veze s uzemljenjem
            let mut uf: Vec<usize> = (0..si.nnets).collect();
            fn find(uf: &mut Vec<usize>, x: usize) -> usize {
                let mut r = x;
                while uf[r] != r {
                    r = uf[r];
                }
                r
            }
            for c in &circuit {
                let nets: Vec<usize> = (0..c.nets.len()).filter(|k| is_wired(c, *k)).map(|k| c.nets[k]).collect();
                for w in nets.windows(2) {
                    let (a, b) = (find(&mut uf, w[0]), find(&mut uf, w[1]));
                    uf[a] = b;
                }
            }
            let ground_roots: HashSet<usize> = gnd_wired.iter().map(|c| find(&mut uf, c.nets[0])).collect();
            let mut islands: Vec<(usize, Vec<&sim::SComp>)> = vec![];
            for c in &circuit {
                let k = (0..c.nets.len()).find(|k| is_wired(c, *k)).unwrap();
                let r = find(&mut uf, c.nets[k]);
                if ground_roots.contains(&r) {
                    continue;
                }
                match islands.iter_mut().find(|(rr, _)| *rr == r) {
                    Some((_, v)) => v.push(c),
                    None => islands.push((r, vec![c])),
                }
            }
            for (_, cs) in islands {
                let names: Vec<String> = cs.iter().map(|c| name(c)).collect();
                out.push(Problem {
                    title: "Dio kruga nije spojen na uzemljenje".into(),
                    msg: format!("Elementi {} nisu spojeni na uzemljenje.", names.join(", ")),
                    comps: cs.iter().map(|c| c.id).collect(),
                });
            }
        }
        for c in si.comps.iter().filter(|c| c.def == "scope") {
            if (is_wired(c, 0) || is_wired(c, 1)) && !is_wired(c, 2) {
                out.push(Problem {
                    title: "Osciloskop nije uzemljen".into(),
                    msg: format!("{}: spoji pin GND osciloskopa na uzemljenje kruga.", name(c)),
                    comps: vec![c.id],
                });
            }
        }
        out
    }

    fn run(&mut self, an: Option<sim::Analysis>) {
        let si = self.sim_inputs();
        self.problems = self.validate(&si);
        if self.problems.is_empty() {
            self.alert_active = false;
        }
        let g = analysis::graph(&si.comps, si.nnets, &[]);
        self.net_names = (0..si.nnets)
            .map(|n| if g.net_node[n] == analysis::NONE { String::new() } else { g.names[g.net_node[n]].clone() })
            .collect();
        let wired_any = self.doc.wires.iter().flat_map(|w| [w.a, w.b]).filter_map(|e| e.as_pin()).map(|p| p.comp).collect::<HashSet<u32>>();
        self.unwired = self.doc.comps.iter().filter(|c| c.def != "gnd" && !wired_any.contains(&c.id)).count();
        let has_circuit = si
            .comps
            .iter()
            .any(|c| c.def != "gnd" && (0..c.nets.len()).any(|k| wired_any.contains(&c.id) && si.pin_net.contains_key(&(c.id, k))));
        self.pin_net = si.pin_net.clone();
        self.junction_net = si.junction_net.clone();
        self.an_comps = si.comps.clone();
        self.an_nnets = si.nnets;
        self.sim_gen += 1;
        if !self.problems.is_empty() {
            self.sim_out = None;
            self.sim_err = if an.is_some() { Some(self.problems[0].msg.clone()) } else { None };
            return;
        }
        let Some(an) = an else {
            self.sim_out = None;
            self.sim_err = None;
            return;
        };
        if !has_circuit {
            self.sim_out = None;
            self.sim_err = None;
            return;
        }
        let mut set = sim::Settings { ideal: self.doc.ideal, temp_c: self.doc.temp as f64, ..Default::default() };
        if !self.doc.ideal {
            set.comp_temp = self.comp_temp.clone();
            set.failed = self.failed.clone();
        }
        match sim::simulate(&si.comps, si.nnets, &set, an) {
            Ok(o) => {
                self.sim_out = Some(o);
                self.sim_err = None;
            }
            Err(e) => {
                self.sim_out = None;
                self.sim_err = Some(e);
            }
        }
        if let Some(o) = &self.sim_out {
            self.frame = self.frame.min(o.frames_i.len().saturating_sub(1));
        }
    }

    fn running(&self) -> bool {
        self.run_state != RunState::Stopped
    }

    fn needs_tran(&self) -> bool {
        self.doc.comps.iter().any(|c| {
            matches!(c.def.as_str(), "scope" | "vac" | "vpulse" | "funcgen")
                || (matches!(c.def.as_str(), "voltmeter" | "ammeter" | "dmm") && c.params.iter().any(|p| p.contains("AC")))
        })
    }

    fn analysis_kind(&self) -> sim::Analysis {
        if self.needs_tran() {
            sim::Analysis::Tran
        } else {
            sim::Analysis::Op
        }
    }

    fn reset_thermal(&mut self) {
        self.comp_temp.clear();
        self.failed.clear();
        self.heat_warn.clear();
        self.temps_at_solve.clear();
        self.sim_clock = 0.0;
        self.since_solve = 0.0;
    }

    /// Pokreni simulaciju (samo ako je uzemljenje spojeno u shemi).
    fn start(&mut self) {
        if !self.problems.is_empty() {
            self.alert_active = true;
            self.alert_win = true;
            return;
        }
        self.alert_active = false;
        self.reset_thermal();
        self.run_state = RunState::Running;
        self.anim_clock = 0.0;
        self.sig = 0;
    }

    fn stop(&mut self) {
        self.run_state = RunState::Stopped;
        self.reset_thermal();
        self.playing = false;
        self.sim_out = None;
        self.sim_err = None;
        self.sig = 0;
    }

    fn toggle_pause(&mut self) {
        self.run_state = match self.run_state {
            RunState::Running => RunState::Paused,
            RunState::Paused => RunState::Running,
            s => s,
        };
    }

    fn solve_now(&mut self) {
        let an = self.analysis_kind();
        self.run(Some(an));
        self.temps_at_solve = self.comp_temp.clone();
        self.since_solve = 0.0;
    }

    fn thermal_of(&self, c: &Comp) -> Option<Thermal> {
        let d = self.def_of(c);
        let get = |k: &str| d.params.iter().position(|p| p.key == k).map(|i| c.params[i].as_str());
        let rth = sim::parse_val(get("rth")?)?;
        let cth = sim::parse_val(get("cth")?)?;
        let tmax = sim::parse_val(get("tmax")?)?;
        let fail = match get("fail")? {
            "Otvoreni krug" => Some(sim::Fail::Open),
            "Kratki spoj" => Some(sim::Fail::Short),
            _ => None,
        };
        Some(Thermal { rth: rth.max(1e-3), cth: cth.max(1e-6), tmax, fail })
    }

    /// Napredovanje simulacije: sat, zagrijavanje komponenti i ponovni izračun kruga.
    /// `real_dt` = stvarno proteklo vrijeme, `sdt` = proteklo vrijeme simulacije (uz odabranu brzinu).
    fn advance(&mut self, real_dt: f64, sdt: f64) {
        self.sim_clock += sdt;
        if self.doc.ideal {
            return;
        }
        let amb = self.doc.temp as f64;
        let Some(power) = self.sim_out.as_ref().map(|o| o.power.clone()) else { return };
        let mut updates: Vec<(u32, f64)> = vec![];
        let mut new_fail: Vec<(u32, Option<sim::Fail>)> = vec![];
        for c in &self.doc.comps {
            let Some(th) = self.thermal_of(c) else { continue };
            let t0 = self.comp_temp.get(&c.id).copied().unwrap_or(amb);
            if self.failed.contains_key(&c.id) {
                updates.push((c.id, thermal::step(t0, 0.0, amb, th.rth, th.cth, sdt)));
                continue;
            }
            let p = power.get(&c.id).copied().unwrap_or(0.0);
            let t1 = thermal::step(t0, p, amb, th.rth, th.cth, sdt);
            updates.push((c.id, t1));
            if t1 > th.tmax && !self.heat_warn.contains(&c.id) {
                new_fail.push((c.id, th.fail));
            }
        }
        let mut need_solve = false;
        for (id, t) in updates {
            self.comp_temp.insert(id, t);
        }
        for (id, f) in new_fail {
            match f {
                Some(fk) => {
                    self.failed.insert(id, fk);
                    need_solve = true;
                }
                None => {
                    self.heat_warn.insert(id);
                }
            }
        }
        self.since_solve += real_dt;
        let drift = self
            .comp_temp
            .iter()
            .map(|(id, t)| (t - self.temps_at_solve.get(id).copied().unwrap_or(amb)).abs())
            .fold(0.0, f64::max);
        if need_solve || (self.since_solve > 0.35 && drift > 0.25) {
            self.solve_now();
        }
    }

    fn cur_frame(&self) -> usize {
        self.sim_out.as_ref().map(|o| self.frame.min(o.frames_i.len().saturating_sub(1))).unwrap_or(0)
    }

    fn pin_cur(&self, key: (u32, usize), frame: usize) -> f64 {
        self.sim_out
            .as_ref()
            .and_then(|o| o.pin_index.get(&key).and_then(|i| o.frames_i.get(frame).map(|f| f[*i])))
            .unwrap_or(0.0)
    }

    fn flows(&self, frame: usize) -> (f64, HashMap<u32, f64>) {
        let Some(o) = &self.sim_out else { return (0.0, HashMap::new()) };
        let Some(fr) = o.frames_i.get(frame) else { return (0.0, HashMap::new()) };
        let imax = fr.iter().fold(0.0f64, |m, v| m.max(v.abs()));
        let cur = |e: Endpoint| match e {
            Endpoint::Pin(p) => o.pin_index.get(&(p.comp, p.pin)).map(|i| fr[*i]).unwrap_or(0.0),
            _ => 0.0,
        };
        (imax, wire_flows(&self.doc.wires, &cur))
    }

    fn new_doc(&mut self) {
        let (ideal, temp, aw) = (self.doc.ideal, self.doc.temp, self.doc.autowipe_min);
        self.doc = Doc::default();
        self.doc.ideal = ideal;
        self.doc.temp = temp;
        self.doc.autowipe_min = aw;
        self.sel = None;
        self.pending = None;
        self.tool = None;
        self.sig = 0;
        self.notice.clear();
    }

    fn save_file(&mut self) {
        let name: String = self.file_name.chars().filter(|c| !"\\/:*?\"<>|".contains(*c)).collect();
        let name = name.trim().to_string();
        if name.is_empty() {
            self.notice = "Upiši ime datoteke.".into();
            return;
        }
        let dir = save_dir();
        let path = dir.join(format!("{name}.json"));
        let res = std::fs::create_dir_all(&dir).and_then(|_| {
            let txt = serde_json::to_string_pretty(&self.doc).map_err(std::io::Error::other)?;
            std::fs::write(&path, txt)
        });
        self.notice = match res {
            Ok(_) => format!("Spremljeno: {}", path.display()),
            Err(e) => format!("Greška pri spremanju: {e}"),
        };
        self.save_win = false;
    }

    fn open_file(&mut self, name: &str) {
        let path = save_dir().join(format!("{name}.json"));
        match std::fs::read_to_string(&path).map_err(|e| e.to_string()).and_then(|t| serde_json::from_str::<Doc>(&t).map_err(|e| e.to_string())) {
            Ok(mut d) => {
                sanitize(&mut d, &self.lib, &self.idx);
                let aw = self.doc.autowipe_min;
                d.autowipe_min = aw;
                d.last_seen = unix_now();
                self.doc = d;
                self.sel = None;
                self.cancel_pending();
                self.tool = None;
                self.sig = 0;
                self.file_name = name.to_string();
                self.notice = format!("Otvoreno: {name}");
            }
            Err(e) => self.notice = format!("Ne mogu otvoriti: {e}"),
        }
        self.open_win = false;
    }


    fn status_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_centered(|ui| {
            ui.add_space(10.0);
            if !self.notice.is_empty() {
                status_dot(ui, WARN);
                ui.label(egui::RichText::new(self.notice.clone()).color(WARN));
                ui.separator();
            }
            if self.doc.comps.is_empty() {
                status_dot(ui, MUTED);
                ui.label(egui::RichText::new("Spremno za rad").color(MUTED));
            } else if self.run_state == RunState::Stopped {
                status_dot(ui, MUTED);
                ui.label(egui::RichText::new("Simulacija nije pokrenuta · pritisni Pokreni").color(MUTED));
            } else if let Some(e) = &self.sim_err {
                status_dot(ui, BAD);
                ui.add(egui::Label::new(egui::RichText::new(e.clone()).color(BAD)).truncate());
            } else if let Some(o) = &self.sim_out {
                status_dot(ui, if self.run_state == RunState::Paused { WARN } else { GOOD });
                let kind = if o.tran { format!("Transient · {}", sim::fmt_si(o.tstop, "s")) } else { "DC radna točka".to_string() };
                let state = if self.run_state == RunState::Paused { "Pauza" } else { "Simulacija radi" };
                ui.label(egui::RichText::new(format!("{state} · {kind}")).color(MUTED));
                for w in &o.warnings {
                    chip(ui, w, WARN);
                }
            } else {
                status_dot(ui, MUTED);
                ui.label(egui::RichText::new("Spoji komponente žicama").color(MUTED));
            }
            let mut names: Vec<(String, &str, Color32)> = vec![];
            for c in &self.doc.comps {
                if self.failed.contains_key(&c.id) {
                    names.push((c.name.clone(), "KVAR", BAD));
                } else if self.heat_warn.contains(&c.id) {
                    names.push((c.name.clone(), "pregrijano", WARN));
                }
            }
            for (n, what, col) in names {
                chip(ui, &format!("{n} {what}"), col);
            }
            if self.unwired > 0 && !self.doc.comps.is_empty() {
                chip(ui, &format!("{} nespojeno", self.unwired), MUTED);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(10.0);
                if self.doc.ideal {
                    chip(ui, "Idealno", GOOD);
                } else {
                    chip(ui, &format!("Stvarno · {:.0} °C", self.doc.temp), WARN);
                }
                if let Some(o) = &self.sim_out {
                    let n = o.frames_i.len();
                    if o.tran && n > 1 {
                        ui.separator();
                        ui.label(egui::RichText::new(format!("t = {}", sim::fmt_si(o.frames_t[self.frame.min(n - 1)], "s"))).monospace());
                        ui.spacing_mut().slider_width = 200.0;
                        if ui.add(egui::Slider::new(&mut self.frame, 0..=n - 1).show_value(false)).changed() {
                            self.playing = false;
                            self.frame_f = self.frame as f32;
                        }
                        let (icon, txt) = if self.playing { (Icon::Stop, "Pauza") } else { (Icon::Play, "Struje") };
                        if accent_button(ui, icon, txt, false).on_hover_text("Reprodukcija struja kroz vrijeme").clicked() {
                            self.playing = !self.playing;
                            self.frame_f = self.frame as f32;
                        }
                    }
                }
            });
        });
    }

    fn analysis_window(&mut self, ctx: &egui::Context) {
        if !self.analysis_open {
            return;
        }
        let mut open = true;
        egui::Window::new("Analiza kruga (DC radna točka)").open(&mut open).default_size([600.0, 540.0]).show(ctx, |ui| {
            let Some(out) = self.sim_out.as_ref() else {
                ui.label("Nema rezultata simulacije. Popravi krug (pogledaj donju traku).");
                return;
            };
            let g = analysis::graph(&self.an_comps, self.an_nnets, &out.net_v);
            ui.horizontal(|ui| {
                for (i, t) in ["KCL (struje)", "KVL (naponi)", "Millman", "Elementi"].iter().enumerate() {
                    ui.selectable_value(&mut self.an_tab, i, *t);
                }
            });
            ui.separator();
            let good = Color32::from_rgb(74, 222, 128);
            let bad = Color32::from_rgb(248, 113, 113);
            egui::ScrollArea::vertical().show(ui, |ui| match self.an_tab {
                0 => {
                    ui.label(egui::RichText::new("Prvi Kirchhoffov zakon: zbroj struja koje iz čvora ulaze u elemente jednak je nuli.").color(MUTED));
                    for r in analysis::kcl(&self.an_comps, out, &g) {
                        ui.add_space(6.0);
                        ui.label(egui::RichText::new(format!("{}  =  {}", r.name, sim::fmt_si(r.v, "V"))).strong());
                        for (lbl, i) in &r.terms {
                            ui.label(egui::RichText::new(format!("    {:<12} {:>12}", lbl, sim::fmt_si(*i, "A"))).monospace());
                        }
                        let (txt, col) = if r.balanced() { ("= 0  ✓", good) } else { ("≠ 0  ✗", bad) };
                        ui.colored_label(col, egui::RichText::new(format!("    Σ I = {}  {}", sim::fmt_si(r.sum, "A"), txt)).monospace());
                    }
                }
                1 => {
                    ui.label(egui::RichText::new("Drugi Kirchhoffov zakon: zbroj padova napona po svakoj zatvorenoj petlji jednak je nuli.").color(MUTED));
                    let loops = analysis::kvl(&self.an_comps, &g, 20);
                    if loops.is_empty() {
                        ui.label("Krug nema zatvorenih petlji.");
                    }
                    for (k, l) in loops.iter().enumerate() {
                        ui.add_space(6.0);
                        ui.label(egui::RichText::new(format!("Petlja {}", k + 1)).strong());
                        for (lbl, d) in &l.parts {
                            ui.label(egui::RichText::new(format!("    {:<26} {:>12}", lbl, sim::fmt_si(*d, "V"))).monospace());
                        }
                        let ok = l.sum.abs() < 1e-9;
                        ui.colored_label(if ok { good } else { bad }, egui::RichText::new(format!("    Σ U = {}  {}", sim::fmt_si(l.sum, "V"), if ok { "= 0  ✓" } else { "≠ 0  ✗" })).monospace());
                    }
                }
                2 => {
                    ui.label(egui::RichText::new("Millmanov teorem: napon čvora s paralelnim granama prema masi.").color(MUTED));
                    ui.label(egui::RichText::new("V = ( Σ E/R  −  Σ I ) / ( Σ 1/R )").monospace());
                    let nodes: Vec<usize> = (1..g.names.len()).collect();
                    if nodes.is_empty() {
                        ui.label("Nema čvorova.");
                        return;
                    }
                    if !nodes.contains(&self.millman_node) {
                        self.millman_node = nodes[0];
                    }
                    egui::ComboBox::from_label("Čvor").selected_text(g.names[self.millman_node].clone()).show_ui(ui, |ui| {
                        for n in &nodes {
                            ui.selectable_value(&mut self.millman_node, *n, g.names[*n].clone());
                        }
                    });
                    match analysis::millman(&self.an_comps, out, &g, self.millman_node) {
                        Ok(m) => {
                            ui.add_space(6.0);
                            for b in &m.branches {
                                ui.label(egui::RichText::new(analysis::fmt_branch(b)).monospace());
                            }
                            ui.add_space(6.0);
                            ui.label(egui::RichText::new(format!("Millman:    V({}) = {}", m.node, sim::fmt_si(m.v_formula, "V"))).monospace());
                            ui.label(egui::RichText::new(format!("Simulator:  V({}) = {}", m.node, sim::fmt_si(m.v_sim, "V"))).monospace());
                            let ok = (m.v_formula - m.v_sim).abs() < 1e-6 + 1e-6 * m.v_sim.abs();
                            ui.colored_label(if ok { good } else { bad }, if ok { "Poklapa se ✓" } else { "Razlika (provjeri jesu li izvori idealni, način Idealno)" });
                            if !m.note.is_empty() {
                                ui.label(egui::RichText::new(&m.note).color(MUTED));
                            }
                        }
                        Err(e) => {
                            ui.add_space(6.0);
                            ui.colored_label(Color32::from_rgb(251, 146, 60), e);
                        }
                    }
                }
                _ => {
                    let el = analysis::elements(&self.an_comps, out);
                    egui::Grid::new("el").striped(true).num_columns(4).show(ui, |ui| {
                        for h in ["Element", "Napon", "Struja", "Snaga"] {
                            ui.label(egui::RichText::new(h).strong());
                        }
                        ui.end_row();
                        for e in &el {
                            ui.label(&e.name);
                            ui.label(egui::RichText::new(sim::fmt_si(e.v, "V")).monospace());
                            ui.label(egui::RichText::new(sim::fmt_si(e.i, "A")).monospace());
                            ui.label(egui::RichText::new(sim::fmt_si(e.p, "W")).monospace());
                            ui.end_row();
                        }
                    });
                    let sum: f64 = el.iter().map(|e| e.p).sum();
                    ui.add_space(6.0);
                    ui.label(egui::RichText::new(format!("Zbroj snaga = {} (snaga izvora jednaka je snazi potrošača)", sim::fmt_si(sum, "W"))).color(MUTED));
                    ui.label(egui::RichText::new("Negativna snaga = element daje energiju (izvor).").size(11.0).color(MUTED));
                }
            });
        });
        if !open {
            self.analysis_open = false;
        }
    }

    fn file_windows(&mut self, ctx: &egui::Context) {
        if self.save_win {
            let mut open = true;
            let mut do_save = false;
            egui::Window::new("Spremi krug").open(&mut open).collapsible(false).show(ctx, |ui| {
                ui.label(egui::RichText::new(format!("Mapa: {}", save_dir().display())).size(11.0).color(MUTED));
                ui.horizontal(|ui| {
                    ui.label("Ime:");
                    ui.text_edit_singleline(&mut self.file_name);
                });
                if !self.files.is_empty() {
                    ui.label(egui::RichText::new("Postojeće datoteke (klik za prepisivanje):").size(11.0).color(MUTED));
                    egui::ScrollArea::vertical().max_height(150.0).show(ui, |ui| {
                        for f in self.files.clone() {
                            if ui.selectable_label(self.file_name == f, &f).clicked() {
                                self.file_name = f;
                            }
                        }
                    });
                }
                if ui.button("Spremi").clicked() {
                    do_save = true;
                }
            });
            if do_save {
                self.save_file();
            }
            if !open {
                self.save_win = false;
            }
        }
        if self.open_win {
            let mut open = true;
            let mut chosen: Option<String> = None;
            egui::Window::new("Otvori krug").open(&mut open).collapsible(false).show(ctx, |ui| {
                ui.label(egui::RichText::new(format!("Mapa: {}", save_dir().display())).size(11.0).color(MUTED));
                if self.files.is_empty() {
                    ui.label("Nema spremljenih krugova.");
                }
                egui::ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
                    for f in &self.files {
                        if ui.button(f).clicked() {
                            chosen = Some(f.clone());
                        }
                    }
                });
            });
            if let Some(f) = chosen {
                self.open_file(&f);
            }
            if !open {
                self.open_win = false;
            }
        }
    }

    fn scope_window(&mut self, ctx: &egui::Context) {
        let Some(id) = self.scope_open else { return };
        let Some(ci) = self.doc.comps.iter().position(|c| c.id == id) else {
            self.scope_open = None;
            return;
        };
        let mut open = true;
        let (mut want_run, mut toggle_hold) = (false, false);
        let name = self.doc.comps[ci].name.clone();
        let ix = {
            let def = &self.lib[self.idx["scope"]];
            let pi = |k: &str| def.params.iter().position(|p| p.key == k).unwrap();
            [pi("tdiv"), pi("adiv"), pi("bdiv"), pi("trig"), pi("coupling"), pi("delay"), pi("apos"), pi("bpos"), pi("trig_src"), pi("trig_edge")]
        };
        let [i_t, i_a, i_b, i_trig, i_c, i_d, i_ap, i_bp, i_src, i_edge] = ix;
        let problems_blocking = !self.problems.is_empty();
        let live = self.running();
        let col_a = Color32::from_rgb(250, 204, 21);
        let col_b = Color32::from_rgb(34, 211, 238);
        egui::Window::new(format!("Osciloskop {name}")).open(&mut open).default_size([940.0, 620.0]).show(ctx, |ui| {
            let params = &mut self.doc.comps[ci].params;
            let sim_data = self.sim_out.as_ref().filter(|o| o.tran).and_then(|o| o.scopes.get(&id).map(|tr| (tr, &o.t)));
            let held = self.scope_hold.as_ref().filter(|h| h.0 == id).map(|h| (&h.1, &h.2));
            let data: Option<(&sim::ScopeTrace, &Vec<f64>)> = held.or(sim_data);
            let pf = |s: &str, d: f64| sim::parse_val(s).unwrap_or(d);
            let tdiv = pf(&params[i_t], 1e-3).max(1e-9);
            let delay = pf(&params[i_d], 0.0).max(0.0);
            let adiv = pf(&params[i_a], 1.0).max(1e-9);
            let bdiv = pf(&params[i_b], 1.0).max(1e-9);
            let trig = pf(&params[i_trig], 0.0);
            let apos = pf(&params[i_ap], 0.0);
            let bpos = pf(&params[i_bp], 0.0);
            let src_b = params[i_src] == "B";
            let rising = params[i_edge] != "Silazni";
            let ac = params[i_c] == "AC";

            ui.horizontal_top(|ui| {
                // ================= zaslon =================
                ui.vertical(|ui| {
                    let w = (ui.available_width() - 300.0).clamp(420.0, 700.0);
                    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, w * 0.8), Sense::click_and_drag());
                    let p = ui.painter_at(rect);
                    p.rect_filled(rect, 10.0, Color32::from_rgb(4, 14, 10));
                    let (g1, g2) = (Color32::from_rgb(20, 46, 34), Color32::from_rgb(42, 88, 64));
                    for i in 0..=10 {
                        let x = rect.min.x + rect.width() * i as f32 / 10.0;
                        p.line_segment([Pos2::new(x, rect.min.y), Pos2::new(x, rect.max.y)], Stroke::new(1.0, if i % 5 == 0 { g2 } else { g1 }));
                    }
                    for j in 0..=8 {
                        let y = rect.min.y + rect.height() * j as f32 / 8.0;
                        p.line_segment([Pos2::new(rect.min.x, y), Pos2::new(rect.max.x, y)], Stroke::new(1.0, if j % 4 == 0 { g2 } else { g1 }));
                    }
                    let (cx, cy) = (rect.center().x, rect.center().y);
                    for k in 0..50 {
                        let x = rect.min.x + rect.width() * k as f32 / 50.0;
                        p.line_segment([Pos2::new(x, cy - 3.0), Pos2::new(x, cy + 3.0)], Stroke::new(1.0, g2));
                    }
                    for k in 0..40 {
                        let y = rect.min.y + rect.height() * k as f32 / 40.0;
                        p.line_segment([Pos2::new(cx - 3.0, y), Pos2::new(cx + 3.0, y)], Stroke::new(1.0, g2));
                    }
                    let ppd = rect.height() / 8.0;
                    let mut stat_cards: Vec<(Color32, &str, Option<scope::Stats>)> = vec![];
                    let mut cursor_info: Vec<String> = vec![];
                    if let Some((tr, t)) = data {
                        let trig_data = if src_b { &tr.b } else { &tr.a };
                        let win = scope::window(t, trig_data, trig, rising, delay, tdiv);
                        let t_left = win.t_left;
                        let triggered = win.triggered;
                        let t_right = t_left + 10.0 * tdiv;
                        let chans = [(&tr.a, tr.a_on && self.scope_show[0], adiv, apos, col_a, "A"), (&tr.b, tr.b_on && self.scope_show[1], bdiv, bpos, col_b, "B")];
                        let mut means = [0.0f64; 2];
                        for (k, (v, on, vdiv, pos, col, label)) in chans.iter().enumerate() {
                            if !*on {
                                continue;
                            }
                            let st = scope::stats(t, v, t_left, t_right);
                            if ac {
                                means[k] = st.as_ref().map(|x| x.vavg).unwrap_or(0.0);
                            }
                            let i0 = t.partition_point(|x| *x < t_left).saturating_sub(1);
                            let mut pts: Vec<Pos2> = Vec::with_capacity(t.len() - i0);
                            for j in i0..t.len() {
                                if t[j] > t_right + tdiv * 0.01 {
                                    break;
                                }
                                let x = rect.min.x + rect.width() * ((t[j] - t_left) / (10.0 * tdiv)) as f32;
                                let y = cy - (((v[j] - means[k]) / vdiv) as f32 + *pos as f32) * ppd;
                                pts.push(Pos2::new(x, y));
                            }
                            if pts.len() > 1 {
                                p.add(egui::Shape::line(pts.clone(), Stroke::new(5.5, col.gamma_multiply(0.13))));
                                p.add(egui::Shape::line(pts, Stroke::new(1.8, *col)));
                            }
                            stat_cards.push((*col, label, st));
                        }
                        // oznake nule kanala
                        for (v_on, pos, col, label) in [(chans[0].1, apos, col_a, "A"), (chans[1].1, bpos, col_b, "B")] {
                            if v_on {
                                let y = cy - pos as f32 * ppd;
                                p.add(egui::Shape::convex_polygon(vec![Pos2::new(rect.min.x, y - 7.0), Pos2::new(rect.min.x + 12.0, y), Pos2::new(rect.min.x, y + 7.0)], col, Stroke::NONE));
                                p.text(Pos2::new(rect.min.x + 4.0, y), Align2::CENTER_CENTER, label, bold(9.0), Color32::from_rgb(4, 14, 10));
                            }
                        }
                        // oznaka razine okidanja
                        let (sd, sp, sc) = if src_b { (bdiv, bpos, col_b) } else { (adiv, apos, col_a) };
                        let ty = cy - (((trig - if src_b { means[1] } else { means[0] }) / sd) as f32 + sp as f32) * ppd;
                        p.add(egui::Shape::convex_polygon(vec![Pos2::new(rect.max.x, ty - 7.0), Pos2::new(rect.max.x - 12.0, ty), Pos2::new(rect.max.x, ty + 7.0)], sc, Stroke::NONE));
                        p.text(Pos2::new(rect.max.x - 4.0, ty), Align2::CENTER_CENTER, "T", bold(9.0), Color32::from_rgb(4, 14, 10));
                        // okidna točka na vremenskoj osi
                        let tx = rect.min.x + rect.width() * 0.1;
                        p.add(egui::Shape::convex_polygon(vec![Pos2::new(tx - 5.0, rect.min.y), Pos2::new(tx + 5.0, rect.min.y), Pos2::new(tx, rect.min.y + 8.0)], Color32::from_white_alpha(150), Stroke::NONE));

                        // kursori
                        if self.scope_cursors {
                            if resp.drag_started() || resp.clicked() {
                                if let Some(pt) = resp.interact_pointer_pos() {
                                    let d = (pt.x - rect.min.x) / rect.width() * 10.0;
                                    self.scope_cur_sel = if (d - self.scope_cur[0]).abs() <= (d - self.scope_cur[1]).abs() { 0 } else { 1 };
                                }
                            }
                            if resp.dragged() || resp.clicked() {
                                if let Some(pt) = resp.interact_pointer_pos() {
                                    self.scope_cur[self.scope_cur_sel] = ((pt.x - rect.min.x) / rect.width() * 10.0).clamp(0.0, 10.0);
                                }
                            }
                            for k in 0..2 {
                                let x = rect.min.x + rect.width() * self.scope_cur[k] / 10.0;
                                p.extend(egui::Shape::dashed_line(&[Pos2::new(x, rect.min.y), Pos2::new(x, rect.max.y)], Stroke::new(1.2, Color32::from_white_alpha(170)), 5.0, 4.0));
                                p.text(Pos2::new(x + 8.0, rect.min.y + 12.0), Align2::LEFT_CENTER, format!("{}", k + 1), bold(11.0), Color32::WHITE);
                            }
                            let ts = [t_left + self.scope_cur[0] as f64 * tdiv, t_left + self.scope_cur[1] as f64 * tdiv];
                            let dt = ts[1] - ts[0];
                            cursor_info.push(format!("Δt = {}   1/Δt = {}", sim::fmt_si(dt, "s"), if dt.abs() > 1e-15 { sim::fmt_si(1.0 / dt.abs(), "Hz") } else { "—".into() }));
                            for (v, on, label) in [(&tr.a, tr.a_on && self.scope_show[0], "A"), (&tr.b, tr.b_on && self.scope_show[1], "B")] {
                                if on {
                                    let (v1, v2) = (scope::value_at(t, v, ts[0]), scope::value_at(t, v, ts[1]));
                                    cursor_info.push(format!("{label}:  U1 = {}   U2 = {}   ΔU = {}", sim::fmt_si(v1, "V"), sim::fmt_si(v2, "V"), sim::fmt_si(v2 - v1, "V")));
                                }
                            }
                        }
                        if !tr.a_on && !tr.b_on {
                            p.text(rect.center(), Align2::CENTER_CENTER, "Spoji kanal A ili B (i GND osciloskopa) na krug", FontId::proportional(14.0), MUTED);
                        }
                        // natpisi na zaslonu
                        let info = format!("A {}/pod   B {}/pod   {}/pod", sim::fmt_si(adiv, "V"), sim::fmt_si(bdiv, "V"), sim::fmt_si(tdiv, "s"));
                        p.text(rect.left_bottom() + Vec2::new(10.0, -12.0), Align2::LEFT_CENTER, info, FontId::monospace(11.5), Color32::from_rgb(110, 200, 150));
                        let (txt, col) = if triggered { (format!("Okinuto · {} · {}", if src_b { "B" } else { "A" }, if rising { "uzlazni" } else { "silazni" }), GOOD) } else { ("Bez okidanja (slobodan rad)".to_string(), WARN) };
                        p.text(rect.right_top() + Vec2::new(-12.0, 14.0), Align2::RIGHT_CENTER, txt, FontId::proportional(12.0), col);
                        if held.is_some() {
                            p.text(rect.left_top() + Vec2::new(12.0, 14.0), Align2::LEFT_CENTER, "ZAMRZNUTO", bold(12.0), WARN);
                        }
                    } else {
                        let msg = if problems_blocking {
                            "Najprije spoji uzemljenje (vidi upozorenje na ploči)"
                        } else if live {
                            "Računam…"
                        } else {
                            "Osciloskop prikazuje valni oblik tijekom vremena"
                        };
                        p.text(rect.center() + Vec2::new(0.0, -18.0), Align2::CENTER_CENTER, msg, FontId::proportional(14.0), MUTED);
                        if !problems_blocking && !live {
                            let br = Rect::from_center_size(rect.center() + Vec2::new(0.0, 22.0), Vec2::new(190.0, 32.0));
                            let r = ui.interact(br, ui.scope_id().with("scope_run"), Sense::click());
                            p.rect_filled(br, 16.0, if r.hovered() { lerp_c(ACCENT) } else { ACCENT });
                            p.text(br.center(), Align2::CENTER_CENTER, "Pokreni simulaciju", bold(13.0), BG);
                            if r.clicked() {
                                want_run = true;
                            }
                        }
                    }
                    ui.add_space(8.0);
                    ui.horizontal_wrapped(|ui| {
                        for (col, label, st) in &stat_cards {
                            if let Some(st) = st {
                                chip(ui, &format!("{label}  Vpp {}", sim::fmt_si(st.vpp, "V")), *col);
                                chip(ui, &format!("Vmax {}", sim::fmt_si(st.vmax, "V")), *col);
                                chip(ui, &format!("Vmin {}", sim::fmt_si(st.vmin, "V")), *col);
                                chip(ui, &format!("Vsr {}", sim::fmt_si(st.vavg, "V")), *col);
                                chip(ui, &format!("Vrms {}", sim::fmt_si(st.vrms, "V")), *col);
                                if let Some(f) = st.freq {
                                    chip(ui, &format!("f {}   T {}", sim::fmt_si(f, "Hz"), sim::fmt_si(1.0 / f, "s")), *col);
                                }
                                ui.end_row();
                            }
                        }
                    });
                    for l in &cursor_info {
                        ui.label(egui::RichText::new(l).monospace().size(12.0));
                    }
                });

                ui.add_space(8.0);
                // ================= kontrole =================
                ui.vertical(|ui| {
                    ui.set_width(270.0);
                    ui.horizontal(|ui| {
                        if accent_button(ui, Icon::None, "Auto", false).on_hover_text("Namjesti skale, položaj i okidanje prema signalu").clicked() {
                            if let Some((tr, t)) = data {
                                let n = t.len();
                                let from = n / 2;
                                if tr.a_on {
                                    let (d, ps) = scope::autoscale(&tr.a[from..]);
                                    params[i_a] = scope::spice_str(d);
                                    params[i_ap] = scope::spice_str(ps);
                                }
                                if tr.b_on {
                                    let (d, ps) = scope::autoscale(&tr.b[from..]);
                                    params[i_b] = scope::spice_str(d);
                                    params[i_bp] = scope::spice_str(ps);
                                }
                                let srcv = if src_b { &tr.b } else { &tr.a };
                                if let Some(st) = scope::stats(t, srcv, t[from], t[n - 1]) {
                                    if let Some(f) = st.freq {
                                        params[i_t] = scope::spice_str(scope::auto_tdiv(f));
                                    }
                                    params[i_trig] = scope::spice_str(0.5 * (st.vmax + st.vmin));
                                }
                            }
                        }
                        if pill(ui, if held.is_some() { "Nastavi" } else { "Zamrzni" }, held.is_some()).clicked() {
                            toggle_hold = true;
                        }
                        if pill(ui, "Kursori", self.scope_cursors).clicked() {
                            self.scope_cursors = !self.scope_cursors;
                        }
                    });
                    ui.add_space(6.0);
                    theme::card(ui, |ui| {
                        ui.label(egui::RichText::new("Horizontalno").font(bold(13.0)));
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new("Vrijeme/pod.").size(12.0).color(MUTED));
                            if pill(ui, "‹", false).clicked() {
                                params[i_t] = scope::spice_str(scope::step_nice(tdiv, false));
                            }
                            ui.label(egui::RichText::new(sim::fmt_si(tdiv, "s")).monospace());
                            if pill(ui, "›", false).clicked() {
                                params[i_t] = scope::spice_str(scope::step_nice(tdiv, true));
                            }
                        });
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new("Odgoda").size(12.0).color(MUTED));
                            ui.add(egui::TextEdit::singleline(&mut params[i_d]).desired_width(70.0).font(FontId::monospace(12.5)));
                            ui.label(egui::RichText::new("s").color(MUTED));
                        });
                    });
                    ui.add_space(6.0);
                    for (k, (label, col, i_div, i_pos, div, pos)) in [("Kanal A", col_a, i_a, i_ap, adiv, apos), ("Kanal B", col_b, i_b, i_bp, bdiv, bpos)].into_iter().enumerate() {
                        theme::card(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.checkbox(&mut self.scope_show[k], "");
                                ui.label(egui::RichText::new(label).font(bold(13.0)).color(col));
                            });
                            ui.horizontal(|ui| {
                                ui.label(egui::RichText::new("V/pod.").size(12.0).color(MUTED));
                                if pill(ui, "‹", false).clicked() {
                                    params[i_div] = scope::spice_str(scope::step_nice(div, false));
                                }
                                ui.label(egui::RichText::new(sim::fmt_si(div, "V")).monospace());
                                if pill(ui, "›", false).clicked() {
                                    params[i_div] = scope::spice_str(scope::step_nice(div, true));
                                }
                            });
                            ui.horizontal(|ui| {
                                ui.label(egui::RichText::new("Položaj").size(12.0).color(MUTED));
                                let mut v = pos as f32;
                                if ui.add(egui::DragValue::new(&mut v).speed(0.05).suffix(" pod.")).changed() {
                                    params[i_pos] = scope::spice_str(v as f64);
                                }
                            });
                        });
                        ui.add_space(6.0);
                    }
                    theme::card(ui, |ui| {
                        ui.label(egui::RichText::new("Okidanje").font(bold(13.0)));
                        let mut sb = src_b;
                        if segmented(ui, "A", "B", &mut sb) {
                            params[i_src] = if sb { "B".into() } else { "A".into() };
                        }
                        let mut falling = !rising;
                        if segmented(ui, "↑ Uzlazni", "↓ Silazni", &mut falling) {
                            params[i_edge] = if falling { "Silazni".into() } else { "Uzlazni".into() };
                        }
                        let span = 4.0 * if src_b { bdiv } else { adiv };
                        let mut lv = trig.clamp(-span, span);
                        if ui.add(egui::Slider::new(&mut lv, -span..=span).text("V").show_value(true)).changed() {
                            params[i_trig] = scope::spice_str(lv);
                        }
                        ui.add_space(2.0);
                        let mut acb = ac;
                        if segmented(ui, "DC", "AC", &mut acb) {
                            params[i_c] = if acb { "AC".into() } else { "DC".into() };
                        }
                    });
                });
            });
        });
        if toggle_hold {
            if self.scope_hold.is_some() {
                self.scope_hold = None;
            } else if let Some(o) = &self.sim_out {
                if let (true, Some(tr)) = (o.tran, o.scopes.get(&id)) {
                    self.scope_hold = Some((id, tr.clone(), o.t.clone()));
                }
            }
        }
        if want_run {
            self.start();
        }
        if !open {
            self.scope_open = None;
        }
    }

    fn menus(&mut self, ui: &mut egui::Ui) {
        egui::MenuBar::new().ui(ui, |ui| {
            ui.menu_button("Datoteka", |ui| {
                if ui.button("Novi krug        Ctrl+N").clicked() {
                    self.new_doc();
                    ui.close();
                }
                if ui.button("Spremi…           Ctrl+S").clicked() {
                    self.save_win = true;
                    self.files = list_saves();
                    ui.close();
                }
                if ui.button("Otvori…           Ctrl+O").clicked() {
                    self.open_win = true;
                    self.files = list_saves();
                    ui.close();
                }
            });
            ui.menu_button("Prikaz", |ui| {
                ui.checkbox(&mut self.show_flow, "Tok struje (animacija)");
                ui.checkbox(&mut self.show_nodes, "Naponi čvorova");
                ui.separator();
                ui.label(egui::RichText::new("Stil žica").color(MUTED).size(12.0));
                ui.radio_value(&mut self.wire_modern, false, "Multisim (crvene, oštri kutovi)");
                ui.radio_value(&mut self.wire_modern, true, "Moderno (zaobljene)");
                ui.add_enabled(self.wire_modern, egui::Checkbox::new(&mut self.show_heat, "Boje žica prema naponu"));
                ui.separator();
                if ui.button("Središte pogleda").clicked() {
                    self.doc.origin = [500.0, 300.0];
                    self.doc.zoom = 1.0;
                    ui.close();
                }
                ui.checkbox(&mut self.show_minimap, "Minimapa");
                ui.separator();
                ui.label(egui::RichText::new("Smjer struje").color(MUTED).size(12.0));
                ui.radio_value(&mut self.electron, false, "Konvencionalni (+ → −)");
                ui.radio_value(&mut self.electron, true, "Elektronski (− → +)");
                ui.separator();
                ui.label(egui::RichText::new("Standard simbola").color(MUTED).size(12.0));
                ui.radio_value(&mut self.ansi, false, "IEC (pravokutnik)");
                ui.radio_value(&mut self.ansi, true, "ANSI (cik-cak)");
            });
            ui.menu_button("Analiza", |ui| {
                if ui.button("Kirchhoff i Millman…").clicked() {
                    self.analysis_open = true;
                    ui.close();
                }
            });
            ui.menu_button("Postavke", |ui| {
                ui.label(egui::RichText::new("Animacija struje").color(MUTED).size(12.0));
                ui.radio_value(&mut self.anim_fps, 2, "Visoka (30 FPS)");
                ui.radio_value(&mut self.anim_fps, 1, "Štedljiva (15 FPS, manje opterećenje)");
                ui.radio_value(&mut self.anim_fps, 0, "Statična (bez animacije)");
                ui.separator();
                ui.label(egui::RichText::new("Automatsko brisanje kruga").color(MUTED).size(12.0));
                ui.label(egui::RichText::new("Briše se pri pokretanju programa ako je\nbio zatvoren dulje od odabranog vremena.").size(11.0).color(MUTED));
                for (m, t) in [(0u32, "Isključeno"), (5, "5 minuta"), (30, "30 minuta"), (60, "1 sat"), (1440, "1 dan")] {
                    ui.radio_value(&mut self.doc.autowipe_min, m, t);
                }
            });
        });
    }

    // ---------- gornja traka ----------
    fn top_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_centered(|ui| {
            ui.add_space(10.0);
            let s = self.logo.size_vec2();
            ui.add(egui::Image::new(&self.logo).fit_to_exact_size(Vec2::new(26.0 * s.x / s.y, 26.0)));
            let s = self.wordmark.size_vec2();
            ui.add(egui::Image::new(&self.wordmark).fit_to_exact_size(Vec2::new(14.0 * s.x / s.y, 14.0)));
            ui.add_space(14.0);
            self.menus(ui);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(8.0);
                if pill(ui, "+", false).clicked() {
                    self.doc.zoom = (self.doc.zoom * 1.2).min(4.0);
                }
                ui.label(egui::RichText::new(format!("{:.0}%", self.doc.zoom * 100.0)).monospace().color(MUTED));
                if pill(ui, "−", false).clicked() {
                    self.doc.zoom = (self.doc.zoom / 1.2).max(0.2);
                }
                ui.add_space(14.0);
                // upravljanje simulacijom (zdesna ulijevo: brzina, sat, stop, pokreni)
                if self.running() && !self.doc.ideal {
                    egui::ComboBox::from_id_salt("speed")
                        .width(60.0)
                        .selected_text(["1×", "10×", "100×", "1000×"][self.speed_idx.min(3)])
                        .show_ui(ui, |ui| {
                            for (i, t) in ["1× (stvarno vrijeme)", "10×", "100×", "1000×"].iter().enumerate() {
                                ui.selectable_value(&mut self.speed_idx, i, *t);
                            }
                        })
                        .response
                        .on_hover_text("Brzina simulacije u odnosu na stvarno vrijeme");
                    chip(ui, &format!("t = {}", thermal::fmt_clock(self.sim_clock)), ACCENT);
                }
                if self.running() && accent_button(ui, Icon::Stop, "Stop", true).clicked() {
                    self.stop();
                }
                match self.run_state {
                    RunState::Stopped if !self.problems.is_empty() => {
                        if locked_button(ui, "Pokreni").on_hover_text("Simulacija je zaključana dok se problem sa shemom ne riješi").clicked() {
                            self.alert_active = true;
                            self.alert_win = true;
                        }
                    }
                    RunState::Stopped => {
                        if accent_button(ui, Icon::Play, "Pokreni", false).clicked() {
                            self.start();
                        }
                    }
                    RunState::Running => {
                        if accent_button(ui, Icon::Pause, "Pauza", false).clicked() {
                            self.toggle_pause();
                        }
                    }
                    RunState::Paused => {
                        if accent_button(ui, Icon::Play, "Nastavi", false).clicked() {
                            self.toggle_pause();
                        }
                    }
                }
                ui.add_space(14.0);
                self.temp_widget(ui);
                let mut real = !self.doc.ideal;
                if segmented(ui, "Idealno", "Stvarno", &mut real) {
                    self.doc.ideal = !real;
                }
            });
        });
    }

    fn temp_widget(&mut self, ui: &mut egui::Ui) {
        let ideal = self.doc.ideal;
        let t = if ideal { 27.0 } else { self.doc.temp };
        let level = ((t + 55.0) / 205.0).clamp(0.0, 1.0);
        let col = if ideal { MUTED } else { heat(level) };
        let txt = format!("{:.0} °C", t);
        let g = ui.painter().layout_no_wrap(txt.clone(), bold(13.0), TEXT);
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(g.size().x + 56.0, 30.0), Sense::click());
        let fill = if self.temp_open || resp.hovered() { PANEL3 } else { PANEL2 };
        ui.painter().rect(rect, 15.0, fill, Stroke::new(1.0, if self.temp_open { col } else { LINE }), egui::StrokeKind::Inside);
        thermometer(ui.painter(), Pos2::new(rect.min.x + 19.0, rect.center().y), level, col);
        ui.painter().text(Pos2::new(rect.min.x + 35.0, rect.center().y), Align2::LEFT_CENTER, txt, bold(13.0), if ideal { MUTED } else { TEXT });
        let hint = if ideal { "Temperatura okoline (u načinu Idealno se ne koristi)" } else { "Temperatura okoline: klikni za promjenu" };
        if resp.on_hover_text(hint).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            self.temp_open = !self.temp_open;
        }
        self.temp_anchor = rect;
    }

    fn temp_popup(&mut self, ctx: &egui::Context) {
        if !self.temp_open {
            return;
        }
        let pos = self.temp_anchor.left_bottom() + Vec2::new(-40.0, 8.0);
        let ideal = self.doc.ideal;
        let out = egui::Area::new(egui::Id::unique("temp_popup")).order(egui::Order::Foreground).fixed_pos(pos).show(ctx, |ui| {
            egui::Frame::new()
                .fill(PANEL)
                .stroke(Stroke::new(1.0, LINE))
                .corner_radius(egui::CornerRadius::same(14))
                .shadow(egui::Shadow { offset: [0, 10], blur: 28, spread: 0, color: Color32::from_black_alpha(150) })
                .inner_margin(egui::Margin::same(16))
                .show(ui, |ui| {
                    ui.set_width(300.0);
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new("Temperatura okoline").font(bold(15.0)));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ideal {
                                chip(ui, "Idealno", MUTED);
                            } else {
                                chip(ui, "Stvarno", WARN);
                            }
                        });
                    });
                    ui.add_space(6.0);
                    if ideal {
                        ui.label(egui::RichText::new("U načinu Idealno komponente se računaju na 27 °C i temperatura se ne koristi.").size(12.0).color(MUTED));
                        ui.add_space(4.0);
                        if accent_button(ui, Icon::None, "Prebaci na Stvarno", false).clicked() {
                            self.doc.ideal = false;
                        }
                        ui.add_space(8.0);
                    }
                    ui.add_enabled_ui(!ideal, |ui| {
                        let t = self.doc.temp;
                        let level = ((t + 55.0) / 205.0).clamp(0.0, 1.0);
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new(format!("{:.0} °C", t)).font(bold(30.0)).color(heat(level)));
                            ui.add_space(4.0);
                            ui.label(egui::RichText::new(format!("{:.0} K", t + 273.15)).monospace().color(MUTED));
                        });
                        ui.add_space(6.0);
                        let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 34.0), Sense::click_and_drag());
                        let bar = Rect::from_center_size(rect.center(), Vec2::new(rect.width() - 12.0, 8.0));
                        heat_bar(ui.painter(), bar);
                        ui.painter().rect_stroke(bar.expand(1.0), 4.0, Stroke::new(1.0, LINE), egui::StrokeKind::Outside);
                        let kx = bar.min.x + bar.width() * level;
                        ui.painter().circle(Pos2::new(kx, rect.center().y), 9.0, heat(level), Stroke::new(3.0, PANEL));
                        if resp.dragged() || resp.clicked() {
                            if let Some(p) = resp.interact_pointer_pos() {
                                let f = ((p.x - bar.min.x) / bar.width()).clamp(0.0, 1.0);
                                self.doc.temp = (-55.0 + f * 205.0).round();
                            }
                        }
                        ui.horizontal(|ui| {
                            for (i, l) in ["−55", "0", "50", "100", "150"].iter().enumerate() {
                                let _ = i;
                                ui.label(egui::RichText::new(*l).size(10.5).color(MUTED));
                                ui.add_space(ui.available_width() / (5 - i).max(1) as f32 - 18.0);
                            }
                        });
                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            for v in [-40.0f32, 0.0, 27.0, 85.0, 125.0] {
                                if pill(ui, &format!("{v:.0}"), (self.doc.temp - v).abs() < 0.5).clicked() {
                                    self.doc.temp = v;
                                }
                            }
                        });
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new("Točna vrijednost").size(12.0).color(MUTED));
                            ui.add(egui::DragValue::new(&mut self.doc.temp).range(-55.0..=150.0).suffix(" °C").speed(0.5));
                        });
                    });
                    ui.add_space(8.0);
                    ui.label(egui::RichText::new("Utječe na: otpor (ppm/°C), napon diode, pojačanje tranzistora, pragove MOSFET-a.").size(11.0).color(MUTED));
                });
        });
        let area_rect = out.response.rect;
        if ctx.input(|i| i.pointer.any_pressed()) {
            if let Some(p) = ctx.input(|i| i.pointer.interact_pos()) {
                if !area_rect.contains(p) && !self.temp_anchor.contains(p) {
                    self.temp_open = false;
                }
            }
        }
    }

    fn alert_window(&mut self, ctx: &egui::Context) {
        if !self.alert_win {
            return;
        }
        if self.problems.is_empty() {
            self.alert_win = false;
            return;
        }
        let mut open = true;
        let mut close = false;
        egui::Window::new("Simulacija nije moguća")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.set_width(380.0);
                for p in &self.problems {
                    ui.label(egui::RichText::new(&p.title).font(bold(15.0)).color(BAD));
                    ui.label(egui::RichText::new(&p.msg).color(TEXT));
                    ui.add_space(8.0);
                }
                ui.label(egui::RichText::new("Svaki krug mora biti spojen na uzemljenje žicom u shemi. Samo postavljanje GND-a na ploču nije dovoljno.").size(12.0).color(MUTED));
                ui.add_space(8.0);
                if accent_button(ui, Icon::None, "U redu", false).clicked() {
                    close = true;
                }
            });
        if !open || close {
            self.alert_win = false;
        }
    }

    // ---------- lijeva traka kategorija ----------
    fn rail(&mut self, ui: &mut egui::Ui) {
        ui.add_space(4.0);
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            for cat in CATEGORIES {
                let Some(fi) = self.lib.iter().position(|d| d.cat == *cat) else { continue };
                let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 68.0), Sense::click());
                let active = self.open_cat == Some(*cat);
                let col = cat_color(cat);
                if active {
                    ui.painter().rect_filled(rect.shrink2(Vec2::new(7.0, 2.0)), 10.0, col.gamma_multiply(0.12));
                    ui.painter().rect_filled(Rect::from_min_size(rect.min + Vec2::new(0.0, 16.0), Vec2::new(3.0, 36.0)), 2.0, col);
                } else if resp.hovered() {
                    ui.painter().rect_filled(rect.shrink2(Vec2::new(7.0, 2.0)), 10.0, PANEL2);
                }
                draw_def(ui.painter(), self.shapes_of(fi), Pos2::new(rect.center().x, rect.min.y + 27.0), 0.42, 0, if active { col } else { col.gamma_multiply(0.8) }, 1.7);
                ui.painter().text(
                    Pos2::new(rect.center().x, rect.max.y - 13.0),
                    Align2::CENTER_CENTER, cat, FontId::proportional(10.5),
                    if active { TEXT } else { MUTED },
                );
                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    self.open_cat = if active { None } else { Some(*cat) };
                }
            }
        });
    }

    // ---------- prozor odabrane kategorije ----------
    fn flyout(&mut self, ctx: &egui::Context, avail: egui::Rect) {
        let t = ctx.animate_bool_with_time(egui::Id::unique("flyout_anim"), self.open_cat.is_some(), 0.14);
        let Some(cat) = self.open_cat else { return };
        let mut chosen: Option<usize> = None;
        let mut close = false;
        let col = cat_color(cat);
        egui::Area::new(egui::Id::unique("flyout"))
            .order(egui::Order::Foreground)
            .fixed_pos(avail.min + Vec2::new(-(1.0 - t) * 26.0, 0.0))
            .show(ctx, |ui| {
                ui.set_opacity(t);
                egui::Frame::new()
                    .fill(PANEL)
                    .stroke(Stroke::new(1.0, LINE))
                    .shadow(egui::Shadow { offset: [8, 0], blur: 24, spread: 0, color: Color32::from_black_alpha(120) })
                    .inner_margin(egui::Margin::same(12))
                    .show(ui, |ui| {
                        ui.set_width(286.0);
                        ui.set_height(avail.height() - 24.0);
                        ui.horizontal(|ui| {
                            status_dot(ui, col);
                            ui.label(egui::RichText::new(cat).font(bold(16.0)));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui.add(egui::Button::new("✕").frame(false)).clicked() {
                                    close = true;
                                }
                                let n = self.lib.iter().filter(|d| d.cat == cat).count();
                                chip(ui, &format!("{n}"), col);
                            });
                        });
                        ui.add_space(4.0);
                        let te = ui.add(
                            egui::TextEdit::singleline(&mut self.search)
                                .hint_text("Traži u svim komponentama…")
                                .desired_width(f32::INFINITY)
                                .margin(egui::Margin::symmetric(30, 7)),
                        );
                        search_icon(ui.painter(), te.rect.left_center() + Vec2::new(15.0, 0.0), MUTED);
                        ui.add_space(6.0);
                        let q = self.search.trim().to_lowercase();
                        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                            for (i, d) in self.lib.iter().enumerate() {
                                let show = if q.is_empty() { d.cat == cat } else { d.name.to_lowercase().contains(&q) };
                                if !show {
                                    continue;
                                }
                                let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 56.0), Sense::click());
                                let dc = cat_color(d.cat);
                                let sel = self.tool == Some(i);
                                if sel {
                                    ui.painter().rect(rect, 10.0, dc.gamma_multiply(0.10), Stroke::new(1.0, dc.gamma_multiply(0.7)), egui::StrokeKind::Inside);
                                } else if resp.hovered() {
                                    ui.painter().rect(rect, 10.0, PANEL2, Stroke::new(1.0, LINE), egui::StrokeKind::Inside);
                                }
                                let ib = Rect::from_min_size(rect.min + Vec2::new(6.0, 6.0), Vec2::new(66.0, 44.0));
                                ui.painter().rect(ib, 8.0, BG, Stroke::new(1.0, LINE), egui::StrokeKind::Inside);
                                draw_def(ui.painter(), self.shapes_of(i), ib.center(), 0.5, 0, dc, 1.6);
                                ui.painter().text(rect.min + Vec2::new(82.0, 19.0), Align2::LEFT_CENTER, d.name, bold(13.0), TEXT);
                                let mut sub = d.prefix.to_string();
                                if let Some(p) = d.show.and_then(|k| d.params.iter().find(|p| p.key == k)) {
                                    sub = format!("{} · {}{}", d.prefix, p.def, if p.unit.is_empty() || !p.options.is_empty() { String::new() } else { format!(" {}", p.unit) });
                                }
                                ui.painter().text(rect.min + Vec2::new(82.0, 37.0), Align2::LEFT_CENTER, sub, FontId::proportional(11.5), MUTED);
                                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                    chosen = Some(i);
                                }
                            }
                        });
                    });
            });
        if let Some(i) = chosen {
            self.tool = Some(i);
            self.sel = None;
            self.pending = None;
            self.open_cat = None;
            self.search.clear();
        }
        if close {
            self.open_cat = None;
        }
    }

    // ---------- desni panel sa svojstvima ----------
    fn props(&mut self, ui: &mut egui::Ui) {
        let Some(Sel::Comp(id)) = self.sel else { return };
        let Some(ci) = self.doc.comps.iter().position(|c| c.id == id) else { return };
        let mut rotate = false;
        let mut delete = false;
        let mut open_scope = false;
        let frame = self.cur_frame();
        let di = self.idx[self.doc.comps[ci].def.as_str()];
        let shapes: Vec<Prim> = self.shapes_of(di).to_vec();
        // mjerenja na komponenti (samo dvopolne)
        let meas = if self.lib[di].pins.len() == 2 {
            match (self.sim_out.as_ref(), self.pin_net.get(&(id, 0)), self.pin_net.get(&(id, 1))) {
                (Some(o), Some(n0), Some(n1)) => Some((o.net_v[*n0] - o.net_v[*n1], self.pin_cur((id, 0), frame))),
                _ => None,
            }
        } else {
            None
        };
        let amb_t = self.doc.temp as f64;
        let therm = self.thermal_of(&self.doc.comps[ci]).map(|th| {
            let t = self.comp_temp.get(&id).copied().unwrap_or(amb_t);
            let p = self.sim_out.as_ref().and_then(|o| o.power.get(&id).copied()).unwrap_or(0.0);
            (th.tmax, t, p, th.rth * th.cth, self.failed.get(&id).copied(), self.heat_warn.contains(&id))
        });
        {
            let lib = &self.lib;
            let comp = &mut self.doc.comps[ci];
            let d = &lib[di];
            let dc = cat_color(d.cat);
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(Vec2::new(70.0, 48.0), Sense::hover());
                ui.painter().rect(r, 10.0, BG, Stroke::new(1.0, LINE), egui::StrokeKind::Inside);
                draw_def(ui.painter(), &shapes, r.center(), 0.55, comp.rot, dc, 1.7);
                ui.vertical(|ui| {
                    ui.label(egui::RichText::new(d.name).font(bold(14.5)));
                    chip(ui, d.cat, dc);
                });
            });
            ui.add_space(8.0);
            if let Some((v, i)) = meas {
                theme::card(ui, |ui| {
                    ui.label(egui::RichText::new("Mjerenje (DC)").size(11.5).color(MUTED));
                    ui.horizontal_wrapped(|ui| {
                        chip(ui, &format!("U  {}", sim::fmt_si(v, "V")), ACCENT);
                        chip(ui, &format!("I  {}", sim::fmt_si(i, "A")), PIN);
                        chip(ui, &format!("P  {}", sim::fmt_si(v * i, "W")), WARN);
                    });
                });
                ui.add_space(8.0);
            }
            if let Some((tmax, t, p, tau, failed, warn)) = therm {
                if self.run_state != RunState::Stopped && !self.doc.ideal {
                    theme::card(ui, |ui| {
                        ui.label(egui::RichText::new("Toplinsko stanje").size(11.5).color(MUTED));
                        let f = ((t - amb_t) / (tmax - amb_t).max(1.0)).clamp(0.0, 1.0) as f32;
                        ui.horizontal_wrapped(|ui| {
                            chip(ui, &format!("T  {:.1} °C", t), heat(0.62 + 0.38 * f));
                            chip(ui, &format!("P  {}", sim::fmt_si(p.max(0.0), "W")), WARN);
                            chip(ui, &format!("τ  {}", sim::fmt_si(tau, "s")), MUTED);
                        });
                        let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 8.0), Sense::hover());
                        ui.painter().rect_filled(r, 4.0, BG);
                        ui.painter().rect_filled(Rect::from_min_size(r.min, Vec2::new(r.width() * f, r.height())), 4.0, heat(0.62 + 0.38 * f));
                        let msg = match (failed, warn) {
                            (Some(sim::Fail::Open), _) => "KVAR: otvoreni krug".to_string(),
                            (Some(sim::Fail::Short), _) => "KVAR: kratki spoj".to_string(),
                            (None, true) => "Pregrijano (samo upozorenje)".to_string(),
                            _ => format!("Granica {:.0} °C", tmax),
                        };
                        ui.label(egui::RichText::new(msg).size(11.5).color(if failed.is_some() { BAD } else { MUTED }));
                    });
                    ui.add_space(8.0);
                }
            }
            ui.label(egui::RichText::new("Oznaka").size(12.0).color(MUTED));
            ui.add(egui::TextEdit::singleline(&mut comp.name).desired_width(f32::INFINITY));
            ui.add_space(6.0);
            egui::ScrollArea::vertical().auto_shrink([false, false]).max_height((ui.available_height() - 90.0).max(80.0)).show(ui, |ui| {
                egui::Grid::new(("props", id)).num_columns(2).spacing([10.0, 8.0]).show(ui, |ui| {
                    for (i, pd) in d.params.iter().enumerate() {
                        ui.label(egui::RichText::new(pd.label).size(12.0).color(MUTED));
                        ui.horizontal(|ui| {
                            if pd.options.is_empty() {
                                ui.add(egui::TextEdit::singleline(&mut comp.params[i]).desired_width(86.0).font(FontId::monospace(12.5)));
                                if !pd.unit.is_empty() {
                                    ui.label(egui::RichText::new(pd.unit).size(12.0).color(dc));
                                }
                            } else {
                                egui::ComboBox::from_id_salt(("param", id, i)).width(112.0).selected_text(comp.params[i].clone()).show_ui(ui, |ui| {
                                    for o in &pd.options {
                                        ui.selectable_value(&mut comp.params[i], o.to_string(), *o);
                                    }
                                });
                            }
                        });
                        ui.end_row();
                    }
                });
            });
        }
        ui.add_space(8.0);
        if self.doc.comps[ci].def == "scope" && accent_button(ui, Icon::None, "Otvori osciloskop", false).clicked() {
            open_scope = true;
        }
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            if pill(ui, "Rotiraj  R", false).clicked() {
                rotate = true;
            }
            if pill(ui, "Obriši  Del", false).clicked() {
                delete = true;
            }
        });
        if open_scope {
            self.scope_open = Some(id);
        }
        if rotate {
            self.rotate_comp(id);
        }
        if delete {
            self.delete_comp(id);
        }
    }

    // ---------- beskonačna ploča ----------
    fn minimap(&mut self, ui: &mut egui::Ui, painter: &egui::Painter, rect: Rect, mini: Rect) {
        painter.rect(mini, 10.0, Color32::from_rgba_unmultiplied(15, 21, 32, 238), Stroke::new(1.0, LINE), egui::StrokeKind::Inside);
        let zoom = self.doc.zoom;
        let o = Vec2::new(self.doc.origin[0], self.doc.origin[1]);
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for c in &self.doc.comps {
            x0 = x0.min(c.x - 60.0);
            y0 = y0.min(c.y - 60.0);
            x1 = x1.max(c.x + 60.0);
            y1 = y1.max(c.y + 60.0);
        }
        let (vx0, vy0) = (-o.x / zoom, -o.y / zoom);
        let (vx1, vy1) = ((rect.width() - o.x) / zoom, (rect.height() - o.y) / zoom);
        x0 = x0.min(vx0);
        y0 = y0.min(vy0);
        x1 = x1.max(vx1);
        y1 = y1.max(vy1);
        let inner = mini.shrink(8.0);
        let sc = (inner.width() / (x1 - x0)).min(inner.height() / (y1 - y0));
        let off = inner.center() - Vec2::new((x0 + x1) / 2.0, (y0 + y1) / 2.0) * sc;
        let m = |x: f32, y: f32| Pos2::new(x * sc + off.x, y * sc + off.y);
        let clip = painter.with_clip_rect(inner);
        for w in self.doc.wires.iter().take(600) {
            let (a, b) = (self.ep_world(&w.a), self.ep_world(&w.b));
            clip.line_segment([m(a.0, a.1), m(b.0, b.1)], Stroke::new(1.0, WIRE.gamma_multiply(0.5)));
        }
        for c in &self.doc.comps {
            let col = cat_color(self.def_of(c).cat);
            clip.rect_filled(Rect::from_center_size(m(c.x, c.y), Vec2::splat(4.5)), 1.5, col);
        }
        let vr = Rect::from_min_max(m(vx0, vy0), m(vx1, vy1));
        clip.rect_stroke(vr, 2.0, Stroke::new(1.4, ACCENT), egui::StrokeKind::Inside);
        let r = ui.interact(mini, ui.scope_id().with("minimap"), Sense::click_and_drag());
        if r.clicked() || r.dragged() {
            if let Some(p) = r.interact_pointer_pos() {
                let (wx, wy) = ((p.x - off.x) / sc, (p.y - off.y) / sc);
                self.doc.origin = [rect.width() / 2.0 - wx * zoom, rect.height() / 2.0 - wy * zoom];
            }
        }
    }

    fn canvas(&mut self, ui: &mut egui::Ui) {
        let (resp, painter) = ui.allocate_painter(ui.available_size(), Sense::click_and_drag());
        let rect = resp.rect;
        painter.rect_filled(rect, 0.0, BG);
        brand_line(&painter, Rect::from_min_size(rect.min, Vec2::new(rect.width(), 2.0)));

        let mini: Option<Rect> = if self.show_minimap && !self.doc.comps.is_empty() {
            Some(Rect::from_min_size(Pos2::new(rect.max.x - 206.0, rect.max.y - 146.0), Vec2::new(190.0, 130.0)))
        } else {
            None
        };
        let in_mini = |p: Pos2| mini.map_or(false, |m| m.contains(p));

        // zum (kotačić) oko pokazivača
        if resp.hovered() {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll != 0.0 {
                if let Some(m) = resp.hover_pos() {
                    if !in_mini(m) {
                        let o = Vec2::new(self.doc.origin[0], self.doc.origin[1]);
                        let w = (m - rect.min - o) / self.doc.zoom;
                        let k = (self.doc.zoom * (scroll * 0.0015).exp()).clamp(0.2, 4.0);
                        let no = (m - rect.min) - w * k;
                        self.doc.zoom = k;
                        self.doc.origin = [no.x, no.y];
                    }
                }
            }
        }
        if resp.dragged_by(egui::PointerButton::Middle) {
            let d = resp.drag_delta();
            self.doc.origin[0] += d.x;
            self.doc.origin[1] += d.y;
        }

        let zoom = self.doc.zoom;
        let origin = Vec2::new(self.doc.origin[0], self.doc.origin[1]);
        let to_s = |p: P| rect.min + origin + Vec2::new(p.0, p.1) * zoom;
        let to_w = |s: Pos2| {
            let v = (s - rect.min - origin) / zoom;
            (v.x, v.y)
        };

        draw_grid(&painter, rect, origin, zoom);

        let hover = resp.hover_pos().filter(|p| !in_mini(*p));
        let width = (2.0 * zoom).clamp(1.3, 4.0);

        // ---------- što je ispod pokazivača ----------
        let hit_pin = |this: &Self, s: Pos2| -> Option<PinRef> {
            for c in this.doc.comps.iter().rev() {
                let d = this.def_of(c);
                let center = to_s((c.x, c.y));
                for (i, pd) in d.pins.iter().enumerate() {
                    let q = rot((pd.x, pd.y), c.rot);
                    let ps = center + Vec2::new(q.0, q.1) * zoom;
                    if (s - ps).length() < (7.0f32).max(5.0 * zoom) {
                        return Some(PinRef { comp: c.id, pin: i });
                    }
                }
            }
            None
        };
        let hit_comp = |this: &Self, s: Pos2| -> Option<u32> {
            let w = to_w(s);
            for c in this.doc.comps.iter().rev() {
                let d = this.def_of(c);
                let l = rot((w.0 - c.x, w.1 - c.y), -c.rot);
                let (bx0, by0, bx1, by1) = d.bounds();
                if l.0 >= bx0 && l.0 <= bx1 && l.1 >= by0 && l.1 <= by1 {
                    return Some(c.id);
                }
            }
            None
        };
        let hit_wire = |this: &Self, s: Pos2| -> Option<u32> {
            for w in this.doc.wires.iter().rev() {
                let r = this.wire_route(w);
                let sp: Vec<Pos2> = r.pts.iter().map(|q| to_s(*q)).collect();
                if sp.windows(2).any(|ww| dist_to_seg(s, ww[0], ww[1]) < 6.0) {
                    return Some(w.id);
                }
            }
            None
        };
        let hit_wire_mid = |this: &Self, s: Pos2| -> Option<(u32, bool)> {
            for w in this.doc.wires.iter().rev() {
                let r = this.wire_route(w);
                if let Some((i, ax)) = r.mid {
                    let (a, b) = (to_s(r.pts[i]), to_s(r.pts[i + 1]));
                    if dist_to_seg(s, a, b) < 6.0 {
                        return Some((w.id, ax == Axis::V));
                    }
                }
            }
            None
        };
        let hit_junction = |this: &Self, s: Pos2| -> Option<u32> {
            for j in this.doc.junctions.iter().rev() {
                if (s - to_s((j.x, j.y))).length() < (7.0f32).max(5.0 * zoom) {
                    return Some(j.id);
                }
            }
            None
        };
        let idle = self.tool.is_none() && self.drag.is_none();
        let hover_pin = if idle { hover.and_then(|h| hit_pin(self, h)) } else { None };
        let hover_junction = if idle && hover_pin.is_none() { hover.and_then(|h| hit_junction(self, h)) } else { None };
        let hover_comp = if idle && hover_pin.is_none() { hover.and_then(|h| hit_comp(self, h)) } else { None };

        // ---------- struje: okvir i tokovi po žicama ----------
        let frame = self.cur_frame();
        let key = (self.sim_gen, frame);
        let (imax, flows) = if self.show_flow && self.sim_out.is_some() {
            match self.flows_cache.take() {
                Some((k, im, fl)) if k == key => (im, fl),
                _ => self.flows(frame),
            }
        } else {
            (0.0, HashMap::new())
        };
        let thr = (1e-4 * imax).max(1e-9);
        let tnow = if self.anim_fps == 0 { 0.0 } else { self.anim_clock };
        let dot_col = if self.electron { Color32::from_rgb(110, 200, 255) } else { Color32::from_rgb(255, 205, 70) };
        let sgn = if self.electron { -1.0f32 } else { 1.0f32 };
        let mut animating = false;
        let view = rect.expand(60.0);

        // boje žica prema naponu
        let (vmin, vmax) = self
            .sim_out
            .as_ref()
            .map(|o| o.net_v.iter().fold((f64::MAX, f64::MIN), |(a, b), v| (a.min(*v), b.max(*v))))
            .unwrap_or((0.0, 0.0));
        let heat_on = self.wire_modern && self.show_heat && self.sim_out.is_some() && vmax - vmin > 1e-6;

        let mut pin_wires: HashMap<(u32, usize), u32> = HashMap::new();
        let mut jdeg: HashMap<u32, u32> = HashMap::new();
        for w in &self.doc.wires {
            for e in [w.a, w.b] {
                match e {
                    Endpoint::Pin(p) => *pin_wires.entry((p.comp, p.pin)).or_insert(0) += 1,
                    Endpoint::Junction { junction } => *jdeg.entry(junction).or_insert(0) += 1,
                }
            }
        }

        // ---------- žice ----------
        let wire_def = if self.wire_modern { WIRE } else { MS_WIRE };
        let wwidth = if self.wire_modern { width } else { (1.7 * zoom).clamp(1.3, 2.6) };
        let net_col = |this: &Self, e: &Endpoint| -> Color32 {
            if !heat_on {
                return wire_def;
            }
            this.ep_net(e)
                .and_then(|n| this.sim_out.as_ref().and_then(|o| o.net_v.get(n)))
                .map(|v| heat(((*v - vmin) / (vmax - vmin)) as f32))
                .unwrap_or(WIRE)
        };
        for w in &self.doc.wires {
            let route = self.wire_route(w);
            let sp: Vec<Pos2> = route.pts.iter().map(|q| to_s(*q)).collect();
            let bb = sp.iter().fold(Rect::NOTHING, |r, p| r.union(Rect::from_min_max(*p, *p))).expand(20.0);
            if !view.intersects(bb) {
                continue;
            }
            let path = if self.wire_modern { round_poly(&sp, zoom) } else { sp.clone() };
            let on = self.sel == Some(Sel::Wire(w.id));
            let base = net_col(self, &w.a);
            if on {
                painter.add(egui::Shape::line(path.clone(), Stroke::new(wwidth + 6.0, ACCENT.gamma_multiply(0.22))));
            }
            painter.add(egui::Shape::line(path.clone(), Stroke::new(wwidth, if on { ACCENT } else { base })));
            if on && !self.wire_modern {
                for q in &sp {
                    painter.rect_filled(Rect::from_center_size(*q, Vec2::splat(6.0)), 1.0, ACCENT);
                }
            }
            if on {
                if let Some((i, _)) = route.mid {
                    let m = (sp[i] + sp[i + 1].to_vec2()) * 0.5;
                    painter.circle(m, 4.5, BG, Stroke::new(1.6, ACCENT));
                }
            }
            if let Some(f) = flows.get(&w.id) {
                if f.abs() > thr {
                    let mag = (f.abs() / imax).sqrt() as f32;
                    let dir = if *f > 0.0 { 1.0 } else { -1.0 } * sgn;
                    flow_dots(&painter, &path, dir, tnow, dot_col, (1.7 + 1.7 * mag) * zoom.clamp(0.6, 1.4), 15.0 * zoom, 45.0 * zoom);
                    chevron(&painter, &path, dir, dot_col, 5.5 * zoom.clamp(0.7, 1.3));
                    animating = self.anim_fps > 0;
                }
            }
        }

        // spojišta žica
        for j in &self.doc.junctions {
            let p = to_s((j.x, j.y));
            if !view.contains(p) {
                continue;
            }
            let deg = jdeg.get(&j.id).copied().unwrap_or(0);
            let sel = self.sel == Some(Sel::Junction(j.id));
            let hot = hover_junction == Some(j.id) || self.pending == Some(Endpoint::Junction { junction: j.id });
            let col = net_col(self, &Endpoint::Junction { junction: j.id });
            let r = (3.8 * zoom).clamp(2.6, 6.0);
            if deg >= 3 {
                painter.circle(p, r * 1.1, col, Stroke::new(1.5, BG));
            } else if deg == 1 {
                painter.circle(p, r * 0.9, BG, Stroke::new(1.5, PIN));
            } else if hot || sel {
                painter.circle_filled(p, r * 0.8, col);
            }
            if sel {
                painter.circle_stroke(p, r + 4.0, Stroke::new(1.5, ACCENT));
            } else if hot {
                painter.circle_stroke(p, r + 4.5, Stroke::new(1.5, ACCENT.gamma_multiply(0.85)));
            }
        }

        // žica koja se crta
        if let (Some(pe), Some(h)) = (self.pending, hover) {
            let w = to_w(h);
            let target = (snap(w.0), snap(w.1));
            let r = route(self.ep_world(&pe), self.ep_port(&pe), target, None, None);
            let sp: Vec<Pos2> = r.pts.iter().map(|q| to_s(*q)).collect();
            let pv = if self.wire_modern { round_poly(&sp, zoom) } else { sp };
            painter.extend(egui::Shape::dashed_line(&pv, Stroke::new(wwidth, wire_def), 6.0, 4.0));
        }

        // ---------- komponente ----------
        for c in &self.doc.comps {
            let di = self.idx[c.def.as_str()];
            let d = &self.lib[di];
            let center = to_s((c.x, c.y));
            if !rect.expand(110.0 * zoom + 30.0).contains(center) {
                continue;
            }
            let ccol = cat_color(d.cat);
            let sel = self.sel == Some(Sel::Comp(c.id));
            let hov = hover_comp == Some(c.id);
            let shapes = self.shapes_of(di);
            if !self.doc.ideal {
                if let (Some(t), Some(th)) = (self.comp_temp.get(&c.id), self.thermal_of(c)) {
                    let amb = self.doc.temp as f64;
                    let f = ((t - amb) / (th.tmax - amb).max(1.0)).clamp(0.0, 1.0) as f32;
                    if f > 0.02 {
                        draw_def(&painter, shapes, center, zoom, c.rot, heat(0.62 + 0.38 * f).gamma_multiply(0.14 + 0.42 * f), width + 8.0);
                    }
                }
            }
            if self.alert_active && self.problems.iter().any(|p| p.comps.contains(&c.id)) {
                draw_def(&painter, shapes, center, zoom, c.rot, BAD.gamma_multiply(0.45), width + 9.0);
            }
            if sel || hov {
                draw_def(&painter, shapes, center, zoom, c.rot, ccol.gamma_multiply(if sel { 0.30 } else { 0.16 }), width + 7.0);
            }
            draw_def(&painter, shapes, center, zoom, c.rot, ccol, width);

            let (bx0, by0, bx1, by1) = d.bounds();
            let corners = [(bx0, by0), (bx1, by0), (bx1, by1), (bx0, by1)];
            let ymin = corners.iter().map(|q| rot(*q, c.rot).1).fold(f32::MAX, f32::min);
            let ymax = corners.iter().map(|q| rot(*q, c.rot).1).fold(f32::MIN, f32::max);

            if self.show_flow && d.pins.len() == 2 && imax > 0.0 {
                let i0 = self.pin_cur((c.id, 0), frame);
                if i0.abs() > thr {
                    let pp = |k: usize| {
                        let q = rot((d.pins[k].x, d.pins[k].y), c.rot);
                        center + Vec2::new(q.0, q.1) * zoom
                    };
                    let mag = (i0.abs() / imax).sqrt() as f32;
                    let dir = if i0 > 0.0 { 1.0 } else { -1.0 } * sgn;
                    flow_dots(&painter, &[pp(0), pp(1)], dir, tnow, dot_col, (1.7 + 1.7 * mag) * zoom.clamp(0.6, 1.4), 15.0 * zoom, 45.0 * zoom);
                    animating = self.anim_fps > 0;
                }
            }
            if sel {
                let v: Vec<Pos2> = [corners[0], corners[1], corners[2], corners[3], corners[0]]
                    .iter()
                    .map(|q| {
                        let q = rot(*q, c.rot);
                        center + Vec2::new(q.0, q.1) * zoom
                    })
                    .collect();
                painter.extend(egui::Shape::dashed_line(&v, Stroke::new(1.0, ACCENT.gamma_multiply(0.9)), 4.0, 3.0));
                for q in &v[..4] {
                    painter.rect_filled(Rect::from_center_size(*q, Vec2::splat(5.0)), 1.5, ACCENT);
                }
            }
            // pinovi
            if zoom > 0.35 {
                for (pi, pd) in d.pins.iter().enumerate() {
                    let q = rot((pd.x, pd.y), c.rot);
                    let ps = center + Vec2::new(q.0, q.1) * zoom;
                    let n = pin_wires.get(&(c.id, pi)).copied().unwrap_or(0);
                    let hot = hover_pin == Some(PinRef { comp: c.id, pin: pi }) || self.pending == Some(Endpoint::pin(c.id, pi));
                    let r = (3.4 * zoom).clamp(2.3, 5.5);
                    if self.wire_modern {
                        if n == 0 {
                            painter.circle(ps, r, if hot { PIN } else { BG }, Stroke::new(1.5, PIN));
                        } else if n == 1 {
                            painter.circle_filled(ps, r * 0.8, WIRE);
                        } else {
                            painter.circle(ps, r * 1.15, WIRE, Stroke::new(1.5, BG));
                        }
                    } else if n == 0 {
                        painter.rect(Rect::from_center_size(ps, Vec2::splat(r * 1.7)), 1.0, if hot { MS_WIRE } else { BG }, Stroke::new(1.4, MS_WIRE), egui::StrokeKind::Inside);
                    } else if n >= 2 {
                        painter.circle_filled(ps, r, MS_WIRE);
                    }
                    if hot {
                        painter.circle_stroke(ps, r + 4.5, Stroke::new(1.5, ACCENT.gamma_multiply(0.85)));
                        painter.text(ps + Vec2::new(0.0, -16.0), Align2::CENTER_CENTER, pd.name, bold(11.5), PIN);
                    }
                }
            }
            if zoom > 0.45 {
                let (name, val) = self.label_parts(c);
                draw_label2(&painter, center + Vec2::new(0.0, (ymin - 12.0) * zoom), &name, &val, zoom, ccol);
            }
            let mut below = ymax + 16.0;
            if let Some(txt) = self.sim_out.as_ref().and_then(|o| o.readings.get(&c.id)) {
                readout(&painter, center + Vec2::new(0.0, below * zoom), txt, zoom);
                below += 26.0;
            }
            if !self.doc.ideal {
                if let (Some(t), Some(th)) = (self.comp_temp.get(&c.id), self.thermal_of(c)) {
                    let amb = self.doc.temp as f64;
                    if *t - amb >= 0.5 && zoom > 0.45 {
                        let f = ((t - amb) / (th.tmax - amb).max(1.0)).clamp(0.0, 1.0) as f32;
                        temp_label(&painter, center + Vec2::new(0.0, below * zoom), &format!("{:.0} °C", t), heat(0.62 + 0.38 * f));
                    }
                }
            }
            if self.failed.contains_key(&c.id) || self.heat_warn.contains(&c.id) {
                let hot = self.failed.contains_key(&c.id);
                let cc = |q: P| center + Vec2::new(q.0, q.1) * zoom;
                if hot {
                    painter.line_segment([cc((bx0, by0)), cc((bx1, by1))], Stroke::new(2.4, BAD));
                    painter.line_segment([cc((bx0, by1)), cc((bx1, by0))], Stroke::new(2.4, BAD));
                }
                painter.text(center + Vec2::new(0.0, (ymin - 28.0) * zoom), Align2::CENTER_CENTER, if hot { "KVAR" } else { "PREGRIJANO" }, bold(11.5), if hot { BAD } else { WARN });
            }
        }

        // ---------- naponi čvorova ----------
        if self.show_nodes {
            if let Some(o) = &self.sim_out {
                let mut first: HashMap<usize, (u32, usize)> = HashMap::new();
                for (k, net) in &self.pin_net {
                    let e = first.entry(*net).or_insert(*k);
                    if *k < *e {
                        *e = *k;
                    }
                }
                let mut v: Vec<_> = first.into_iter().collect();
                v.sort();
                for (net, k) in v {
                    let name = self.net_names.get(net).cloned().unwrap_or_default();
                    if name.is_empty() || name == "GND" {
                        continue;
                    }
                    if let Some(val) = o.net_v.get(net) {
                        let p = to_s(self.pin_world(PinRef { comp: k.0, pin: k.1 })) + Vec2::new(14.0, -28.0);
                        node_label(&painter, p, &format!("{name}  {}", sim::fmt_si(*val, "V")));
                    }
                }
            }
        }
        if animating && self.run_state == RunState::Running {
            let ms = if self.anim_fps >= 2 { 33 } else { 66 };
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(ms));
        }

        // ---------- duh komponente i oznaka mreže ----------
        if let Some(h) = hover {
            let w = to_w(h);
            let sp = to_s((snap(w.0), snap(w.1)));
            if let Some(t) = self.tool {
                draw_def(&painter, self.shapes_of(t), sp, zoom, 0, ACCENT.gamma_multiply(0.75), width);
            }
            if self.tool.is_some() || self.pending.is_some() {
                painter.circle_stroke(sp, 6.5, Stroke::new(1.3, ACCENT.gamma_multiply(0.7)));
                painter.circle_filled(sp, 1.8, ACCENT);
            }
        }

        // ---------- poruka s uputom ----------
        let hint = if self.tool.is_some() {
            Some("Klikni za postavljanje  ·  desni klik ili Esc prekida")
        } else if self.pending.is_some() {
            Some("Klikni pin ili žicu za spajanje, prazno mjesto za zavoj  ·  Esc prekida")
        } else {
            None
        };
        if let Some(t) = hint {
            let g = painter.layout_no_wrap(t.to_string(), FontId::proportional(12.5), MUTED);
            let r = Rect::from_center_size(Pos2::new(rect.center().x, rect.max.y - 26.0), g.size() + Vec2::new(28.0, 14.0));
            painter.rect(r, 14.0, Color32::from_rgba_unmultiplied(15, 21, 32, 240), Stroke::new(1.0, LINE), egui::StrokeKind::Inside);
            painter.galley(r.min + Vec2::new(14.0, 7.0), g, MUTED);
        }

        // ---------- legenda boja napona ----------
        if heat_on {
            let lr = Rect::from_min_size(Pos2::new(rect.min.x + 16.0, rect.max.y - 54.0), Vec2::new(170.0, 40.0));
            painter.rect(lr, 10.0, Color32::from_rgba_unmultiplied(15, 21, 32, 238), Stroke::new(1.0, LINE), egui::StrokeKind::Inside);
            let bar = Rect::from_min_size(lr.min + Vec2::new(10.0, 9.0), Vec2::new(150.0, 6.0));
            let mut mesh = egui::Mesh::default();
            for k in 0..=24 {
                let t = k as f32 / 24.0;
                let x = bar.min.x + bar.width() * t;
                let c = heat(t);
                mesh.colored_vertex(Pos2::new(x, bar.min.y), c);
                mesh.colored_vertex(Pos2::new(x, bar.max.y), c);
                if k > 0 {
                    let i = (k * 2) as u32;
                    mesh.add_triangle(i - 2, i - 1, i);
                    mesh.add_triangle(i - 1, i + 1, i);
                }
            }
            painter.add(egui::Shape::mesh(mesh));
            painter.text(lr.min + Vec2::new(10.0, 27.0), Align2::LEFT_CENTER, sim::fmt_si(vmin, "V"), FontId::monospace(11.0), MUTED);
            painter.text(lr.max - Vec2::new(10.0, 13.0), Align2::RIGHT_CENTER, sim::fmt_si(vmax, "V"), FontId::monospace(11.0), MUTED);
        }

        // ---------- prazno stanje ----------
        if self.doc.comps.is_empty() && self.tool.is_none() {
            let c = rect.center();
            let card = Rect::from_center_size(c, Vec2::new(440.0, 276.0));
            painter.rect(card, 18.0, Color32::from_rgba_unmultiplied(15, 21, 32, 235), Stroke::new(1.0, LINE), egui::StrokeKind::Inside);
            let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
            let ms = self.logo.size_vec2();
            let logo = Rect::from_center_size(Pos2::new(c.x, card.min.y + 50.0), Vec2::new(140.0, 140.0 * ms.y / ms.x));
            painter.image(self.logo.id(), logo, uv, Color32::WHITE);
            let ws = self.wordmark.size_vec2();
            let word = Rect::from_center_size(Pos2::new(c.x, card.min.y + 102.0), Vec2::new(112.0, 112.0 * ws.y / ws.x));
            painter.image(self.wordmark.id(), word, uv, Color32::WHITE);
            painter.text(Pos2::new(c.x, card.min.y + 124.0), Align2::CENTER_CENTER, "Simulator elektroničkih krugova", FontId::proportional(13.0), MUTED);
            let tips = [
                "Odaberi kategoriju lijevo i klikni na ploču",
                "Klikni dva pina za spajanje žicom; prazno mjesto = zavoj",
                "Dvoklik na žicu: nova žica iz te točke (spojište)",
                "R rotira  ·  Del briše  ·  kotačić zumira",
                "Spoji GND žicom, pa pritisni Pokreni za simulaciju",
            ];
            for (i, t) in tips.iter().enumerate() {
                painter.text(Pos2::new(c.x, card.min.y + 156.0 + i as f32 * 21.0), Align2::CENTER_CENTER, *t, FontId::proportional(12.5), ACCENT.gamma_multiply(0.85));
            }
        }

        // ---------- sonda: napon i struja ----------
        if idle {
            if let (Some(h), Some(o)) = (hover, self.sim_out.as_ref()) {
                let mut tip: Option<String> = None;
                if let Some(pr) = hover_pin {
                    if let Some(net) = self.pin_net.get(&(pr.comp, pr.pin)) {
                        let i = self.pin_cur((pr.comp, pr.pin), frame);
                        let dir = if i.abs() < 1e-12 { "" } else if (i > 0.0) != self.electron { "  → u komponentu" } else { "  ← iz komponente" };
                        tip = Some(format!("{}  ·  I = {}{}", sim::fmt_si(o.net_v[*net], "V"), sim::fmt_si(i.abs(), "A"), dir));
                    }
                } else if let Some(wid) = hit_wire(self, h) {
                    if let Some(w) = self.doc.wires.iter().find(|w| w.id == wid) {
                        if let Some(net) = self.ep_net(&w.a) {
                            let f = flows.get(&wid).copied().unwrap_or(0.0);
                            tip = Some(format!("{}  ·  I = {}", sim::fmt_si(o.net_v[net], "V"), sim::fmt_si(f.abs(), "A")));
                        }
                    }
                } else if let Some(cid) = hover_comp {
                    if let Some(c) = self.doc.comps.iter().find(|c| c.id == cid) {
                        if self.def_of(c).pins.len() == 2 {
                            if let (Some(n0), Some(n1)) = (self.pin_net.get(&(cid, 0)), self.pin_net.get(&(cid, 1))) {
                                let v = o.net_v[*n0] - o.net_v[*n1];
                                let i = self.pin_cur((cid, 0), frame);
                                tip = Some(format!("V = {}  ·  I = {}  ·  P = {}", sim::fmt_si(v, "V"), sim::fmt_si(i, "A"), sim::fmt_si(v * i, "W")));
                            }
                        }
                    }
                }
                if let Some(t) = tip {
                    readout(&painter, h + Vec2::new(70.0, -26.0), &t, 1.0);
                }
            }
        }

        // ---------- upozorenje na ekranu ----------
        if let Some(p0) = self.problems.first().filter(|_| self.alert_active) {
            let w = 480.0f32.min(rect.width() - 40.0);
            let gt = painter.layout_no_wrap(p0.title.clone(), bold(14.0), BAD);
            let gm = painter.layout(p0.msg.clone(), FontId::proportional(12.5), TEXT, w - 76.0, );
            let h = 14.0 + gt.size().y + 4.0 + gm.size().y + 14.0;
            let r = Rect::from_min_size(Pos2::new(rect.center().x - w / 2.0, rect.min.y + 14.0), Vec2::new(w, h));
            painter.rect_filled(r.translate(Vec2::new(0.0, 3.0)).expand(2.0), 14.0, Color32::from_black_alpha(110));
            painter.rect(r, 12.0, Color32::from_rgba_unmultiplied(50, 17, 22, 247), Stroke::new(1.5, BAD), egui::StrokeKind::Inside);
            let c = Pos2::new(r.min.x + 30.0, r.center().y);
            painter.add(egui::Shape::convex_polygon(vec![c + Vec2::new(0.0, -14.0), c + Vec2::new(14.0, 11.0), c + Vec2::new(-14.0, 11.0)], BAD, Stroke::NONE));
            painter.text(c + Vec2::new(0.0, 3.5), Align2::CENTER_CENTER, "!", bold(15.0), BG);
            let (th, mh) = (gt.size().y, gm.size().y);
            painter.galley(Pos2::new(r.min.x + 58.0, r.min.y + 12.0), gt, BAD);
            painter.galley(Pos2::new(r.min.x + 58.0, r.min.y + 12.0 + th + 4.0), gm, TEXT);
            let _ = mh;
            if self.problems.len() > 1 {
                painter.text(Pos2::new(r.max.x - 14.0, r.min.y + 20.0), Align2::RIGHT_CENTER, format!("+{}", self.problems.len() - 1), bold(12.5), BAD);
            }
        }

        // ---------- minimapa ----------
        if let Some(m) = mini {
            self.minimap(ui, &painter, rect, m);
        }

        // ---------- interakcija ----------
        let ptr = resp.interact_pointer_pos().filter(|p| !in_mini(*p));
        let dbl = resp.double_clicked_by(egui::PointerButton::Primary);
        if resp.drag_started() || resp.clicked() {
            self.open_cat = None;
        }
        if resp.secondary_clicked() {
            self.tool = None;
            self.cancel_pending();
        }
        if dbl {
            if let Some(sp) = ptr {
                if let Some(id) = hit_comp(self, sp) {
                    if self.doc.comps.iter().any(|c| c.id == id && c.def == "scope") {
                        self.scope_open = Some(id);
                    }
                } else if self.tool.is_none() && self.pending.is_none() && hit_pin(self, sp).is_none() {
                    // dvoklik na žicu: nova žica iz te točke
                    if let Some(wid) = hit_wire(self, sp) {
                        let w = to_w(sp);
                        if let Some(ep) = self.split_wire(wid, w) {
                            self.wire_click(ep);
                        }
                    }
                }
            }
        }
        if resp.drag_started_by(egui::PointerButton::Primary) {
            if let Some(s) = ptr {
                if self.tool.is_none() {
                    let w = to_w(s);
                    if let Some(jid) = hit_junction(self, s) {
                        let j = self.doc.junctions.iter().find(|j| j.id == jid).unwrap();
                        self.drag = Some(Drag::Junction { id: jid, off: Vec2::new(j.x - w.0, j.y - w.1) });
                        self.sel = Some(Sel::Junction(jid));
                    } else if let Some(id) = hit_comp(self, s) {
                        let c = self.doc.comps.iter().find(|c| c.id == id).unwrap();
                        self.drag = Some(Drag::Comp { id, off: Vec2::new(c.x - w.0, c.y - w.1) });
                        self.sel = Some(Sel::Comp(id));
                        self.cancel_pending();
                    } else if let Some((wid, vertical)) = hit_wire_mid(self, s) {
                        self.drag = Some(Drag::WireMid { id: wid, vertical });
                        self.sel = Some(Sel::Wire(wid));
                    } else {
                        self.drag = Some(Drag::Pan);
                        self.sel = None;
                        self.cancel_pending();
                    }
                }
            }
        }
        if resp.dragged_by(egui::PointerButton::Primary) {
            match self.drag {
                Some(Drag::Pan) => {
                    let d = resp.drag_delta();
                    self.doc.origin[0] += d.x;
                    self.doc.origin[1] += d.y;
                }
                Some(Drag::Comp { id, off }) => {
                    if let Some(s) = resp.interact_pointer_pos() {
                        let w = to_w(s);
                        if let Some(c) = self.doc.comps.iter_mut().find(|c| c.id == id) {
                            c.x = snap(w.0 + off.x);
                            c.y = snap(w.1 + off.y);
                        }
                    }
                }
                Some(Drag::Junction { id, off }) => {
                    if let Some(s) = resp.interact_pointer_pos() {
                        let w = to_w(s);
                        if let Some(j) = self.doc.junctions.iter_mut().find(|j| j.id == id) {
                            j.x = snap(w.0 + off.x);
                            j.y = snap(w.1 + off.y);
                        }
                    }
                }
                Some(Drag::WireMid { id, vertical }) => {
                    if let Some(s) = resp.interact_pointer_pos() {
                        let w = to_w(s);
                        let v = if vertical { snap(w.0) } else { snap(w.1) };
                        if let Some(wi) = self.doc.wires.iter_mut().find(|x| x.id == id) {
                            wi.mid = Some(v);
                        }
                    }
                }
                None => {}
            }
        }
        if resp.drag_stopped() {
            self.drag = None;
        }

        if resp.clicked_by(egui::PointerButton::Primary) && !dbl {
            if let Some(s) = ptr {
                let w = to_w(s);
                if let Some(t) = self.tool {
                    self.place(t, snap(w.0), snap(w.1));
                } else if let Some(pr) = hit_pin(self, s) {
                    self.wire_click(Endpoint::Pin(pr));
                } else if let Some(jid) = hit_junction(self, s) {
                    self.sel = Some(Sel::Junction(jid));
                    self.wire_click(Endpoint::Junction { junction: jid });
                } else if self.pending.is_some() {
                    if let Some(wid) = hit_wire(self, s) {
                        if let Some(ep) = self.split_wire(wid, w) {
                            self.wire_click(ep);
                        }
                    } else if hit_comp(self, s).is_none() {
                        self.wire_click_free(snap(w.0), snap(w.1));
                    }
                } else if let Some(id) = hit_comp(self, s) {
                    self.sel = Some(Sel::Comp(id));
                } else if let Some(id) = hit_wire(self, s) {
                    self.sel = Some(Sel::Wire(id));
                } else {
                    self.sel = None;
                }
            }
        }

        if self.tool.is_some() && resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Copy);
        } else if hover_pin.is_some() || hover_junction.is_some() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
        } else if let Some(h) = hover {
            if idle && hit_wire_mid(self, h).is_some() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
            }
        }
        if self.show_flow {
            self.flows_cache = Some((key, imax, flows));
        }
    }

    fn keys(&mut self, ctx: &egui::Context) {
        let (cs, co, cn) = ctx.input(|i| {
            (
                i.modifiers.command && i.key_pressed(egui::Key::S),
                i.modifiers.command && i.key_pressed(egui::Key::O),
                i.modifiers.command && i.key_pressed(egui::Key::N),
            )
        });
        if cs {
            self.save_win = true;
            self.files = list_saves();
        }
        if co {
            self.open_win = true;
            self.files = list_saves();
        }
        if cn {
            self.new_doc();
        }
        if ctx.egui_wants_keyboard_input() {
            return;
        }
        let (esc, r, del) = ctx.input(|i| {
            (
                i.key_pressed(egui::Key::Escape),
                i.key_pressed(egui::Key::R) && !i.modifiers.command,
                i.key_pressed(egui::Key::Delete) || i.key_pressed(egui::Key::Backspace),
            )
        });
        if esc {
            self.tool = None;
            self.cancel_pending();
            self.sel = None;
            self.open_cat = None;
        }
        if r {
            if let Some(Sel::Comp(id)) = self.sel {
                self.rotate_comp(id);
            }
        }
        if del {
            match self.sel {
                Some(Sel::Comp(id)) => self.delete_comp(id),
                Some(Sel::Wire(id)) => self.delete_wire(id),
                Some(Sel::Junction(id)) => self.delete_junction(id),
                None => {}
            }
        }
    }
}

impl App {
    fn root(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        self.keys(&ctx);
        if self.playing {
            if let Some(o) = &self.sim_out {
                let n = o.frames_i.len();
                if n > 1 {
                    let dt = ctx.input(|i| i.stable_dt);
                    self.frame_f += dt * n as f32 / 6.0;
                    if self.frame_f >= n as f32 {
                        self.frame_f -= n as f32;
                    }
                    self.frame = self.frame_f as usize;
                    ctx.request_repaint();
                }
            }
        }
        let sg = self.signature();
        if sg != self.sig {
            self.sig = sg;
            let an = if self.running() { Some(self.analysis_kind()) } else { None };
            self.run(an);
            if self.running() {
                self.temps_at_solve = self.comp_temp.clone();
                self.since_solve = 0.0;
            }
        }
        if self.run_state == RunState::Running {
            let dt = ctx.input(|i| i.stable_dt).min(0.1) as f64;
            self.anim_clock += dt as f32;
            if !self.doc.ideal {
                let speed = [1.0, 10.0, 100.0, 1000.0][self.speed_idx.min(3)];
                self.advance(dt, dt * speed);
                ctx.request_repaint_after(std::time::Duration::from_millis(33));
            }
        }

        egui::Panel::bottom("status").exact_size(30.0).show(ui, |ui| self.status_bar(ui));
        egui::Panel::top("top").exact_size(54.0).show(ui, |ui| self.top_bar(ui));
        egui::Panel::left("rail").exact_size(90.0).resizable(false).show(ui, |ui| self.rail(ui));
        if matches!(self.sel, Some(Sel::Comp(_))) {
            egui::Panel::right("props").exact_size(300.0).resizable(false).show(ui, |ui| self.props(ui));
        }
        let avail = ui.available_rect_before_wrap();
        self.flyout(&ctx, avail);
        self.scope_window(&ctx);
        self.temp_popup(&ctx);
        self.alert_window(&ctx);
        self.analysis_window(&ctx);
        self.file_windows(&ctx);
        egui::CentralPanel::default().frame(egui::Frame::new().fill(BG)).show(ui, |ui| self.canvas(ui));
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.root(ui);
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        self.doc.last_seen = unix_now();
        eframe::set_value(storage, eframe::APP_KEY, &self.doc);
    }

    fn auto_save_interval(&self) -> std::time::Duration {
        std::time::Duration::from_secs(3)
    }
}

fn main() -> eframe::Result {
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../assets/logo.png")).expect("logo");
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Eleqtra")
            .with_inner_size([1280.0, 800.0])
            .with_min_inner_size([1100.0, 640.0])
            .with_icon(icon),
        ..Default::default()
    };
    eframe::run_native("Eleqtra", options, Box::new(|cc| Ok(Box::new(App::new(cc)))))
}

#[cfg(test)]
mod ui_tests {
    use super::*;

    fn frame(ctx: &egui::Context, app: &mut App, events: Vec<egui::Event>) {
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0))),
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(raw, |ui| app.root(ui));
        out.textures_delta.clear();
    }

    fn tool(app: &App, id: &str) -> usize {
        app.idx[id]
    }

    // gradi: V1 10 V -> R1 -> R2 -> GND, voltmetar na R2, ampermetar u seriji, osciloskop
    fn build_circuit(app: &mut App) {
        let ids = ["gnd", "vdc", "r_metal", "r_metal", "voltmeter", "scope", "vac"];
        let pos = [(0.0, 120.0), (-120.0, 0.0), (0.0, -60.0), (120.0, 0.0), (60.0, 60.0), (220.0, 0.0), (-120.0, 120.0)];
        for (i, d) in ids.iter().enumerate() {
            let t = tool(app, d);
            app.place(t, pos[i].0, pos[i].1);
        }
        let w = |a: (u32, usize), b: (u32, usize), id: u32| Wire { id, a: Endpoint::pin(a.0, a.1), b: Endpoint::pin(b.0, b.1), mid: None };
        // komponente 1..7: gnd, vdc, R1, R2, voltmetar, scope, vac
        app.doc.wires = vec![
            w((2, 1), (3, 0), 100),  // V1+ -> R1.A
            w((3, 1), (4, 0), 101),  // R1.B -> R2.A
            w((4, 1), (1, 0), 102),  // R2.B -> GND
            w((2, 0), (1, 0), 103),  // V1- -> GND
            w((5, 0), (4, 0), 104),  // voltmetar+ -> R2.A
            w((5, 1), (1, 0), 105),  // voltmetar- -> GND
            w((6, 0), (4, 0), 106),  // scope A -> R2.A
            w((6, 2), (1, 0), 107),  // scope GND
            w((7, 1), (4, 0), 108),  // vac + -> R2.A (paralelno, samo za test petlji)
            w((7, 0), (1, 0), 109),
        ];
        app.doc.next_id = 200;
    }

    #[test]
    fn full_ui_smoke() {
        let ctx = egui::Context::default();
        let mut app = App::build(&ctx, Doc::default());
        build_circuit(&mut app);
        app.run_state = RunState::Running;
        app.show_nodes = true;
        for _ in 0..3 {
            frame(&ctx, &mut app, vec![]);
        }
        // izvori napona su u paraleli (V1 i vac): krug je neispravan, očekujemo grešku, ne rušenje
        assert!(app.sim_err.is_some() || app.sim_out.is_some());
        // ukloni suvišni izvor pa simuliraj
        app.delete_comp(7);
        for _ in 0..3 {
            frame(&ctx, &mut app, vec![]);
        }
        assert!(app.sim_err.is_none(), "greška: {:?}", app.sim_err);
        let o = app.sim_out.as_ref().unwrap();
        assert!(!o.frames_i.is_empty());
        assert_eq!(o.readings.get(&5).map(|s| s.as_str()), Some("2.500 V"), "{:?}", o.readings);

        // tok struje po žicama: izvor 5 V na 2 kΩ daje 2.5 mA, kroz R1 i R2 teče isti tok
        let (imax, flows) = app.flows(0);
        assert!((imax - 2.5e-3).abs() < 1e-6, "imax {imax}");
        assert!((flows[&101].abs() - 2.5e-3).abs() < 1e-6, "{:?}", flows);

        // prijelazna analiza, prozori, prelazak miša
        app.run_state = RunState::Running;
        app.sig = 0;
        app.scope_open = Some(6);
        app.analysis_open = true;
        app.save_win = true;
        app.open_win = true;
        for tab in 0..4 {
            app.an_tab = tab;
            let evs: Vec<egui::Event> = (0..8)
                .map(|k| egui::Event::PointerMoved(Pos2::new(300.0 + 40.0 * k as f32, 200.0 + 25.0 * k as f32)))
                .collect();
            frame(&ctx, &mut app, evs);
            frame(&ctx, &mut app, vec![]);
        }
        assert!(app.sim_out.as_ref().unwrap().tran);
        app.electron = true;
        app.playing = true;
        for _ in 0..5 {
            frame(&ctx, &mut app, vec![]);
        }
        // novi prikazi: boje žica, minimapa, ANSI simboli, štedljiva i statična animacija
        app.show_heat = true;
        app.show_minimap = true;
        app.ansi = true;
        app.anim_fps = 1;
        for _ in 0..3 {
            frame(&ctx, &mut app, vec![]);
        }
        app.anim_fps = 0;
        app.show_flow = true;
        app.ansi = false;
        frame(&ctx, &mut app, vec![]);
        // klik na minimapu pomiče pogled (donji desni kut ploče)
        let before = app.doc.origin;
        let p = Pos2::new(1280.0 - 100.0 - 300.0, 800.0 - 120.0);
        frame(&ctx, &mut app, vec![egui::Event::PointerMoved(p)]);
        frame(&ctx, &mut app, vec![egui::Event::PointerButton { pos: p, button: egui::PointerButton::Primary, pressed: true, modifiers: Default::default() }]);
        frame(&ctx, &mut app, vec![egui::Event::PointerButton { pos: p, button: egui::PointerButton::Primary, pressed: false, modifiers: Default::default() }]);
        frame(&ctx, &mut app, vec![]);
        let _ = before;
        // rotacija i brisanje ne ruše crtanje
        app.rotate_comp(3);
        app.delete_comp(3);
        for _ in 0..3 {
            frame(&ctx, &mut app, vec![]);
        }
    }

    fn put(app: &mut App, def: &str, x: f32, y: f32) -> u32 {
        let t = app.idx[def];
        app.place(t, x, y);
        app.doc.comps.last().unwrap().id
    }

    fn wire(app: &mut App, a: Endpoint, b: Endpoint) -> u32 {
        let id = app.alloc_id();
        app.doc.wires.push(Wire { id, a, b, mid: None });
        id
    }

    #[test]
    fn ground_must_be_wired_in_schematic() {
        let ctx = egui::Context::default();
        let mut app = App::build(&ctx, Doc::default());
        let v1 = put(&mut app, "vdc", -120.0, 0.0);
        let r1 = put(&mut app, "r_metal", 0.0, -60.0);
        let g = put(&mut app, "gnd", 0.0, 120.0);
        wire(&mut app, Endpoint::pin(v1, 1), Endpoint::pin(r1, 0));
        wire(&mut app, Endpoint::pin(r1, 1), Endpoint::pin(v1, 0));
        for _ in 0..2 {
            frame(&ctx, &mut app, vec![]);
        }
        // GND samo stoji na ploči: simulacija se ne pokreće
        assert!(!app.problems.is_empty());
        assert_eq!(app.problems[0].title, "Uzemljenje nije spojeno");
        assert!(app.problems[0].comps.contains(&g));
        assert!(!app.alert_active, "upozorenje se ne prikazuje dok korisnik ne pokuša pokrenuti");
        assert!(app.sim_out.is_none());
        app.start(); // pokušaj pokretanja
        assert!(app.alert_active && app.alert_win);
        assert_eq!(app.run_state, RunState::Stopped, "simulacija se ne smije pokrenuti");
        for _ in 0..2 {
            frame(&ctx, &mut app, vec![]);
        }
        assert!(app.sim_out.is_none());
        // čak i ako se stanje prisilno postavi, krug se ne računa
        app.run_state = RunState::Running;
        app.sig = 0;
        for _ in 0..2 {
            frame(&ctx, &mut app, vec![]);
        }
        assert!(app.sim_out.is_none() && app.sim_err.is_some());
        // GND spojen žicom na krug: sve radi
        wire(&mut app, Endpoint::pin(g, 0), Endpoint::pin(v1, 0));
        for _ in 0..2 {
            frame(&ctx, &mut app, vec![]);
        }
        assert!(app.problems.is_empty(), "{:?}", app.problems.iter().map(|p| p.msg.clone()).collect::<Vec<_>>());
        assert!(app.sim_out.is_some(), "{:?}", app.sim_err);
        // bez uzemljenja uopće
        app.delete_comp(g);
        frame(&ctx, &mut app, vec![]);
        assert_eq!(app.problems[0].title, "Nedostaje uzemljenje");
    }

    #[test]
    fn floating_island_is_reported() {
        let ctx = egui::Context::default();
        let mut app = App::build(&ctx, Doc::default());
        let v1 = put(&mut app, "vdc", -120.0, 0.0);
        let r1 = put(&mut app, "r_metal", 0.0, -60.0);
        let g = put(&mut app, "gnd", 0.0, 120.0);
        wire(&mut app, Endpoint::pin(v1, 1), Endpoint::pin(r1, 0));
        wire(&mut app, Endpoint::pin(r1, 1), Endpoint::pin(g, 0));
        wire(&mut app, Endpoint::pin(g, 0), Endpoint::pin(v1, 0));
        // odvojeni otok: izvor + otpornik bez veze s masom
        let v2 = put(&mut app, "vdc", 200.0, 0.0);
        let r2 = put(&mut app, "r_metal", 320.0, -60.0);
        wire(&mut app, Endpoint::pin(v2, 1), Endpoint::pin(r2, 0));
        wire(&mut app, Endpoint::pin(r2, 1), Endpoint::pin(v2, 0));
        frame(&ctx, &mut app, vec![]);
        assert_eq!(app.problems.len(), 1);
        assert_eq!(app.problems[0].title, "Dio kruga nije spojen na uzemljenje");
        assert!(app.problems[0].comps.contains(&v2) && app.problems[0].comps.contains(&r2));
        assert!(!app.problems[0].comps.contains(&v1));
        assert!(app.sim_out.is_none());
    }

    #[test]
    fn scope_needs_its_own_ground() {
        let ctx = egui::Context::default();
        let mut app = App::build(&ctx, Doc::default());
        let v1 = put(&mut app, "vdc", -120.0, 0.0);
        let r1 = put(&mut app, "r_metal", 0.0, -60.0);
        let g = put(&mut app, "gnd", 0.0, 120.0);
        let sc = put(&mut app, "scope", 220.0, 0.0);
        wire(&mut app, Endpoint::pin(v1, 1), Endpoint::pin(r1, 0));
        wire(&mut app, Endpoint::pin(r1, 1), Endpoint::pin(g, 0));
        wire(&mut app, Endpoint::pin(g, 0), Endpoint::pin(v1, 0));
        wire(&mut app, Endpoint::pin(sc, 0), Endpoint::pin(r1, 0));
        frame(&ctx, &mut app, vec![]);
        assert!(app.problems.iter().any(|p| p.title == "Osciloskop nije uzemljen"), "{:?}", app.problems.iter().map(|p| p.title.clone()).collect::<Vec<_>>());
        wire(&mut app, Endpoint::pin(sc, 2), Endpoint::pin(g, 0));
        frame(&ctx, &mut app, vec![]);
        assert!(app.problems.is_empty(), "{:?}", app.problems.iter().map(|p| p.msg.clone()).collect::<Vec<_>>());
    }

    #[test]
    fn wire_to_wire_junction_works_electrically() {
        let ctx = egui::Context::default();
        let mut app = App::build(&ctx, Doc::default());
        app.run_state = RunState::Running;
        let v1 = put(&mut app, "vdc", -160.0, 0.0);
        let r1 = put(&mut app, "r_metal", 0.0, -80.0);
        let r2 = put(&mut app, "r_metal", 160.0, 0.0);
        let r3 = put(&mut app, "r_metal", 160.0, 120.0);
        let g = put(&mut app, "gnd", 0.0, 200.0);
        wire(&mut app, Endpoint::pin(v1, 1), Endpoint::pin(r1, 0));
        let mid_wire = wire(&mut app, Endpoint::pin(r1, 1), Endpoint::pin(r2, 0));
        wire(&mut app, Endpoint::pin(r2, 1), Endpoint::pin(g, 0));
        wire(&mut app, Endpoint::pin(r3, 1), Endpoint::pin(g, 0));
        wire(&mut app, Endpoint::pin(v1, 0), Endpoint::pin(g, 0));
        // R3 se spaja NA ŽICU između R1 i R2
        let w = app.doc.wires.iter().find(|w| w.id == mid_wire).unwrap().clone();
        let r = app.wire_route(&w);
        let i = (0..r.pts.len() - 1).find(|i| ((r.pts[*i].0 - r.pts[i + 1].0).abs() + (r.pts[*i].1 - r.pts[i + 1].1).abs()) >= 60.0).expect("dionica");
        let pt = ((r.pts[i].0 + r.pts[i + 1].0) / 2.0, (r.pts[i].1 + r.pts[i + 1].1) / 2.0);
        let j = app.split_wire(mid_wire, pt).expect("razdvajanje žice");
        wire(&mut app, Endpoint::pin(r3, 0), j);
        for _ in 0..2 {
            frame(&ctx, &mut app, vec![]);
        }
        assert!(app.problems.is_empty());
        let o = app.sim_out.as_ref().expect("simulacija");
        // R1 -> čvor -> (R2 || R3) -> masa: 5 V * 500/(1000+500)
        let net = app.pin_net[&(r2, 0)];
        assert!((o.net_v[net] - 5.0 / 3.0).abs() < 1e-6, "{}", o.net_v[net]);
        assert_eq!(app.pin_net[&(r3, 0)], net);
        assert_eq!(app.ep_net(&j), Some(net));
        // KCL na spojištu iz tokova po žicama
        let (_, flows) = app.flows(0);
        let mut sum = 0.0;
        for w in &app.doc.wires {
            if w.a == j {
                sum -= flows.get(&w.id).copied().unwrap_or(0.0);
            }
            if w.b == j {
                sum += flows.get(&w.id).copied().unwrap_or(0.0);
            }
        }
        assert!(sum.abs() < 1e-9, "KCL na spojištu: {sum}");
        // crtanje svih kadrova bez rušenja, s uključenim prikazima
        app.show_nodes = true;
        for _ in 0..3 {
            frame(&ctx, &mut app, vec![]);
        }
    }

    #[test]
    fn drawing_chain_and_cascade_delete() {
        let ctx = egui::Context::default();
        let mut app = App::build(&ctx, Doc::default());
        let r1 = put(&mut app, "r_metal", 0.0, 0.0);
        let r2 = put(&mut app, "r_metal", 240.0, 120.0);
        app.wire_click(Endpoint::pin(r1, 1));
        app.wire_click_free(120.0, -40.0);
        app.wire_click_free(160.0, -40.0);
        assert_eq!(app.doc.wires.len(), 2);
        assert_eq!(app.doc.junctions.len(), 2);
        // Esc u sredini crtanja uklanja započetu žicu
        app.cancel_pending();
        assert!(app.doc.wires.is_empty() && app.doc.junctions.is_empty());
        // dovršena žica sa zavojima
        app.wire_click(Endpoint::pin(r1, 1));
        app.wire_click_free(120.0, -40.0);
        app.wire_click_free(160.0, -40.0);
        app.wire_click(Endpoint::pin(r2, 0));
        assert_eq!(app.doc.wires.len(), 3);
        assert!(app.pending.is_none());
        frame(&ctx, &mut app, vec![]);
        // brisanje srednje dionice uklanja cijeli lanac
        let mid = app.doc.wires[1].id;
        app.delete_wire(mid);
        assert!(app.doc.wires.is_empty(), "{}", app.doc.wires.len());
        assert!(app.doc.junctions.is_empty());
    }

    #[test]
    fn dragging_wire_middle_and_deleting_component_cleans_junctions() {
        let ctx = egui::Context::default();
        let mut app = App::build(&ctx, Doc::default());
        let r1 = put(&mut app, "r_metal", 0.0, 0.0);
        let r2 = put(&mut app, "r_metal", 240.0, 120.0);
        let w = wire(&mut app, Endpoint::pin(r1, 1), Endpoint::pin(r2, 0));
        let route = app.wire_route(&app.doc.wires[0].clone());
        assert!(route.mid.is_some());
        app.doc.wires[0].mid = Some(80.0);
        let route = app.wire_route(&app.doc.wires[0].clone());
        assert!(route.pts.iter().any(|p| (p.0 - 80.0).abs() < 1e-3));
        let j = app.split_wire(w, ((route.pts[1].0 + route.pts[2].0) / 2.0, (route.pts[1].1 + route.pts[2].1) / 2.0)).unwrap();
        let _ = j;
        assert_eq!(app.doc.wires.len(), 2);
        app.delete_comp(r1);
        assert!(app.doc.wires.is_empty() && app.doc.junctions.is_empty());
    }

    #[test]
    fn temperature_popup_and_scope_window_draw() {
        let ctx = egui::Context::default();
        let mut app = App::build(&ctx, Doc::default());
        build_circuit(&mut app);
        app.delete_comp(7);
        app.doc.ideal = false;
        app.temp_open = true;
        app.scope_open = Some(6);
        app.run_state = RunState::Running;
        app.sig = 0;
        app.scope_cursors = true;
        for _ in 0..4 {
            frame(&ctx, &mut app, vec![]);
        }
        assert!(app.sim_out.as_ref().map(|o| o.tran).unwrap_or(false), "{:?}", app.sim_err);
        app.scope_hold = None;
        // zamrznuti prikaz
        let o = app.sim_out.as_ref().unwrap();
        let tr = o.scopes.get(&6).unwrap().clone();
        app.scope_hold = Some((6, tr, o.t.clone()));
        app.doc.ideal = true;
        for _ in 0..3 {
            frame(&ctx, &mut app, vec![]);
        }
    }

    fn set_param(app: &mut App, id: u32, key: &str, val: &str) {
        let ci = app.doc.comps.iter().position(|c| c.id == id).unwrap();
        let di = app.idx[app.doc.comps[ci].def.as_str()];
        let pi = app.lib[di].params.iter().position(|p| p.key == key).unwrap();
        app.doc.comps[ci].params[pi] = val.into();
    }

    #[test]
    fn nothing_is_shown_before_simulation_starts() {
        let ctx = egui::Context::default();
        let mut app = App::build(&ctx, Doc::default());
        let v1 = put(&mut app, "vdc", -120.0, 0.0);
        let r1 = put(&mut app, "r_metal", 0.0, -60.0);
        let am = put(&mut app, "ammeter", 120.0, 0.0);
        let g = put(&mut app, "gnd", 0.0, 120.0);
        wire(&mut app, Endpoint::pin(v1, 1), Endpoint::pin(r1, 0));
        wire(&mut app, Endpoint::pin(r1, 1), Endpoint::pin(am, 0));
        wire(&mut app, Endpoint::pin(am, 1), Endpoint::pin(g, 0));
        wire(&mut app, Endpoint::pin(v1, 0), Endpoint::pin(g, 0));
        for _ in 0..3 {
            frame(&ctx, &mut app, vec![]);
        }
        // krug je ispravan, ali simulacija nije pokrenuta: nema struja, očitanja ni naponskih oznaka
        assert!(app.problems.is_empty());
        assert!(app.sim_out.is_none());
        assert!(app.flows(0).1.is_empty());
        assert_eq!(app.run_state, RunState::Stopped);
        app.start();
        for _ in 0..3 {
            frame(&ctx, &mut app, vec![]);
        }
        assert_eq!(app.run_state, RunState::Running);
        let o = app.sim_out.as_ref().expect("nakon pokretanja ima rezultata");
        assert!(o.readings.contains_key(&am));
        assert!(!app.flows(0).1.is_empty());
        // pauza zaustavlja sat
        app.doc.ideal = false;
        for _ in 0..3 {
            frame(&ctx, &mut app, vec![]);
        }
        let c0 = app.sim_clock;
        assert!(c0 > 0.0, "sat teče u načinu Stvarno");
        app.toggle_pause();
        for _ in 0..3 {
            frame(&ctx, &mut app, vec![]);
        }
        assert_eq!(app.sim_clock, c0);
        // zaustavljanje briše rezultate
        app.stop();
        for _ in 0..2 {
            frame(&ctx, &mut app, vec![]);
        }
        assert!(app.sim_out.is_none() && app.sim_clock == 0.0);
    }

    #[test]
    fn resistor_overheats_and_fails_gradually() {
        let ctx = egui::Context::default();
        let mut app = App::build(&ctx, Doc::default());
        let v1 = put(&mut app, "vdc", -160.0, 0.0);
        let r1 = put(&mut app, "r_carbon", 0.0, -80.0);
        let am = put(&mut app, "ammeter", 160.0, 0.0);
        let g = put(&mut app, "gnd", 0.0, 200.0);
        set_param(&mut app, r1, "resistance", "10"); // 5 V na 10 Ω = 2.5 W u otporniku od 0.25 W
        wire(&mut app, Endpoint::pin(v1, 1), Endpoint::pin(r1, 0));
        wire(&mut app, Endpoint::pin(r1, 1), Endpoint::pin(am, 0));
        wire(&mut app, Endpoint::pin(am, 1), Endpoint::pin(g, 0));
        wire(&mut app, Endpoint::pin(v1, 0), Endpoint::pin(g, 0));
        app.doc.ideal = false;
        app.start();
        for _ in 0..3 {
            frame(&ctx, &mut app, vec![]);
        }
        let before = app.sim_out.as_ref().unwrap().readings[&am].clone();
        assert!(before.contains("mA"), "struja prije kvara: {before}");
        let mut last = app.doc.temp as f64;
        let mut fail_at = None;
        for k in 1..=200 {
            app.advance(0.1, 0.1);
            let t = app.comp_temp[&r1];
            if fail_at.is_none() {
                assert!(t >= last - 1e-9, "temperatura mora rasti do kvara");
            }
            last = t;
            if fail_at.is_none() && app.failed.contains_key(&r1) {
                fail_at = Some(k as f64 * 0.1);
            }
        }
        let fa = fail_at.expect("otpornik mora otkazati");
        assert!(fa > 3.0 && fa < 9.0, "kvar u {fa} s");
        assert!(app.sim_clock > 19.0);
        assert_eq!(app.failed[&r1], sim::Fail::Open);
        let after = app.sim_out.as_ref().unwrap().readings[&am].clone();
        assert!(after.contains("pA") || after.contains("nA") || after.starts_with("0.000"), "struja nakon kvara: {after}");
        // ponašanje pri kvaru se može namjestiti (samo upozorenje)
        app.stop();
        set_param(&mut app, r1, "fail", "Samo upozorenje");
        app.start();
        for _ in 0..3 {
            frame(&ctx, &mut app, vec![]);
        }
        for _ in 0..200 {
            app.advance(0.1, 0.1);
        }
        assert!(app.failed.is_empty() && app.heat_warn.contains(&r1));
        assert!(app.sim_out.as_ref().unwrap().readings[&am].contains("mA"));
    }

    #[test]
    fn electrolytic_capacitor_heats_up_slowly_with_ripple() {
        let ctx = egui::Context::default();
        let mut app = App::build(&ctx, Doc::default());
        let v1 = put(&mut app, "vac", -160.0, 0.0);
        let r1 = put(&mut app, "r_wire", 0.0, -80.0); // 5 W otpornik: podnosi 3.8 W
        let c1 = put(&mut app, "c_elec", 160.0, 0.0);
        let g = put(&mut app, "gnd", 0.0, 200.0);
        set_param(&mut app, v1, "amp", "10");
        set_param(&mut app, v1, "freq", "50");
        set_param(&mut app, r1, "resistance", "10");
        set_param(&mut app, c1, "cap", "1m");
        set_param(&mut app, c1, "esr", "1");
        wire(&mut app, Endpoint::pin(v1, 1), Endpoint::pin(r1, 0));
        wire(&mut app, Endpoint::pin(r1, 1), Endpoint::pin(c1, 0));
        wire(&mut app, Endpoint::pin(c1, 1), Endpoint::pin(g, 0));
        wire(&mut app, Endpoint::pin(v1, 0), Endpoint::pin(g, 0));
        app.doc.ideal = false;
        app.start();
        for _ in 0..3 {
            frame(&ctx, &mut app, vec![]);
        }
        let amb = app.doc.temp as f64;
        let p = app.sim_out.as_ref().unwrap().power[&c1];
        assert!(p > 0.2 && p < 0.6, "srednja snaga u ESR-u: {p}");
        let mut last = amb;
        let mut samples = vec![];
        for _ in 0..20 {
            app.advance(0.5, 10.0);
            let t = app.comp_temp[&c1];
            assert!(t >= last - 1e-9);
            last = t;
            samples.push(t);
        }
        assert!(last > amb + 8.0 && last < amb + 15.0, "T nakon 200 s: {last}");
        assert!(samples[0] < samples[19], "zagrijavanje je postupno");
        assert!(app.failed.is_empty());
    }

    #[test]
    fn ideal_mode_has_no_thermal_model() {
        let ctx = egui::Context::default();
        let mut app = App::build(&ctx, Doc::default());
        let v1 = put(&mut app, "vdc", -160.0, 0.0);
        let r1 = put(&mut app, "r_carbon", 0.0, -80.0);
        let g = put(&mut app, "gnd", 0.0, 200.0);
        set_param(&mut app, r1, "resistance", "1");
        wire(&mut app, Endpoint::pin(v1, 1), Endpoint::pin(r1, 0));
        wire(&mut app, Endpoint::pin(r1, 1), Endpoint::pin(g, 0));
        wire(&mut app, Endpoint::pin(v1, 0), Endpoint::pin(g, 0));
        app.start();
        for _ in 0..2 {
            frame(&ctx, &mut app, vec![]);
        }
        app.advance(1.0, 1000.0);
        assert!(app.comp_temp.is_empty() && app.failed.is_empty());
    }

    #[test]
    fn empty_state_and_theme() {
        let ctx = egui::Context::default();
        let mut app = App::build(&ctx, Doc::default());
        for _ in 0..3 {
            frame(&ctx, &mut app, vec![]);
        }
        assert!(app.doc.comps.is_empty());
        // pretraga i odabir kategorije ne ruše crtanje
        app.open_cat = Some("Otpornici");
        app.search = "ot".into();
        for _ in 0..4 {
            frame(&ctx, &mut app, vec![]);
        }
        app.open_cat = Some("Instrumenti");
        frame(&ctx, &mut app, vec![]);
    }

    #[test]
    fn autowipe_rules() {
        let mut d = Doc::default();
        d.comps.push(Comp { id: 1, def: "gnd".into(), name: "GND1".into(), x: 0.0, y: 0.0, rot: 0, params: vec![] });
        d.last_seen = 1000;
        d.autowipe_min = 5;
        assert!(!should_wipe(&d, 1000 + 4 * 60)); // kraće od 5 min
        assert!(should_wipe(&d, 1000 + 5 * 60 + 1)); // dulje od 5 min
        d.autowipe_min = 0;
        assert!(!should_wipe(&d, 1000 + 10_000)); // isključeno
        d.autowipe_min = 5;
        d.comps.clear();
        assert!(!should_wipe(&d, 1000 + 10_000)); // nema se što brisati
        d.last_seen = 0;
        assert!(!should_wipe(&d, 99999)); // prvo pokretanje
    }
}
