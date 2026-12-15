//! Biblioteka komponenti. Svaka komponenta je podatak: pinovi, parametri i crtež.
use std::f32::consts::PI;

pub type P = (f32, f32);

#[derive(Clone)]
pub enum Prim {
    Line(P, P),
    Poly(Vec<P>, bool), // točke, zatvoreno
    Fill(Vec<P>),       // popunjen trokut (strelice)
    Circle(P, f32),
    Rect(P, P),         // min, max
    Text(P, String, f32), // središte, tekst, veličina
}

#[derive(Clone)]
pub struct ParamDef {
    pub key: &'static str,
    pub label: &'static str,
    pub def: String,
    pub unit: &'static str,
    pub options: Vec<&'static str>,
}

#[derive(Clone)]
pub struct PinDef {
    pub x: f32,
    pub y: f32,
    pub name: &'static str,
}

#[derive(Clone)]
pub struct Def {
    pub id: &'static str,
    pub name: &'static str,
    pub cat: &'static str,
    pub prefix: &'static str,
    pub pins: Vec<PinDef>,
    pub params: Vec<ParamDef>,
    pub show: Option<&'static str>,
    pub bbox: Option<(f32, f32, f32, f32)>, // x, y, w, h
    pub shapes: Vec<Prim>,
}

impl Def {
    /// Okvir za označavanje i klik: (x0, y0, x1, y1)
    pub fn bounds(&self) -> (f32, f32, f32, f32) {
        if let Some((x, y, w, h)) = self.bbox {
            return (x, y, x + w, y + h);
        }
        let xs = self.pins.iter().map(|p| p.x);
        let ys = self.pins.iter().map(|p| p.y);
        let x0 = xs.clone().fold(f32::MAX, f32::min) - 14.0;
        let x1 = xs.fold(f32::MIN, f32::max) + 14.0;
        let y0 = ys.clone().fold(f32::MAX, f32::min) - 14.0;
        let y1 = ys.fold(f32::MIN, f32::max) + 14.0;
        (x0, y0, x1, y1)
    }
}

// ---------- pomoćne funkcije ----------
fn p(key: &'static str, label: &'static str, def: &str, unit: &'static str) -> ParamDef {
    ParamDef { key, label, def: def.to_string(), unit, options: vec![] }
}
fn po(key: &'static str, label: &'static str, def: &str, unit: &'static str, options: &[&'static str]) -> ParamDef {
    ParamDef { key, label, def: def.to_string(), unit, options: options.to_vec() }
}
fn pin(x: f32, y: f32, name: &'static str) -> PinDef {
    PinDef { x, y, name }
}
fn two(a: &'static str, b: &'static str) -> Vec<PinDef> {
    vec![pin(-40.0, 0.0, a), pin(40.0, 0.0, b)]
}
fn ln(a: P, b: P) -> Prim {
    Prim::Line(a, b)
}
fn poly(pts: &[P]) -> Prim {
    Prim::Poly(pts.to_vec(), false)
}
fn polyc(pts: &[P]) -> Prim {
    Prim::Poly(pts.to_vec(), true)
}
fn fill(pts: &[P]) -> Prim {
    Prim::Fill(pts.to_vec())
}
fn text(x: f32, y: f32, s: &str, size: f32) -> Prim {
    Prim::Text((x, y), s.to_string(), size)
}
fn leads(a: f32) -> Vec<Prim> {
    vec![ln((-40.0, 0.0), (-a, 0.0)), ln((a, 0.0), (40.0, 0.0))]
}
fn quad(p0: P, c: P, p2: P, n: usize) -> Vec<P> {
    (0..=n)
        .map(|i| {
            let t = i as f32 / n as f32;
            let u = 1.0 - t;
            (u * u * p0.0 + 2.0 * u * t * c.0 + t * t * p2.0, u * u * p0.1 + 2.0 * u * t * c.1 + t * t * p2.1)
        })
        .collect()
}
fn wave(x0: f32, x1: f32, yc: f32, amp: f32, periods: f32) -> Vec<P> {
    let n = 40;
    (0..=n)
        .map(|i| {
            let t = i as f32 / n as f32;
            (x0 + (x1 - x0) * t, yc - amp * (2.0 * PI * periods * t).sin())
        })
        .collect()
}
fn cat(parts: Vec<Vec<Prim>>) -> Vec<Prim> {
    parts.into_iter().flatten().collect()
}

const TOL: &[&str] = &["0.1", "0.5", "1", "2", "5", "10", "20"];
const POW: &[&str] = &["0.125", "0.25", "0.5", "1", "2", "5", "10"];

// ---------- otpornici ----------
fn res_sym() -> Vec<Prim> {
    let mut v = leads(25.0);
    v.push(Prim::Rect((-25.0, -8.0), (25.0, 8.0)));
    v
}

fn resistor(id: &'static str, name: &'static str, tc: &str, tol: &str, power: &str) -> Def {
    Def {
        id, name, cat: "Otpornici", prefix: "R", pins: two("A", "B"), show: Some("resistance"), bbox: None,
        params: vec![
            p("resistance", "Otpor", "1k", "Ω"),
            po("tol", "Tolerancija", tol, "%", TOL),
            po("power", "Nazivna snaga", power, "W", POW),
            p("tc", "Temp. koeficijent", tc, "ppm/°C"),
        ],
        shapes: res_sym(),
    }
}

fn thermistor(id: &'static str, name: &'static str, sign: &str, r25: &str, k_label: &'static str, k_key: &'static str, k: &str, k_unit: &'static str, tol: &str) -> Def {
    Def {
        id, name, cat: "Otpornici", prefix: "RT", pins: two("A", "B"), show: Some("r25"),
        bbox: Some((-45.0, -22.0, 90.0, 44.0)),
        params: vec![
            p("r25", "Otpor na 25 °C", r25, "Ω"),
            p(k_key, k_label, k, k_unit),
            po("tol", "Tolerancija", tol, "%", TOL),
            po("power", "Nazivna snaga", "0.25", "W", POW),
            p("temp", "Temperatura", "25", "°C"),
        ],
        shapes: cat(vec![
            res_sym(),
            vec![ln((-20.0, 14.0), (20.0, -14.0)), text(-27.0, -16.0, &format!("{sign}t°"), 11.0)],
        ]),
    }
}

// ---------- kondenzatori ----------
fn capacitor(id: &'static str, name: &'static str, pol: bool, c: &str, v: &str, tol: &str, esr: &str, diel: &[&'static str]) -> Def {
    let mut shapes = leads(5.0);
    shapes.push(ln((-5.0, -14.0), (-5.0, 14.0)));
    if pol {
        shapes.push(Prim::Poly(quad((5.0, -14.0), (13.0, 0.0), (5.0, 14.0), 10), false));
        shapes.push(text(-18.0, -13.0, "+", 14.0));
    } else {
        shapes.push(ln((5.0, -14.0), (5.0, 14.0)));
    }
    let mut params = vec![
        p("cap", "Kapacitet", c, "F"),
        p("volt", "Nazivni napon", v, "V"),
        po("tol", "Tolerancija", tol, "%", TOL),
        p("esr", "ESR", esr, "Ω"),
    ];
    if !diel.is_empty() {
        params.push(po("diel", "Dielektrik", diel[0], "", diel));
    }
    Def {
        id, name, cat: "Kondenzatori", prefix: "C",
        pins: if pol { two("+", "−") } else { two("A", "B") },
        params, show: Some("cap"), bbox: None, shapes,
    }
}

// ---------- zavojnice ----------
fn inductor(id: &'static str, name: &'static str, l: &str, isat: &str, tol: &str) -> Def {
    let mut shapes = vec![ln((-40.0, 0.0), (-25.0, 0.0)), ln((25.0, 0.0), (40.0, 0.0))];
    for i in 0..4 {
        let cx = -25.0 + 6.25 + 12.5 * i as f32;
        let pts: Vec<P> = (0..=12)
            .map(|t| {
                let a = PI - PI * t as f32 / 12.0;
                (cx + 6.25 * a.cos(), -6.25 * a.sin())
            })
            .collect();
        shapes.push(Prim::Poly(pts, false));
    }
    Def {
        id, name, cat: "Zavojnice", prefix: "L", pins: two("A", "B"), show: Some("ind"),
        bbox: Some((-45.0, -14.0, 90.0, 22.0)),
        params: vec![
            p("ind", "Induktivitet", l, "H"),
            p("dcr", "DC otpor (DCR)", "0.1", "Ω"),
            p("isat", "Struja zasićenja", isat, "A"),
            po("tol", "Tolerancija", tol, "%", TOL),
        ],
        shapes,
    }
}

// ---------- izvori ----------
fn source(id: &'static str, name: &'static str, prefix: &'static str, pins: Vec<PinDef>, show: &'static str, params: Vec<ParamDef>, inner: Vec<Prim>) -> Def {
    let mut shapes = leads(15.0);
    shapes.push(Prim::Circle((0.0, 0.0), 15.0));
    shapes.extend(inner);
    Def { id, name, cat: "Izvori", prefix, pins, params, show: Some(show), bbox: None, shapes }
}

// ---------- poluvodiči ----------
fn diode(id: &'static str, name: &'static str, models: &[&'static str], bar: Vec<Prim>, extra: Vec<Prim>) -> Def {
    let has_extra = !extra.is_empty();
    Def {
        id, name, cat: "Poluvodiči", prefix: "D", pins: two("A", "K"), show: Some("model"),
        bbox: if has_extra { Some((-45.0, -30.0, 90.0, 56.0)) } else { None },
        params: vec![po("model", "Model", models[0], "", models)],
        shapes: cat(vec![leads(10.0), vec![polyc(&[(-10.0, -12.0), (-10.0, 12.0), (10.0, 0.0)])], bar, extra]),
    }
}

fn bjt(id: &'static str, name: &'static str, pnp: bool, models: &[&'static str]) -> Def {
    let arrow = if pnp {
        fill(&[(-4.0, 12.0), (2.1, 20.9), (6.5, 14.2)])
    } else {
        fill(&[(15.5, 25.0), (5.0, 22.8), (9.4, 16.2)])
    };
    Def {
        id, name, cat: "Poluvodiči", prefix: "Q",
        pins: vec![pin(-40.0, 0.0, "B"), pin(20.0, -40.0, "C"), pin(20.0, 40.0, "E")],
        show: Some("model"), bbox: Some((-45.0, -44.0, 70.0, 88.0)),
        params: vec![po("model", "Model", models[0], "", models)],
        shapes: vec![
            ln((-40.0, 0.0), (-10.0, 0.0)),
            ln((-10.0, -20.0), (-10.0, 20.0)),
            poly(&[(-10.0, -8.0), (20.0, -28.0), (20.0, -40.0)]),
            poly(&[(-10.0, 8.0), (20.0, 28.0), (20.0, 40.0)]),
            arrow,
        ],
    }
}

fn mosfet(id: &'static str, name: &'static str, pmos: bool, models: &[&'static str]) -> Def {
    let arrow = if pmos {
        fill(&[(1.0, 0.0), (-6.0, -3.0), (-6.0, 3.0)])
    } else {
        fill(&[(-6.0, 0.0), (1.0, -3.0), (1.0, 3.0)])
    };
    Def {
        id, name, cat: "Poluvodiči", prefix: "Q",
        pins: vec![pin(-40.0, 0.0, "G"), pin(20.0, -40.0, "D"), pin(20.0, 40.0, "S")],
        show: Some("model"), bbox: Some((-45.0, -44.0, 70.0, 88.0)),
        params: vec![po("model", "Model", models[0], "", models)],
        shapes: vec![
            ln((-40.0, 0.0), (-14.0, 0.0)),
            ln((-14.0, -14.0), (-14.0, 14.0)),
            ln((-6.0, -18.0), (-6.0, -10.0)),
            ln((-6.0, -4.0), (-6.0, 4.0)),
            ln((-6.0, 10.0), (-6.0, 18.0)),
            poly(&[(-6.0, -14.0), (20.0, -14.0), (20.0, -40.0)]),
            poly(&[(-6.0, 14.0), (20.0, 14.0), (20.0, 40.0)]),
            poly(&[(-6.0, 0.0), (20.0, 0.0), (20.0, 14.0)]),
            arrow,
        ],
    }
}

// ---------- pojačala ----------
fn amp(id: &'static str, name: &'static str, models: &[&'static str], gain: bool) -> Def {
    let mut params = vec![po("model", "Model", models[0], "", models)];
    if gain {
        params.push(p("a0", "Pojačanje otvorene petlje", "100k", ""));
        params.push(p("gbw", "GBW", "1M", "Hz"));
    }
    Def {
        id, name, cat: "Pojačala", prefix: "U",
        pins: vec![pin(-40.0, -20.0, "IN−"), pin(-40.0, 20.0, "IN+"), pin(60.0, 0.0, "OUT"), pin(0.0, -40.0, "V+"), pin(0.0, 40.0, "V−")],
        show: Some("model"), bbox: Some((-45.0, -44.0, 110.0, 88.0)), params,
        shapes: vec![
            polyc(&[(-30.0, -40.0), (-30.0, 40.0), (50.0, 0.0)]),
            ln((-40.0, -20.0), (-30.0, -20.0)),
            ln((-40.0, 20.0), (-30.0, 20.0)),
            ln((50.0, 0.0), (60.0, 0.0)),
            ln((0.0, -40.0), (0.0, -25.0)),
            ln((0.0, 40.0), (0.0, 25.0)),
            text(-22.0, -21.0, "−", 14.0),
            text(-22.0, 19.0, "+", 14.0),
        ],
    }
}

// ---------- instrumenti ----------
fn meter(id: &'static str, name: &'static str, prefix: &'static str, letter: &str, last: ParamDef) -> Def {
    let mut shapes = leads(15.0);
    shapes.push(Prim::Circle((0.0, 0.0), 15.0));
    shapes.push(text(0.0, 0.0, letter, 14.0));
    Def {
        id, name, cat: "Instrumenti", prefix, pins: two("+", "−"), show: None, bbox: None,
        params: vec![po("mode", "Način", "DC", "", &["DC", "AC (RMS)"]), last],
        shapes,
    }
}

/// Cijela biblioteka, redoslijed = redoslijed u izborniku.
pub fn library() -> Vec<Def> {
    let mut v: Vec<Def> = Vec::new();

    // Otpornici
    v.push(resistor("r_metal", "Otpornik, metalni film", "50", "1", "0.25"));
    v.push(resistor("r_carbon", "Otpornik, ugljični film", "500", "5", "0.25"));
    v.push(resistor("r_wire", "Otpornik, žičani (snažni)", "20", "5", "5"));
    v.push(resistor("r_smd", "Otpornik, SMD debeli film", "100", "1", "0.125"));
    v.push(resistor("r_prec", "Otpornik, precizni", "5", "0.1", "0.25"));
    v.push(Def {
        id: "pot", name: "Potenciometar", cat: "Otpornici", prefix: "RV", show: Some("resistance"),
        pins: vec![pin(-40.0, 0.0, "A"), pin(40.0, 0.0, "B"), pin(0.0, -40.0, "W")],
        bbox: Some((-45.0, -44.0, 90.0, 56.0)),
        params: vec![
            p("resistance", "Ukupni otpor", "10k", "Ω"),
            p("pos", "Položaj klizača", "50", "%"),
            po("taper", "Karakteristika", "Linearna", "", &["Linearna", "Logaritamska"]),
            po("tol", "Tolerancija", "20", "%", TOL),
            po("power", "Nazivna snaga", "0.25", "W", POW),
        ],
        shapes: cat(vec![res_sym(), vec![ln((0.0, -40.0), (0.0, -16.0)), fill(&[(0.0, -8.0), (-4.0, -16.0), (4.0, -16.0)])]]),
    });
    v.push(thermistor("ntc", "Termistor NTC", "−", "10k", "Beta konstanta", "beta", "3950", "K", "1"));
    v.push(thermistor("ptc", "Termistor PTC", "+", "100", "Temp. koeficijent", "alpha", "0.4", "%/°C", "5"));
    v.push(Def {
        id: "ldr", name: "Fotootpornik (LDR)", cat: "Otpornici", prefix: "LDR", show: Some("rlight"), pins: two("A", "B"),
        bbox: Some((-45.0, -38.0, 90.0, 50.0)),
        params: vec![
            p("rdark", "Otpor u mraku", "1M", "Ω"),
            p("rlight", "Otpor na 10 lux", "10k", "Ω"),
            p("lux", "Osvjetljenje", "100", "lux"),
        ],
        shapes: cat(vec![res_sym(), vec![ln((-14.0, -34.0), (-4.0, -20.0)), ln((-4.0, -34.0), (6.0, -20.0))]]),
    });

    // Kondenzatori
    v.push(capacitor("c_c0g", "Keramički C0G/NP0", false, "10n", "50", "5", "0.01", &["C0G", "X7R", "X5R", "Y5V"]));
    v.push(capacitor("c_x7r", "Keramički X7R", false, "100n", "50", "10", "0.05", &["X7R", "C0G", "X5R", "Y5V"]));
    v.push(capacitor("c_film", "Folijski (poliester)", false, "100n", "100", "5", "0.02", &[]));
    v.push(capacitor("c_elec", "Elektrolitski (Al)", true, "100u", "25", "20", "0.5", &[]));
    v.push(capacitor("c_tant", "Tantalski", true, "10u", "16", "10", "1", &[]));

    // Zavojnice
    v.push(inductor("l_air", "Zavojnica, zračna", "10u", "10", "5"));
    v.push(inductor("l_ferrite", "Zavojnica, feritna jezgra", "10m", "1", "10"));

    // Izvori
    v.push(source(
        "vdc", "Izvor napona (DC)", "V", two("−", "+"), "voltage",
        vec![p("voltage", "Napon", "5", "V"), p("rint", "Unutarnji otpor", "0", "Ω")],
        vec![text(8.0, 0.0, "+", 14.0), text(-9.0, 0.0, "−", 14.0)],
    ));
    v.push(source(
        "vac", "Izvor napona (sinus)", "V", two("−", "+"), "amp",
        vec![p("amp", "Amplituda", "5", "V"), p("freq", "Frekvencija", "1k", "Hz"), p("offset", "DC pomak", "0", "V"), p("phase", "Faza", "0", "°")],
        vec![Prim::Poly(wave(-9.0, 9.0, 0.0, 5.0, 1.0), false)],
    ));
    v.push(source(
        "vpulse", "Izvor napona (pravokutni)", "V", two("−", "+"), "v2",
        vec![
            p("v1", "Niska razina", "0", "V"),
            p("v2", "Visoka razina", "5", "V"),
            p("freq", "Frekvencija", "1k", "Hz"),
            p("duty", "Faktor vođenja", "50", "%"),
            p("tr", "Vrijeme porasta", "1n", "s"),
        ],
        vec![poly(&[(-9.0, 6.0), (-9.0, -6.0), (0.0, -6.0), (0.0, 6.0), (9.0, 6.0)])],
    ));
    v.push(source(
        "idc", "Izvor struje (DC)", "I", two("A", "B"), "current",
        vec![p("current", "Struja", "1m", "A")],
        vec![ln((-8.0, 0.0), (8.0, 0.0)), fill(&[(9.0, 0.0), (3.0, -4.0), (3.0, 4.0)])],
    ));
    v.push(Def {
        id: "gnd", name: "Masa (GND)", cat: "Izvori", prefix: "GND", show: None,
        pins: vec![pin(0.0, 0.0, "GND")], bbox: Some((-16.0, -6.0, 32.0, 34.0)), params: vec![],
        shapes: vec![
            ln((0.0, 0.0), (0.0, 10.0)),
            ln((-14.0, 10.0), (14.0, 10.0)),
            ln((-9.0, 16.0), (9.0, 16.0)),
            ln((-4.0, 22.0), (4.0, 22.0)),
        ],
    });

    // Poluvodiči
    v.push(diode("d_std", "Dioda", &["1N4148", "1N4007", "1N4001"], vec![ln((10.0, -12.0), (10.0, 12.0))], vec![]));
    v.push(diode(
        "d_schottky", "Schottky dioda", &["1N5819", "1N5817", "BAT54"],
        vec![poly(&[(5.0, -8.0), (5.0, -12.0), (10.0, -12.0), (10.0, 12.0), (15.0, 12.0), (15.0, 8.0)])], vec![],
    ));
    v.push(diode(
        "d_zener", "Zener dioda", &["1N4733 (5.1V)", "1N4742 (12V)", "1N4728 (3.3V)"],
        vec![poly(&[(5.0, -16.0), (10.0, -12.0), (10.0, 12.0), (15.0, 16.0)])], vec![],
    ));
    v.push(diode(
        "d_led", "LED", &["Crvena", "Zelena", "Plava", "Bijela"],
        vec![ln((10.0, -12.0), (10.0, 12.0))],
        vec![ln((-2.0, -16.0), (8.0, -26.0)), ln((6.0, -12.0), (16.0, -22.0))],
    ));
    v.push(bjt("q_npn", "Tranzistor NPN (BJT)", false, &["2N2222", "BC547", "2N3904"]));
    v.push(bjt("q_pnp", "Tranzistor PNP (BJT)", true, &["2N2907", "BC557", "2N3906"]));
    v.push(mosfet("q_nmos", "MOSFET N-kanalni", false, &["2N7000", "IRF540", "BS170"]));
    v.push(mosfet("q_pmos", "MOSFET P-kanalni", true, &["IRF9540", "BS250", "IRF4905"]));

    // Pojačala
    v.push(amp("opamp", "Operacijsko pojačalo", &["Idealni", "LM741", "TL072", "LM358", "NE5532"], true));
    v.push(amp("comp", "Komparator", &["LM311", "LM339", "LM393"], false));

    // Instrumenti
    v.push(meter("voltmeter", "Voltmetar", "VM", "V", p("rin", "Ulazni otpor", "10M", "Ω")));
    v.push(meter("ammeter", "Ampermetar", "AM", "A", p("rshunt", "Unutarnji otpor", "1n", "Ω")));
    v.push(Def {
        id: "dmm", name: "Multimetar", cat: "Instrumenti", prefix: "XMM", pins: two("+", "−"), show: None,
        bbox: Some((-45.0, -26.0, 90.0, 52.0)),
        params: vec![
            po("mode", "Mjerenje", "Napon DC", "", &["Napon DC", "Napon AC", "Struja DC", "Struja AC", "Otpor"]),
            p("rin", "Ulazni otpor (napon)", "10M", "Ω"),
            p("rshunt", "Otpor shunta (struja)", "1n", "Ω"),
        ],
        shapes: cat(vec![
            leads(25.0),
            vec![
                Prim::Rect((-25.0, -20.0), (25.0, 20.0)),
                Prim::Rect((-19.0, -14.0), (19.0, 0.0)),
                text(0.0, -7.0, "0.00", 10.0),
                text(0.0, 11.0, "DMM", 9.0),
            ],
        ]),
    });
    v.push(Def {
        id: "scope", name: "Osciloskop (2 kanala)", cat: "Instrumenti", prefix: "XSC", show: None,
        pins: vec![pin(-40.0, -20.0, "Kanal A"), pin(-40.0, 20.0, "Kanal B"), pin(0.0, 40.0, "GND")],
        bbox: Some((-45.0, -34.0, 90.0, 80.0)),
        params: vec![
            p("tdiv", "Vremenska baza", "1m", "s/div"),
            p("adiv", "Kanal A", "1", "V/div"),
            p("bdiv", "Kanal B", "1", "V/div"),
            p("trig", "Razina okidanja", "0", "V"),
            po("coupling", "Vezanje", "DC", "", &["DC", "AC"]),
            p("delay", "Odgoda početka", "0", "s"),
            p("apos", "Položaj kanala A", "0", "pod."),
            p("bpos", "Položaj kanala B", "0", "pod."),
            po("trig_src", "Izvor okidanja", "A", "", &["A", "B"]),
            po("trig_edge", "Brid okidanja", "Uzlazni", "", &["Uzlazni", "Silazni"]),
        ],
        shapes: vec![
            ln((-40.0, -20.0), (-30.0, -20.0)),
            ln((-40.0, 20.0), (-30.0, 20.0)),
            ln((0.0, 30.0), (0.0, 40.0)),
            Prim::Rect((-30.0, -30.0), (30.0, 30.0)),
            Prim::Rect((-22.0, -24.0), (22.0, 8.0)),
            Prim::Poly(wave(-20.0, 20.0, -8.0, 6.0, 3.0), false),
            text(-26.0, -25.0, "A", 8.0),
            text(-26.0, 25.0, "B", 8.0),
        ],
    });
    v.push(Def {
        id: "funcgen", name: "Funkcijski generator", cat: "Instrumenti", prefix: "XFG", pins: two("GND", "OUT"), show: None,
        bbox: Some((-45.0, -26.0, 90.0, 52.0)),
        params: vec![
            po("wave", "Valni oblik", "Sinus", "", &["Sinus", "Pravokutni", "Trokutasti"]),
            p("freq", "Frekvencija", "1k", "Hz"),
            p("amp", "Amplituda", "1", "V"),
            p("offset", "DC pomak", "0", "V"),
            p("duty", "Faktor vođenja", "50", "%"),
        ],
        shapes: cat(vec![
            leads(25.0),
            vec![Prim::Rect((-25.0, -18.0), (25.0, 18.0)), Prim::Poly(wave(-17.0, 17.0, 0.0, 8.0, 2.0), false)],
        ]),
    });

    // Sklopke
    v.push(Def {
        id: "sw", name: "Sklopka (SPST)", cat: "Sklopke", prefix: "S", pins: two("A", "B"), show: Some("state"),
        bbox: Some((-45.0, -22.0, 90.0, 34.0)),
        params: vec![po("state", "Stanje", "Otvorena", "", &["Otvorena", "Zatvorena"])],
        shapes: cat(vec![
            leads(15.0),
            vec![Prim::Circle((-15.0, 0.0), 3.0), Prim::Circle((15.0, 0.0), 3.0), ln((-15.0, 0.0), (12.0, -16.0))],
        ]),
    });

    add_thermal(&mut v);
    v
}

pub const CATEGORIES: &[&str] = &["Otpornici", "Kondenzatori", "Zavojnice", "Izvori", "Poluvodiči", "Pojačala", "Instrumenti", "Sklopke"];

/// ANSI (američki) simboli: otpornik kao cik-cak umjesto pravokutnika (IEC).
pub fn ansi_shapes(d: &Def) -> Option<Vec<Prim>> {
    if d.cat != "Otpornici" {
        return None;
    }
    let mut changed = false;
    let v: Vec<Prim> = d
        .shapes
        .iter()
        .map(|s| match s {
            Prim::Rect(a, b) if (a.0 + 25.0).abs() < 0.1 && (b.0 - 25.0).abs() < 0.1 && (a.1 + 8.0).abs() < 0.1 => {
                changed = true;
                Prim::Poly(
                    vec![(-25.0, 0.0), (-20.0, -8.0), (-12.0, 8.0), (-4.0, -8.0), (4.0, 8.0), (12.0, -8.0), (20.0, 8.0), (25.0, 0.0)],
                    false,
                )
            }
            other => other.clone(),
        })
        .collect();
    if changed {
        Some(v)
    } else {
        None
    }
}


/// Toplinski parametri svake komponente: (Rθ [K/W], Cθ [J/K], najviša temperatura [°C], ponašanje pri kvaru).
fn add_thermal(v: &mut Vec<Def>) {
    const OPEN: &str = "Otvoreni krug";
    const SHORT: &str = "Kratki spoj";
    for d in v.iter_mut() {
        let t: Option<(&str, &str, &str, &str)> = match d.id {
            "r_metal" => Some(("280", "0.1", "155", OPEN)),
            "r_carbon" => Some(("300", "0.1", "155", OPEN)),
            "r_wire" => Some(("15", "4", "250", OPEN)),
            "r_smd" => Some(("400", "0.03", "155", OPEN)),
            "r_prec" => Some(("280", "0.1", "125", OPEN)),
            "pot" => Some(("200", "0.5", "100", OPEN)),
            "ntc" | "ptc" => Some(("350", "0.05", "125", OPEN)),
            "ldr" => Some(("400", "0.05", "75", OPEN)),
            "c_c0g" | "c_x7r" => Some(("150", "0.05", "125", OPEN)),
            "c_film" => Some(("120", "0.3", "85", OPEN)),
            "c_elec" => Some(("35", "2", "105", OPEN)),
            "c_tant" => Some(("80", "0.3", "125", SHORT)),
            "l_air" | "l_ferrite" => Some(("40", "1.5", "130", OPEN)),
            "d_std" => Some(("350", "0.05", "175", SHORT)),
            "d_schottky" => Some(("100", "0.3", "125", SHORT)),
            "d_zener" => Some(("150", "0.2", "175", SHORT)),
            "d_led" => Some(("300", "0.04", "100", OPEN)),
            "q_npn" | "q_pnp" => Some(("200", "0.3", "150", SHORT)),
            "q_nmos" | "q_pmos" => Some(("62", "2.5", "175", SHORT)),
            _ => None,
        };
        if let Some((rth, cth, tmax, fail)) = t {
            d.params.push(p("rth", "Toplinski otpor (Rθ)", rth, "K/W"));
            d.params.push(p("cth", "Toplinski kapacitet", cth, "J/K"));
            d.params.push(p("tmax", "Maks. temperatura", tmax, "°C"));
            d.params.push(po("fail", "Pri pregrijavanju", fail, "", &["Samo upozorenje", OPEN, SHORT]));
        }
    }
}
