#![allow(dead_code)]
//! Analiza kruga na DC radnoj točki: Kirchhoffovi zakoni (KCL, KVL) i Millmanov teorem.
use crate::sim::{fmt_si, parse_val, Output, SComp};

pub const NONE: usize = usize::MAX;

pub struct Graph {
    /// mreža -> čvor (sve mase su čvor 0, NONE = nespojen pin)
    pub net_node: Vec<usize>,
    pub names: Vec<String>,
    pub node_v: Vec<f64>,
    pub pins_total: Vec<usize>,
}

pub fn graph(comps: &[SComp], nnets: usize, net_v: &[f64]) -> Graph {
    let mut is_gnd = vec![false; nnets];
    let mut count = vec![0usize; nnets];
    for c in comps {
        for n in &c.nets {
            count[*n] += 1;
        }
        if c.def == "gnd" {
            for n in &c.nets {
                is_gnd[*n] = true;
            }
        }
    }
    let mut names = vec!["GND".to_string()];
    let mut node_v = vec![0.0];
    let mut net_node = vec![NONE; nnets];
    let mut k = 0;
    for n in 0..nnets {
        if is_gnd[n] {
            net_node[n] = 0;
        } else if count[n] >= 2 {
            k += 1;
            net_node[n] = names.len();
            names.push(format!("N{k}"));
            node_v.push(net_v.get(n).copied().unwrap_or(0.0));
        }
    }
    let mut pins_total = vec![0usize; names.len()];
    for c in comps {
        if c.def == "gnd" {
            continue;
        }
        for n in &c.nets {
            if net_node[*n] != NONE {
                pins_total[net_node[*n]] += 1;
            }
        }
    }
    Graph { net_node, names, node_v, pins_total }
}

fn cname(c: &SComp) -> String {
    c.p.get("__name").cloned().unwrap_or_else(|| c.def.clone())
}
fn pname(c: &SComp, k: usize) -> String {
    c.pins.get(k).cloned().unwrap_or_else(|| format!("{}", k + 1))
}
fn pin_i(out: &Output, comp: u32, pin: usize) -> f64 {
    out.pin_index.get(&(comp, pin)).and_then(|i| out.frames_i.first().map(|f| f[*i])).unwrap_or(0.0)
}

// ---------- KCL ----------
pub struct NodeRow {
    pub name: String,
    pub v: f64,
    /// (opis, struja koja iz čvora ulazi u pin)
    pub terms: Vec<(String, f64)>,
    pub sum: f64,
    pub mag: f64,
}

pub fn kcl(comps: &[SComp], out: &Output, g: &Graph) -> Vec<NodeRow> {
    let mut rows: Vec<NodeRow> = g
        .names
        .iter()
        .enumerate()
        .map(|(i, n)| NodeRow { name: n.clone(), v: g.node_v[i], terms: vec![], sum: 0.0, mag: 0.0 })
        .collect();
    for c in comps {
        for k in 0..c.nets.len() {
            let node = g.net_node[c.nets[k]];
            if node == NONE {
                continue;
            }
            let i = pin_i(out, c.id, k);
            rows[node].terms.push((format!("{}.{}", cname(c), pname(c, k)), i));
            rows[node].sum += i;
            rows[node].mag += i.abs();
        }
    }
    rows.retain(|r| !r.terms.is_empty());
    rows
}

impl NodeRow {
    pub fn balanced(&self) -> bool {
        self.sum.abs() < 1e-9 + 1e-6 * self.mag
    }
}

// ---------- elementi ----------
pub struct ElemRow {
    pub name: String,
    pub v: f64,
    pub i: f64,
    pub p: f64,
}

pub fn elements(comps: &[SComp], out: &Output) -> Vec<ElemRow> {
    let mut v = Vec::new();
    for c in comps {
        if c.def == "gnd" || c.nets.len() != 2 {
            continue;
        }
        let vv = out.net_v[c.nets[0]] - out.net_v[c.nets[1]];
        let i = pin_i(out, c.id, 0);
        v.push(ElemRow { name: cname(c), v: vv, i, p: vv * i });
    }
    v
}

// ---------- KVL ----------
pub struct LoopRow {
    pub parts: Vec<(String, f64)>,
    pub sum: f64,
}

pub fn kvl(comps: &[SComp], g: &Graph, max_loops: usize) -> Vec<LoopRow> {
    // bridovi: dvopolni elementi osim instrumenata beskonačnog otpora
    let mut edges: Vec<(usize, usize, usize)> = vec![]; // (indeks komponente, čvor pina 0, čvor pina 1)
    for (ci, c) in comps.iter().enumerate() {
        if c.nets.len() != 2 || c.def == "gnd" || c.def == "voltmeter" {
            continue;
        }
        let (u, v) = (g.net_node[c.nets[0]], g.net_node[c.nets[1]]);
        if u == NONE || v == NONE || u == v {
            continue;
        }
        edges.push((ci, u, v));
    }
    let nn = g.names.len();
    let mut adj: Vec<Vec<usize>> = vec![vec![]; nn];
    for (ei, (_, u, v)) in edges.iter().enumerate() {
        adj[*u].push(ei);
        adj[*v].push(ei);
    }
    let mut parent_edge = vec![NONE; nn];
    let mut parent_node = vec![NONE; nn];
    let mut depth = vec![0usize; nn];
    let mut seen = vec![false; nn];
    let mut in_tree = vec![false; edges.len()];
    for root in 0..nn {
        if seen[root] {
            continue;
        }
        seen[root] = true;
        let mut queue = std::collections::VecDeque::from([root]);
        while let Some(u) = queue.pop_front() {
            for &ei in &adj[u] {
                let (_, a, b) = edges[ei];
                let w = if a == u { b } else { a };
                if !seen[w] {
                    seen[w] = true;
                    parent_edge[w] = ei;
                    parent_node[w] = u;
                    depth[w] = depth[u] + 1;
                    in_tree[ei] = true;
                    queue.push_back(w);
                }
            }
        }
    }
    let vn = |n: usize| g.node_v[n];
    let step = |a: usize, b: usize, ei: usize, parts: &mut Vec<(String, f64)>, sum: &mut f64| {
        let d = vn(a) - vn(b);
        parts.push((format!("{} ({}→{})", cname(&comps[edges[ei].0]), g.names[a], g.names[b]), d));
        *sum += d;
    };
    let mut loops = Vec::new();
    for (ei, (_, u, v)) in edges.iter().enumerate() {
        if in_tree[ei] || loops.len() >= max_loops {
            continue;
        }
        let mut parts = vec![];
        let mut sum = 0.0;
        step(*u, *v, ei, &mut parts, &mut sum);
        // put od v do u kroz stablo
        let (mut a, mut b) = (*v, *u);
        let mut down: Vec<(usize, usize, usize)> = vec![]; // (od, do, brid) dio puta od LCA prema u
        while a != b {
            if depth[a] >= depth[b] {
                if parent_node[a] == NONE {
                    break;
                }
                let p = parent_node[a];
                step(a, p, parent_edge[a], &mut parts, &mut sum);
                a = p;
            } else {
                if parent_node[b] == NONE {
                    break;
                }
                let p = parent_node[b];
                down.push((p, b, parent_edge[b]));
                b = p;
            }
        }
        for (x, y, e) in down.into_iter().rev() {
            step(x, y, e, &mut parts, &mut sum);
        }
        loops.push(LoopRow { parts, sum });
    }
    loops
}

// ---------- Millman ----------
pub struct MBranch {
    pub desc: String,
    pub e: f64,
    pub r: f64,
    pub i_out: Option<f64>,
}

pub struct MillmanRes {
    pub node: String,
    pub branches: Vec<MBranch>,
    pub v_formula: f64,
    pub v_sim: f64,
    pub note: String,
}

fn is_res(def: &str) -> bool {
    matches!(def, "r_metal" | "r_carbon" | "r_wire" | "r_smd" | "r_prec")
}

pub fn millman(comps: &[SComp], out: &Output, g: &Graph, node: usize) -> Result<MillmanRes, String> {
    if node == 0 || node >= g.names.len() {
        return Err("Odaberi čvor koji nije masa.".into());
    }
    // dopušteni elementi: otpornici, DC izvor napona, DC izvor struje
    let eligible = |c: &SComp| is_res(&c.def) || c.def == "vdc" || c.def == "idc";
    let mut elig_pins = vec![0usize; g.names.len()];
    let mut edges: Vec<(usize, usize, usize)> = vec![];
    for (ci, c) in comps.iter().enumerate() {
        if !eligible(c) {
            continue;
        }
        let (u, v) = (g.net_node[c.nets[0]], g.net_node[c.nets[1]]);
        if u == NONE || v == NONE {
            continue;
        }
        edges.push((ci, u, v));
        if u != 0 {
            elig_pins[u] += 1;
        }
        if v != 0 {
            elig_pins[v] += 1;
        }
    }
    if g.pins_total[node] != elig_pins[node] {
        return Err(format!(
            "Na čvor {} priključeni su elementi koji nisu otpornici ni DC izvori (npr. dioda, kondenzator, tranzistor). Millmanov teorem vrijedi za paralelne grane s otpornicima i izvorima.",
            g.names[node]
        ));
    }
    let mut branches = vec![];
    for (ei0, (_, a0, b0)) in edges.iter().enumerate() {
        if *a0 != node && *b0 != node {
            continue;
        }
        let (mut cur, mut prev_edge) = (if *a0 == node { *b0 } else { *a0 }, ei0);
        let mut path = vec![(ei0, node, cur)];
        loop {
            if cur == 0 {
                break;
            }
            if cur == node {
                return Err("Grana se vraća u isti čvor.".into());
            }
            if g.pins_total[cur] == 2 && elig_pins[cur] == 2 {
                let next = edges.iter().position(|(_, a, b)| (*a == cur || *b == cur) && true).and_then(|_| {
                    edges.iter().enumerate().find(|(ei, (_, a, b))| *ei != prev_edge && (*a == cur || *b == cur)).map(|(ei, _)| ei)
                });
                let Some(ne) = next else { return Err("Prekinuta grana.".into()) };
                let (_, a, b) = edges[ne];
                let nxt = if a == cur { b } else { a };
                path.push((ne, cur, nxt));
                prev_edge = ne;
                cur = nxt;
            } else {
                return Err(format!("Grana od {} završava u čvoru koji nije masa (račva se). Millman traži paralelne grane prema masi.", g.names[node]));
            }
        }
        let (mut e, mut r, mut i_out, mut desc) = (0.0, 0.0, None::<f64>, vec![]);
        for (ei, a, _b) in &path {
            let c = &comps[edges[*ei].0];
            desc.push(cname(c));
            if is_res(&c.def) {
                let va = out.net_v[c.nets[0]] - out.net_v[c.nets[1]];
                let i = pin_i(out, c.id, 0);
                let rv = if i.abs() > 1e-15 { (va / i).abs() } else { c.p.get("resistance").and_then(|s| parse_val(s)).unwrap_or(0.0) };
                r += rv;
            } else if c.def == "vdc" {
                let ev = c.p.get("voltage").and_then(|s| parse_val(s)).unwrap_or(0.0);
                // pin 1 je +; prolaz od čvora a prema b: ako je + na strani a, pad je +E
                e += if g.net_node[c.nets[1]] == *a { ev } else { -ev };
            } else {
                let iv = c.p.get("current").and_then(|s| parse_val(s)).unwrap_or(0.0);
                if i_out.is_some() {
                    return Err("Grana s dva izvora struje u nizu nije dopuštena.".into());
                }
                i_out = Some(if g.net_node[c.nets[0]] == *a { iv } else { -iv });
            }
        }
        branches.push(MBranch { desc: desc.join(" + "), e, r, i_out });
    }
    if branches.is_empty() {
        return Err("Čvor nema priključenih grana.".into());
    }
    let (mut num, mut den, mut note) = (0.0, 0.0, String::new());
    let mut forced: Option<f64> = None;
    for b in &branches {
        if let Some(i) = b.i_out {
            num -= i;
        } else if b.r < 1e-9 {
            forced = Some(b.e);
            note = "Jedna grana je idealni izvor napona bez otpora pa on određuje napon čvora.".into();
        } else {
            num += b.e / b.r;
            den += 1.0 / b.r;
        }
    }
    let v_formula = if let Some(f) = forced {
        f
    } else if den > 0.0 {
        num / den
    } else {
        return Err("Nema otporničkih grana prema masi.".into());
    };
    Ok(MillmanRes { node: g.names[node].clone(), branches, v_formula, v_sim: g.node_v[node], note })
}

pub fn fmt_branch(b: &MBranch) -> String {
    match b.i_out {
        Some(i) => format!("{}: izvor struje, I = {}", b.desc, fmt_si(i, "A")),
        None => format!("{}: E = {}, R = {}", b.desc, fmt_si(b.e, "V"), fmt_si(b.r, "Ω")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim::{simulate, Analysis, Settings};
    use std::collections::HashMap;

    fn c(id: u32, def: &str, params: &[(&str, &str)], nets: &[usize], name: &str) -> SComp {
        let mut p: HashMap<String, String> = params.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        p.insert("__name".into(), name.into());
        SComp { id, def: def.into(), p, nets: nets.to_vec(), pins: vec![] }
    }
    fn ideal() -> Settings {
        Settings { ideal: true, temp_c: 27.0, ..Default::default() }
    }

    // dvije grane s izvorima + opterećenje: klasičan Millmanov primjer
    // N (mreža 1): V1(10 V)-R1(1k) , V2(5 V)-R2(2k) , RL(3k)
    fn millman_circuit() -> (Vec<SComp>, usize) {
        let comps = vec![
            c(1, "gnd", &[], &[0], "GND"),
            c(2, "vdc", &[("voltage", "10")], &[0, 2], "V1"), // − na masi, + na mreži 2
            c(3, "r_metal", &[("resistance", "1k")], &[2, 1], "R1"),
            c(4, "vdc", &[("voltage", "5")], &[0, 3], "V2"),
            c(5, "r_metal", &[("resistance", "2k")], &[3, 1], "R2"),
            c(6, "r_metal", &[("resistance", "3k")], &[1, 0], "RL"),
        ];
        (comps, 4)
    }

    #[test]
    fn millman_matches_simulation() {
        let (comps, nn) = millman_circuit();
        let out = simulate(&comps, nn, &ideal(), Analysis::Op).unwrap();
        let g = graph(&comps, nn, &out.net_v);
        // čvor kroz koji spajaju sve tri grane
        let node = g.net_node[1];
        let m = millman(&comps, &out, &g, node).unwrap();
        let expect = (10.0 / 1e3 + 5.0 / 2e3) / (1.0 / 1e3 + 1.0 / 2e3 + 1.0 / 3e3);
        assert!((m.v_formula - expect).abs() < 1e-9, "formula {} očekivano {}", m.v_formula, expect);
        assert!((m.v_formula - m.v_sim).abs() < 1e-6, "formula {} simulacija {}", m.v_formula, m.v_sim);
        assert_eq!(m.branches.len(), 3);
    }

    #[test]
    fn millman_with_current_source_and_reversed_source() {
        // V2 okrenut (+ na masi): napon grane je -5 V
        let comps = vec![
            c(1, "gnd", &[], &[0], "GND"),
            c(2, "vdc", &[("voltage", "10")], &[0, 2], "V1"),
            c(3, "r_metal", &[("resistance", "1k")], &[2, 1], "R1"),
            c(4, "vdc", &[("voltage", "5")], &[3, 0], "V2"),
            c(5, "r_metal", &[("resistance", "2k")], &[3, 1], "R2"),
            c(6, "idc", &[("current", "1m")], &[1, 0], "I1"), // odvodi 1 mA iz čvora
            c(7, "r_metal", &[("resistance", "4k")], &[1, 0], "RL"),
        ];
        let out = simulate(&comps, 4, &ideal(), Analysis::Op).unwrap();
        let g = graph(&comps, 4, &out.net_v);
        let m = millman(&comps, &out, &g, g.net_node[1]).unwrap();
        assert!((m.v_formula - m.v_sim).abs() < 1e-6, "formula {} simulacija {}", m.v_formula, m.v_sim);
    }

    #[test]
    fn millman_rejects_diode() {
        let comps = vec![
            c(1, "gnd", &[], &[0], "GND"),
            c(2, "vdc", &[("voltage", "5")], &[0, 1], "V1"),
            c(3, "r_metal", &[("resistance", "1k")], &[1, 2], "R1"),
            c(4, "d_std", &[("model", "1N4148")], &[2, 0], "D1"),
        ];
        let out = simulate(&comps, 3, &ideal(), Analysis::Op).unwrap();
        let g = graph(&comps, 3, &out.net_v);
        assert!(millman(&comps, &out, &g, g.net_node[2]).is_err());
    }

    #[test]
    fn kcl_and_kvl_hold() {
        let (comps, nn) = millman_circuit();
        let out = simulate(&comps, nn, &ideal(), Analysis::Op).unwrap();
        let g = graph(&comps, nn, &out.net_v);
        for r in kcl(&comps, &out, &g) {
            assert!(r.balanced(), "KCL u čvoru {}: suma {}", r.name, r.sum);
        }
        let loops = kvl(&comps, &g, 20);
        // 4 grane-elementa spojenih u 2 petlje + dodatne: broj petlji = E - N + 1
        assert!(loops.len() >= 2, "petlji: {}", loops.len());
        for l in &loops {
            assert!(l.sum.abs() < 1e-9, "KVL suma {}", l.sum);
            assert!(l.parts.len() >= 2);
        }
        let el = elements(&comps, &out);
        let p_sum: f64 = el.iter().map(|e| e.p).sum();
        assert!(p_sum.abs() < 1e-9, "zbroj snaga (Tellegen) {}", p_sum);
    }
}
