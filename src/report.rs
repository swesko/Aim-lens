//! Builds the HTML report: one self-contained file with inline SVG charts,
//! no scripts, no internet. Opens in any browser.

use crate::analysis::{Level, Settings, Summary, HEAD_30M_DEG};
use crate::games::sens_text;
use crate::calibrate::{format_sens, CalibrationRun, Confidence, StageWinner};

pub struct AimTestRow {
    pub mult: f64,
    pub hits: u32,
    pub misses: u32,
    pub avg_ms: f64,
    pub over_pct: f64,
}

const CSS: &str = r#"
:root{color-scheme:light;--bg:#f6f6f4;--surface-1:#ffffff;--text-primary:#191919;--text-secondary:#666666;--grid:#e4e4e4;
--s1:#257de0;--neutral:#c9c9c9;--good:#0aac23;--warn:#fbb315;--bad:#dc3c3d;--info:#257de0;
--d-3:#0f4a96;--d-2:#338ced;--d-1:#9dc8f7;--d0:#c9c9c9;--d1:#f5a3a3;--d2:#ec4647;--d3:#a32223}
@media (prefers-color-scheme:dark){:root{color-scheme:dark;--bg:#111111;--surface-1:#191919;--text-primary:#efefef;--text-secondary:#9c9c9c;--grid:#2c2c2c;
--s1:#338ced;--neutral:#555555;--info:#338ced;--d-3:#9dc8f7;--d-2:#338ced;--d-1:#1b64be;--d0:#555555;--d1:#a33a3a;--d2:#eb6263;--d3:#f5a3a3}}
*{box-sizing:border-box}body{margin:0;background:var(--bg);color:var(--text-primary);font:15px/1.5 "Segoe UI",system-ui,sans-serif}
main{max-width:980px;margin:0 auto;padding:28px 20px 60px}h1{font-size:26px;margin:0 0 4px}h2{font-size:19px;margin:34px 0 6px}
.sub{color:var(--text-secondary);margin:0 0 18px}.card{background:var(--surface-1);border-radius:12px;padding:18px 20px;margin:14px 0;box-shadow:0 1px 2px rgba(0,0,0,.06)}
.find{display:flex;gap:12px;padding:10px 0;border-bottom:1px solid var(--grid)}.find:last-child{border-bottom:0}
.badge{flex:0 0 auto;font-weight:600;font-size:12px;border-radius:999px;padding:2px 10px;height:22px;white-space:nowrap;color:#191919}
.b-good{background:var(--good);color:#fff}.b-watch{background:var(--warn)}.b-problem{background:var(--bad);color:#fff}.b-info{background:var(--neutral)}
.find h3{margin:0 0 2px;font-size:15px}.find p{margin:0;color:var(--text-secondary)}
.tiles{display:grid;grid-template-columns:repeat(auto-fit,minmax(200px,1fr));gap:12px}.tile{background:var(--surface-1);border-radius:12px;padding:14px 16px}
.tile .k{color:var(--text-secondary);font-size:13px}.tile .v{font-size:26px;font-weight:600;margin:2px 0}.tile .n{color:var(--text-secondary);font-size:13px}
.explain{color:var(--text-secondary);margin:4px 0 10px}svg{display:block;width:100%;height:auto}svg text{fill:var(--text-secondary);font:12px "Segoe UI",system-ui,sans-serif}
svg .lbl{fill:var(--text-primary);font-weight:600}.two{display:grid;grid-template-columns:1fr 1fr;gap:14px}@media (max-width:760px){.two{grid-template-columns:1fr}}
table{border-collapse:collapse;width:100%;font-size:14px}td,th{text-align:left;padding:6px 8px;border-bottom:1px solid var(--grid)}th{color:var(--text-secondary);font-weight:600}
details{margin-top:8px}summary{cursor:pointer;color:var(--text-secondary)}.note{font-size:13px;color:var(--text-secondary)}
"#;

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Vertical bars. `colors` are CSS variable names, one per bar.
fn bars(labels: &[&str], values: &[f64], colors: &[&str], unit: &str, tips: &[String]) -> String {
    if values.is_empty() || labels.len() < values.len() || tips.len() < values.len() || colors.is_empty() {
        return String::new();
    }
    let w = 900.0;
    let h = 260.0;
    let (l, r, t, b) = (40.0, 10.0, 22.0, 46.0);
    let maxv = nice(values.iter().cloned().fold(0.0, f64::max).max(1e-9) / 2.0) * 2.0;
    let n = values.len() as f64;
    let slot = (w - l - r) / n;
    let bw = (slot * 0.62).min(90.0);
    let mut s = format!(r#"<svg viewBox="0 0 {w} {h}" role="img">"#);
    // grid: 0, 50%, 100%
    for frac in [0.0, 0.5, 1.0] {
        let y = h - b - frac * (h - t - b);
        s += &format!(r#"<line x1="{l}" x2="{}" y1="{y:.1}" y2="{y:.1}" stroke="var(--grid)"/>"#, w - r);
        s += &format!(r#"<text x="{}" y="{:.1}" text-anchor="end">{:.0}{unit}</text>"#, l - 6.0, y + 4.0, maxv * frac);
    }
    for (i, v) in values.iter().enumerate() {
        let x = l + slot * i as f64 + (slot - bw) / 2.0;
        let bh = (v / maxv) * (h - t - b);
        let y = h - b - bh;
        let rr = 4.0f64.min(bh / 2.0);
        // rounded top, square base
        s += &format!(
            r#"<path d="M{x:.1},{:.1} L{x:.1},{:.1} Q{x:.1},{y:.1} {:.1},{y:.1} L{:.1},{y:.1} Q{:.1},{y:.1} {:.1},{:.1} L{:.1},{:.1} Z" fill="var({})"><title>{}</title></path>"#,
            h - b, y + rr, x + rr, x + bw - rr, x + bw, x + bw, y + rr, x + bw, h - b,
            colors[i.min(colors.len() - 1)], esc(&tips[i])
        );
        // invisible wider hit target for the tooltip
        s += &format!(r#"<rect x="{:.1}" y="{t}" width="{slot:.1}" height="{:.1}" fill="transparent"><title>{}</title></rect>"#, l + slot * i as f64, h - t - b, esc(&tips[i]));
        if *v > 0.0 {
            s += &format!(r#"<text class="lbl" x="{:.1}" y="{:.1}" text-anchor="middle">{:.0}{unit}</text>"#, x + bw / 2.0, y - 6.0, v);
        }
        let lab = labels[i];
        let parts: Vec<&str> = lab.split('|').collect();
        for (k, p) in parts.iter().enumerate() {
            s += &format!(r#"<text x="{:.1}" y="{:.1}" text-anchor="middle">{}</text>"#, x + bw / 2.0, h - b + 17.0 + 15.0 * k as f64, esc(p));
        }
    }
    s += "</svg>";
    s
}

/// One-series line chart over x, with a marked point and a dashed reference line.
fn line(xs: &[f64], ys: &[f64], x_fmt: &dyn Fn(f64) -> String, y_unit: &str, mark_x: f64, ref_y: Option<(f64, &str)>, tip: &dyn Fn(f64, f64) -> String) -> String {
    if xs.len() < 2 || ys.len() < xs.len() {
        return String::new();
    }
    let w = 440.0;
    let h = 240.0;
    let (l, r, t, b) = (46.0, 14.0, 16.0, 34.0);
    let mut ymax = ys.iter().cloned().fold(0.0, f64::max);
    if let Some((ry, _)) = ref_y {
        ymax = ymax.max(ry);
    }
    let ymax = nice(ymax * 1.05 / 4.0) * 4.0;
    let (x0, x1) = (xs[0], *xs.last().unwrap());
    let span = x1 - x0;
    if !span.is_finite() || span.abs() < 1e-12 {
        return String::new();
    }
    let px = |x: f64| l + (x - x0) / span * (w - l - r);
    let py = |y: f64| h - b - y / ymax * (h - t - b);
    let mut s = format!(r#"<svg viewBox="0 0 {w} {h}" role="img">"#);
    for k in 0..=4 {
        let v = ymax * k as f64 / 4.0;
        s += &format!(r#"<line x1="{l}" x2="{}" y1="{:.1}" y2="{:.1}" stroke="var(--grid)"/>"#, w - r, py(v), py(v));
        s += &format!(r#"<text x="{}" y="{:.1}" text-anchor="end">{}{y_unit}</text>"#, l - 6.0, py(v) + 4.0, fmt_num(v));
    }
    for (i, x) in xs.iter().enumerate() {
        if i % 2 == 0 {
            s += &format!(r#"<text x="{:.1}" y="{}" text-anchor="middle">{}</text>"#, px(*x), h - b + 18.0, esc(&x_fmt(*x)));
        }
    }
    if let Some((ry, lab)) = ref_y {
        s += &format!(r#"<line x1="{l}" x2="{}" y1="{:.1}" y2="{:.1}" stroke="var(--text-secondary)" stroke-dasharray="4 4"/>"#, w - r, py(ry), py(ry));
        s += &format!(r#"<text x="{}" y="{:.1}" text-anchor="end">{}</text>"#, w - r, py(ry) - 5.0, esc(lab));
    }
    let pts: Vec<String> = xs.iter().zip(ys).map(|(x, y)| format!("{:.1},{:.1}", px(*x), py(*y))).collect();
    s += &format!(r#"<polyline points="{}" fill="none" stroke="var(--s1)" stroke-width="2"/>"#, pts.join(" "));
    for (x, y) in xs.iter().zip(ys) {
        let is_mark = (x - mark_x).abs() < 1e-9;
        let rad = if is_mark { 6.0 } else { 4.0 };
        s += &format!(
            r#"<circle cx="{:.1}" cy="{:.1}" r="{rad}" fill="var({})" stroke="var(--surface-1)" stroke-width="2"/><circle cx="{:.1}" cy="{:.1}" r="12" fill="transparent"><title>{}</title></circle>"#,
            px(*x), py(*y), if is_mark { "--text-primary" } else { "--s1" }, px(*x), py(*y), esc(&tip(*x, *y))
        );
        if is_mark {
            s += &format!(r#"<text class="lbl" x="{:.1}" y="{:.1}" text-anchor="middle">now</text>"#, px(*x), py(*y) - 11.0);
        }
    }
    s += "</svg>";
    s
}

fn nice(v: f64) -> f64 {
    if v <= 0.0 {
        return 1.0;
    }
    let p = 10f64.powf(v.log10().floor());
    for m in [1.0, 2.0, 2.5, 5.0, 10.0] {
        if m * p >= v {
            return m * p;
        }
    }
    10.0 * p
}

fn fmt_num(v: f64) -> String {
    if v >= 10.0 || v == 0.0 {
        format!("{:.0}", v)
    } else {
        format!("{:.1}", v)
    }
}

fn badge(l: &Level) -> (&'static str, &'static str) {
    match l {
        Level::Good => ("b-good", "✓ Good"),
        Level::Watch => ("b-watch", "! Worth a look"),
        Level::Problem => ("b-problem", "✕ Likely cause"),
        Level::Info => ("b-info", "i Note"),
    }
}

fn pct(n: u64, total: u64) -> f64 {
    if total == 0 {
        0.0
    } else {
        n as f64 * 100.0 / total as f64
    }
}

#[allow(clippy::too_many_arguments)]
pub fn session_html(sm: &Summary, set: &Settings, game: &str, title: &str, started: &str, device: &str, history: &[Vec<String>], demo: bool) -> String {
    let mut h = String::new();
    h += &format!("<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><title>{}</title><style>{CSS}</style></head><body><main>", esc(title));
    h += &format!("<h1>{}</h1>", esc(title));
    let mins = sm.duration_s / 60.0;
    h += &format!(
        "<p class=\"sub\">{} · {} · {:.0} min recorded, {:.0} min of aiming · DPI {:.0}, sensitivity {} (about {:.1} cm for a full 360° turn){}</p>",
        esc(game), esc(started), mins, sm.aim_time_s / 60.0, set.dpi, sens_text(set.sens), set.cm_per_360(),
        if device.is_empty() { String::new() } else { format!(" · mouse: {}", esc(device)) }
    );
    if demo {
        h += "<div class=\"card\"><b>Demo report.</b> These numbers come from a simulated player, not from your mouse. Record a real session to see yours.</div>";
    }

    // findings
    h += "<h2>The short answer</h2><div class=\"card\">";
    for f in &sm.findings {
        let (cls, lab) = badge(&f.level);
        h += &format!("<div class=\"find\"><span class=\"badge {cls}\">{lab}</span><div><h3>{}</h3><p>{}</p></div></div>", esc(&f.title), esc(&f.text));
    }
    h += "</div>";

    // tiles
    let head_pct = sm.shake_deg / HEAD_30M_DEG * 100.0;
    h += "<div class=\"tiles\">";
    if sm.signal_throttled {
        if set.checked_hz > 0.0 {
            h += &format!("<div class=\"tile\"><div class=\"k\">Mouse signal (mouse check)</div><div class=\"v\">{:.0} Hz</div><div class=\"n\">{:.0}% of reports on time</div></div>", set.checked_hz, set.checked_steady);
        } else {
            h += "<div class=\"tile\"><div class=\"k\">Mouse signal</div><div class=\"v\">?</div><div class=\"n\">run Check mouse once</div></div>";
        }
    } else {
        h += &format!("<div class=\"tile\"><div class=\"k\">Mouse signal</div><div class=\"v\">{:.0} Hz</div><div class=\"n\">{:.0}% of reports on time</div></div>", sm.poll_hz_nominal, sm.poll_steady_pct);
    }
    h += &format!("<div class=\"tile\"><div class=\"k\">{}</div><div class=\"v\">{}</div><div class=\"n\">{:.0}% past, {:.0}% short, {:.0}% close</div></div>", if sm.flick_basis_shots { "Aimed flicks" } else { "Flicks found" }, sm.n_clean + sm.n_over + sm.n_under, sm.over_pct, sm.under_pct, sm.clean_pct);
    h += &format!("<div class=\"tile\"><div class=\"k\">Rounds fired (estimate)</div><div class=\"v\">{}</div><div class=\"n\">{} trigger pulls, {} of them held; about {:.0}% of pulls look like misses</div></div>", sm.rounds, sm.clicks, sm.holds, sm.probable_miss_pct);
    h += &format!("<div class=\"tile\"><div class=\"k\">Hand wobble in slow hip-fire aim</div><div class=\"v\">{:.2} mm</div><div class=\"n\">crosshair {:.2}°, {:.0}% of a head at 30 m</div></div>", sm.shake_mm, sm.shake_deg, head_pct);
    h += "</div>";

    // landing chart
    let lb = sm.landing_bins;
    let total: u64 = lb.iter().sum();
    let labels = ["far short|over 40%", "short|25-40%", "a bit short|8-25%", "on target|within 8%", "a bit past|8-25%", "past|25-40%", "far past|over 40%"];
    let vals: Vec<f64> = lb.iter().map(|&n| pct(n, total)).collect();
    let tips: Vec<String> = (0..7).map(|i| format!("{}: {} flicks ({:.0}%)", labels[i].replace('|', ", "), lb[i], vals[i])).collect();
    h += "<h2>Where your flicks first stop</h2><div class=\"card\">";
    h += "<p class=\"explain\">A flick is a fast turn towards something, followed by small fixes. This shows where the first stop landed compared with where you ended up. Bars on the right mean you went past and came back; that grows when the sensitivity is too high. Bars on the left mean you stopped short and pushed again; a little of that is normal for everyone.</p>";
    h += &bars(&labels, &vals, &["--d-3", "--d-2", "--d-1", "--d0", "--d1", "--d2", "--d3"], "%", &tips);
    h += &format!("<details><summary>Show as a table</summary><table><tr><th>First stop</th><th>Flicks</th><th>Share</th></tr>{}</table></details>",
        (0..7).map(|i| format!("<tr><td>{}</td><td>{}</td><td>{:.0}%</td></tr>", labels[i].replace('|', ", "), lb[i], vals[i])).collect::<String>());
    h += &format!(
        "<p class=\"note\">{} Typical flick {:.0}°, typical time to settle after it {:.0} ms. Left out: {} turns bigger than 45° (moving around the map) and {} flicks where you moved straight on to something else. Flicks done while aiming down sights: {} of the ones shown.</p>",
        if sm.flick_basis_shots {
            format!("These are the {} flicks followed within 0.6 s by a shot ({}) or by aiming down sights without a shot ({}), so they were aimed at someone.", sm.n_aimed_flicks, sm.n_aimed_flicks - sm.n_ads_only_flicks, sm.n_ads_only_flicks)
        } else {
            "Too few flicks were followed by a shot or by aiming down sights, so these are all flicks up to 45°.".to_string()
        },
        sm.median_flick_deg, sm.median_settle_ms, sm.n_big_turns, sm.n_unclear,
        sm.flicks.iter().filter(|f| f.ads && f.kind != crate::analysis::FlickKind::Unclear && f.size_deg <= 45.0 && (!sm.flick_basis_shots || f.aimed)).count()
    );
    h += "</div>";

    // sensitivity trade-off
    let mults: Vec<f64> = (0..13).map(|i| 0.7 + 0.05 * i as f64).collect();
    let dpc = set.deg_per_count();
    let shake_y: Vec<f64> = mults.iter().map(|m| sm.shake_deg * m / HEAD_30M_DEG * 100.0).collect();
    let travel_y: Vec<f64> = mults.iter().map(|m| 180.0 / (dpc * m * set.dpi.max(1.0)) * 2.54).collect();
    let sens_of = |m: f64| sens_text(set.sens * m);
    h += "<h2>What changing sensitivity would do</h2><div class=\"card\">";
    h += "<p class=\"explain\">Your hand always shakes a tiny bit, and your arm only has so much room. Lower sensitivity makes the shake smaller on screen but asks for more arm movement for a big turn. Higher sensitivity does the opposite. The dark dot is where you are now.</p><div class=\"two\"><div>";
    h += "<b>Hand shake on screen</b><br><span class=\"note\">as % of a head at 30 m (lower is steadier)</span>";
    if sm.shake_samples_ms > 0.0 {
        h += &line(&mults, &shake_y, &sens_of, "%", 1.0, Some((50.0, "half a head")), &|x, y| format!("Sensitivity {}: shake {:.0}% of a head", sens_of(x), y));
    } else {
        h += "<p class=\"note\">Not enough slow aiming recorded yet.</p>";
    }
    h += &format!("<p class=\"note\">Measured in hip fire while not shooting: your hand wobbles about {:.2} mm.{}</p>", sm.shake_mm,
        if sm.ads_samples_ms > 3000.0 { format!(" While aiming down sights it wobbles about {:.2} mm; the crosshair moves less then, because sights turn the view more slowly.", sm.ads_shake_mm) } else { String::new() });
    h += "</div><div><b>Mouse travel for a 180° turn</b><br><span class=\"note\">in cm (higher needs more arm)</span>";
    h += &line(&mults, &travel_y, &sens_of, " cm", 1.0, None, &|x, y| format!("Sensitivity {}: {:.1} cm for 180°", sens_of(x), y));
    h += "</div></div>";
    h += &format!("<details><summary>Show as a table</summary><table><tr><th>Sensitivity</th><th>Shake (% of a head)</th><th>cm for 180°</th></tr>{}</table></details>",
        mults.iter().enumerate().map(|(i, m)| format!("<tr><td>{}</td><td>{:.0}%</td><td>{:.1}</td></tr>", sens_of(*m), shake_y[i], travel_y[i])).collect::<String>());
    h += "</div>";

    // shots
    let c = sm.click_ctx;
    let ct: u64 = c.iter().sum();
    let clabels = ["crosshair|stopped", "following|a target", "still|flicking", "still|correcting"];
    let cvals: Vec<f64> = c.iter().map(|&n| pct(n, ct)).collect();
    let ctips: Vec<String> = (0..4).map(|i| format!("{}: {} trigger pulls ({:.0}%)", clabels[i].replace('|', " "), c[i], cvals[i])).collect();
    h += "<h2>What the crosshair was doing when you fired</h2><div class=\"card\">";
    h += "<p class=\"explain\">Aim Lens can't see hits in the game. It can see when you pressed the trigger and how the mouse moved around that moment; each press counts once here, held or not. Shots fired while still flicking or correcting miss far more often. A quick small nudge followed by another shot also usually means the first one missed.</p>";
    h += &bars(&clabels, &cvals, &["--s1", "--s1", "--d2", "--d1"], "%", &ctips);
    h += &format!(
        "<p class=\"note\">Held shots count as \"still correcting\" only on the chart: pulling onto a target and fighting recoil while you spray is normal, so only single shots count towards fired-while-moving. {} single shots, {} sprays (trigger held), {}. After {:.0}% of single shots you nudged and fired again. Side-to-side wobble while spraying: {:.1}° per second. Estimated misses: {:.0}% of trigger pulls (re-aims plus shots fired mid-flick; an estimate, not game data).</p>",
        sm.taps, sm.holds,
        if set.rpm > 0.0 { format!("about {} rounds in all at {:.0} rounds a minute", sm.rounds, set.rpm) } else { "counted as one round each because no fire rate is set".to_string() },
        sm.reaim_pct, sm.spray_side_dps, sm.probable_miss_pct
    );
    h += "</div>";

    // signal
    if sm.signal_throttled {
        h += "<h2>Is the mouse signal on time?</h2><div class=\"card\"><p class=\"explain\">While a game is in front, Windows hands background programs like Aim Lens the mouse in bundles, about 125 a second, so the game stays smooth. Nothing is lost: each bundle holds all the movement. But it means a recording can't show how often your mouse really reports. The mouse check (Check mouse in Aim Lens) measures that with Aim Lens in front.</p>";
        if set.checked_hz > 0.0 {
            h += &format!("<p class=\"note\">Last mouse check: about {:.0} Hz, {:.0}% of reports on time.</p>", set.checked_hz, set.checked_steady);
        } else {
            h += "<p class=\"note\">No mouse check yet.</p>";
        }
        h += "</div>";
    } else {
        let ib = sm.interval_bins;
        let it: u64 = ib.iter().sum();
        let ilabels = ["much early|under 0.5x", "early|0.5-0.9x", "on time|0.9-1.1x", "a bit late|1.1-1.5x", "late|1.5-2.5x", "gap|over 2.5x"];
        let ivals: Vec<f64> = ib.iter().map(|&n| pct(n, it)).collect();
        let itips: Vec<String> = (0..6).map(|i| format!("{}: {} reports ({:.1}%)", ilabels[i].replace('|', ", "), ib[i], ivals[i])).collect();
        h += "<h2>Is the mouse signal on time?</h2><div class=\"card\">";
        h += &format!("<p class=\"explain\">While you move the mouse fast, it should send a report every {:.2} ms ({:.0} Hz). This shows how long each gap really was, compared with that. Most should be \"on time\". Gaps over 2.5x are moments where the mouse went quiet; many of them feel like stutter or skipping.</p>", 1000.0 / sm.poll_hz_nominal.max(1.0), sm.poll_hz_nominal);
        h += &bars(&ilabels, &ivals, &["--d-1", "--d-1", "--s1", "--d1", "--d2", "--d3"], "%", &itips);
        h += &format!("<p class=\"note\">{:.0} gaps per minute of fast movement. Sensor jumps: {}. Tiny back-and-forth sensor steps: {:.0}% of tiny moves.</p>", sm.hiccups_per_min, sm.glitches, sm.sensor_noise_pct);
        h += "</div>";
    }

    // over-the-session blocks
    if sm.duration_s > 900.0 {
        // the same flicks as every other number on the page
        let judged: Vec<&crate::analysis::Flick> = sm
            .flicks
            .iter()
            .filter(|f| f.kind != crate::analysis::FlickKind::Unclear && f.size_deg <= 45.0 && (!sm.flick_basis_shots || f.aimed))
            .collect();
        if let Some(first) = judged.first() {
            let t0 = first.t_start_ms;
            let block = 300_000.0;
            let mut tot: Vec<u32> = Vec::new();
            let mut over: Vec<u32> = Vec::new();
            for f in &judged {
                if f.t_start_ms < t0 {
                    continue;
                }
                let k = ((f.t_start_ms - t0) / block) as usize;
                if k >= 288 {
                    continue; // cap at 24 hours to prevent huge allocations on corrupt timestamps
                }
                if tot.len() <= k {
                    tot.resize(k + 1, 0);
                    over.resize(k + 1, 0);
                }
                tot[k] += 1;
                if f.kind == crate::analysis::FlickKind::Over {
                    over[k] += 1;
                }
            }
            let xs: Vec<f64> = (0..tot.len()).filter(|&k| tot[k] >= 8).map(|k| (k as f64 + 0.5) * 5.0).collect();
            let ys: Vec<f64> = (0..tot.len()).filter(|&k| tot[k] >= 8).map(|k| over[k] as f64 * 100.0 / tot[k] as f64).collect();
            if xs.len() >= 2 {
                h += "<h2>Over the session</h2><div class=\"card\"><p class=\"explain\">Share of flicks that went past the target, in 5-minute blocks. A rise near the end usually means tiredness rather than settings.</p>";
                h += &line(&xs, &ys, &|x| format!("{:.0} min", x), "%", -1.0, None, &|x, y| format!("Around minute {:.0}: {:.0}% of flicks went past", x, y));
                h += "</div>";
            }
        }
    }

    // history
    if history.len() > 1 {
        h += "<h2>Your recent sessions</h2><div class=\"card\"><table><tr><th>Date</th><th>Minutes</th><th>Sens</th><th>Past</th><th>Short</th><th>Shake</th><th>Fired moving</th><th>Signal on time</th></tr>";
        for row in history.iter().rev().take(10) {
            h += "<tr>";
            for cell in row.iter().take(8) {
                h += &format!("<td>{}</td>", esc(cell));
            }
            h += "</tr>";
        }
        h += "</table><p class=\"note\">Compare sessions with similar play. Change one thing at a time, and give a new sensitivity three or four sessions before you judge it.</p></div>";
    }

    h += r#"<h2>How Aim Lens works</h2><div class="card"><p class="explain">It only listens to your mouse through the standard Windows input that any program can use (Raw Input), and checks the title and program name of the window in front. It never opens, reads or changes the game, draws nothing over it, and sends no input. That is why it can't see hits: every "miss" here is an estimate from how your mouse moved around each click. For true hit counts, use the Aim test in Aim Lens.</p>
<p class="note">Turn angles use the "#;
    h += &format!("{} sensitivity scale ({}° per count at sensitivity 1).", esc(game), set.yaw);
    h += r#" Thresholds such as "35% past" are starting points from aiming research and common coaching advice, not hard rules.</p></div>"#;
    h += "</main></body></html>";
    h
}

pub fn history_row(sm: &Summary, set: &Settings, date: &str) -> Vec<String> {
    vec![
        date.to_string(),
        format!("{:.0}", sm.duration_s / 60.0),
        sens_text(set.sens),
        format!("{:.0}%", sm.over_pct),
        format!("{:.0}%", sm.under_pct),
        format!("{:.2} mm", sm.shake_mm),
        format!("{:.0}%", sm.moving_shot_pct),
        if sm.signal_throttled { "see mouse check".to_string() } else { format!("{:.0}%", sm.poll_steady_pct) },
    ]
}

pub fn aimtest_html(rows: &[AimTestRow], set: &Settings, game: &str, started: &str, best: usize, history: &[Vec<String>]) -> String {
    let mut h = String::new();
    h += &format!("<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><title>Aim test</title><style>{CSS}</style></head><body><main>");
    h += "<h1>Aim test results</h1>";
    h += &format!("<p class=\"sub\">{} · {} · your sensitivity {} at {:.0} DPI · three rounds, the sensitivity changed each round without telling you which</p>", esc(started), esc(game), sens_text(set.sens), set.dpi);
    if rows.is_empty() {
        h += "<div class=\"card\"><p>No rounds were completed.</p></div></main></body></html>";
        return h;
    }
    let best = best.min(rows.len() - 1);
    let b = &rows[best];
    let verdict = if (b.mult - 1.0).abs() < 0.01 {
        "Your current sensitivity scored best. Nothing to change based on this test.".to_string()
    } else if b.mult < 1.0 {
        format!("The lower sensitivity ({}) scored best. Try it in game for a few sessions.", sens_text(set.sens * b.mult))
    } else {
        format!("The higher sensitivity ({}) scored best. Try it in game for a few sessions.", sens_text(set.sens * b.mult))
    };
    h += &format!("<div class=\"card\"><div class=\"find\"><span class=\"badge b-info\">i Result</span><div><h3>{}</h3><p>Score = hits per second, counting a miss as a lost shot. One test can be noisy: repeat it on two or three different days before you change anything.</p></div></div></div>", esc(&verdict));
    let labels: Vec<String> = rows.iter().map(|r| format!("{}|({}x)", sens_text(set.sens * r.mult), fmt2(r.mult))).collect();
    let lref: Vec<&str> = labels.iter().map(|s| s.as_str()).collect();
    let acc: Vec<f64> = rows.iter().map(|r| r.hits as f64 * 100.0 / (r.hits + r.misses).max(1) as f64).collect();
    let tm: Vec<f64> = rows.iter().map(|r| r.avg_ms).collect();
    let tips_a: Vec<String> = rows.iter().zip(&acc).map(|(r, a)| format!("{} hits, {} misses: {:.0}% accuracy", r.hits, r.misses, a)).collect();
    let tips_t: Vec<String> = rows.iter().map(|r| format!("{:.0} ms per target on average", r.avg_ms)).collect();
    h += "<div class=\"two\"><div class=\"card\"><b>Accuracy</b><span class=\"note\"> (higher is better)</span>";
    h += &bars(&lref, &acc, &["--s1"], "%", &tips_a);
    h += "</div><div class=\"card\"><b>Time per target</b><span class=\"note\"> in ms (lower is better)</span>";
    h += &bars(&lref, &tm, &["--s1"], "", &tips_t);
    h += "</div></div>";
    h += "<div class=\"card\"><table><tr><th>Sensitivity</th><th>Hits</th><th>Misses</th><th>Accuracy</th><th>Time per target</th><th>Flicks past target</th></tr>";
    for (i, r) in rows.iter().enumerate() {
        h += &format!("<tr><td>{}{} ({}x)</td><td>{}</td><td>{}</td><td>{:.0}%</td><td>{:.0} ms</td><td>{:.0}%</td></tr>", if i == best { "★ " } else { "" }, sens_text(set.sens * r.mult), fmt2(r.mult), r.hits, r.misses, acc[i], r.avg_ms, r.over_pct);
    }
    h += "</table></div>";
    if history.len() > 1 {
        h += "<h2>Earlier tests</h2><div class=\"card\"><table><tr><th>Date</th><th>Best sensitivity</th><th>Lower</th><th>Current</th><th>Higher</th></tr>";
        for row in history.iter().rev().take(10) {
            h += "<tr>";
            for cell in row.iter().take(5) {
                h += &format!("<td>{}</td>", esc(cell));
            }
            h += "</tr>";
        }
        h += "</table><p class=\"note\">Scores per setting are hits per second.</p></div>";
    }
    h += &format!("<div class=\"card\"><p class=\"note\">The test turns the view the same way {} does for your sensitivity and field of view,", esc(game));
    h += " but it is a flat, simple scene, so it won't feel exactly like the game. What matters is how the three settings compare with each other.</p></div>";
    h += "</main></body></html>";
    h
}

fn fmt2(m: f64) -> String {
    format!("{:.2}", m)
}

pub fn score(r: &AimTestRow) -> f64 {
    // hits per second of play, misses cost the time of a shot
    let shots = (r.hits + r.misses).max(1) as f64;
    let acc = r.hits as f64 / shots;
    if r.avg_ms <= 0.0 {
        return 0.0;
    }
    acc * 1000.0 / r.avg_ms
}

/// Self-contained HTML report for a completed 5-stage sensitivity calibration.
pub fn calibration_html(run: &CalibrationRun) -> String {
    let mut h = String::new();
    h += &format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><title>Sensitivity calibration</title><style>{CSS}</style></head><body><main>"
    );
    h += if run.ads { "<h1>Aim-down-sights calibration</h1>" } else { "<h1>Sensitivity calibration</h1>" };
    h += &format!(
        "<p class=\"sub\">{} · {} · started at {} ({:.1} cm/360°) at {:.0} DPI · {} blind stages</p>",
        esc(&run.date),
        esc(&run.game_name),
        run.fmt(run.start_sens),
        run.start_cm360,
        run.dpi,
        run.stages.len()
    );

    let pct = if run.start_sens > 0.0 {
        (run.recommended_sens - run.start_sens) / run.start_sens * 100.0
    } else {
        0.0
    };
    let delta_note = if pct.abs() < 0.5 {
        format!("same as starting {}", run.what())
    } else {
        format!("{:+.0}% vs starting {}", pct, run.fmt(run.start_sens))
    };
    let badge_cls = match run.confidence {
        Confidence::High => "b-good",
        Confidence::Medium => "b-watch",
        Confidence::Low => "b-problem",
    };

    h += "<div class=\"tiles\">";
    h += &format!(
        "<div class=\"tile\"><div class=\"k\">Recommended {}</div><div class=\"v\">{}</div><div class=\"n\">{}</div></div>",
        run.what(),
        run.fmt(run.recommended_sens),
        esc(&delta_note)
    );
    h += &format!(
        "<div class=\"tile\"><div class=\"k\">Turn distance</div><div class=\"v\">{:.1} cm</div><div class=\"n\">per 360°{} (was {:.1} cm)</div></div>",
        run.recommended_cm360,
        if run.ads { " in ADS" } else { "" },
        run.start_cm360
    );
    h += &format!(
        "<div class=\"tile\"><div class=\"k\">Confidence</div><div class=\"v\">{}</div><div class=\"n\">High needs 3 runs that agree</div></div>",
        run.confidence.label()
    );
    h += "</div>";

    h += &format!(
        "<div class=\"card\"><div class=\"find\"><span class=\"badge {}\">{} confidence</span><div><h3>{}</h3><p>Each stage paired a lower and a higher setting in blind order and scored them on accuracy, time per target and flick control (overshoot/undershoot).</p></div></div></div>",
        badge_cls,
        run.confidence.label(),
        esc(&run.verdict)
    );

    // Inline SVG convergence chart showing the narrowing bracket and center path.
    if !run.stages.is_empty() {
        let mut all_vals: Vec<f64> = vec![run.start_sens, run.recommended_sens];
        for s in &run.stages {
            all_vals.push(s.low.sens);
            all_vals.push(s.high.sens);
            all_vals.push(s.center_sens);
            all_vals.push(s.next_center_sens);
        }
        let ymin = all_vals.iter().cloned().fold(f64::INFINITY, f64::min) * 0.92;
        let ymax = all_vals.iter().cloned().fold(0.0, f64::max) * 1.08;
        let span = (ymax - ymin).max(1e-6);
        let w = 900.0;
        let hh = 240.0;
        let (l, r, t, b) = (56.0, 24.0, 20.0, 38.0);
        let cols = run.stages.len() + 1; // Stage 1..N + Result
        let x_at = |idx: usize| l + (w - l - r) * (idx as f64 / cols as f64);
        let y_at = |v: f64| hh - b - ((v - ymin) / span) * (hh - t - b);

        let mut svg = format!(r#"<svg viewBox="0 0 {w} {hh}" role="img">"#);
        for i in 0..=4 {
            let v = ymin + span * (i as f64 / 4.0);
            let y = y_at(v);
            svg += &format!(r#"<line x1="{l}" x2="{}" y1="{y:.1}" y2="{y:.1}" stroke="var(--grid)"/>"#, w - r);
            svg += &format!(r#"<text x="{}" y="{:.1}" text-anchor="end">{}</text>"#, l - 8.0, y + 4.0, run.fmt(v));
        }
        // Bracket band polygon (low..high per stage)
        let mut hi_pts = Vec::new();
        let mut lo_pts = Vec::new();
        for (i, s) in run.stages.iter().enumerate() {
            let x = x_at(i + 1);
            hi_pts.push(format!("{x:.1},{:.1}", y_at(s.high.sens)));
            lo_pts.push(format!("{x:.1},{:.1}", y_at(s.low.sens)));
        }
        let mut poly = hi_pts.clone();
        lo_pts.reverse();
        poly.extend(lo_pts);
        svg += &format!(r#"<polygon points="{}" fill="var(--s1)" fill-opacity="0.14"/>"#, poly.join(" "));

        // Center sensitivity line from Start (0) through stages to Result
        let mut c_pts = vec![format!("{:.1},{:.1}", x_at(0), y_at(run.start_sens))];
        for (i, s) in run.stages.iter().enumerate() {
            c_pts.push(format!("{:.1},{:.1}", x_at(i + 1), y_at(s.next_center_sens)));
        }
        svg += &format!(r#"<polyline fill="none" stroke="var(--s1)" stroke-width="2.5" points="{}"/>"#, c_pts.join(" "));

        // Labels and dots
        svg += &format!(r#"<circle cx="{:.1}" cy="{:.1}" r="4" fill="var(--s1)"/>"#, x_at(0), y_at(run.start_sens));
        svg += &format!(r#"<text x="{:.1}" y="{:.1}" text-anchor="middle">Start</text>"#, x_at(0), hh - 14.0);
        for (i, s) in run.stages.iter().enumerate() {
            let x = x_at(i + 1);
            svg += &format!(r#"<circle cx="{x:.1}" cy="{:.1}" r="3.5" fill="var(--warn)"/>"#, y_at(s.high.sens));
            svg += &format!(r#"<circle cx="{x:.1}" cy="{:.1}" r="3.5" fill="var(--good)"/>"#, y_at(s.low.sens));
            svg += &format!(r#"<circle cx="{x:.1}" cy="{:.1}" r="4.5" fill="var(--s1)"/>"#, y_at(s.next_center_sens));
            svg += &format!(r#"<text x="{x:.1}" y="{:.1}" text-anchor="middle">Stage {}</text>"#, hh - 14.0, s.stage);
        }
        svg += "</svg>";

        h += "<div class=\"card\"><b>How it narrowed</b><p class=\"explain\">Shaded band = low and high tested in each stage; blue line = running center after each stage.</p>";
        h += &svg;
        h += "</div>";
    }

    h += "<div class=\"card\"><b>Stage-by-stage breakdown</b><table><tr><th>Stage</th><th>Spread</th><th>Lower tested</th><th>Higher tested</th><th>Winner</th><th>New center</th></tr>";
    for s in &run.stages {
        let lo_txt = format!(
            "{}{} ({:.0}%, {:.0} ms, {:.0}% past, score {:.2})",
            if s.winner == StageWinner::Low { "★ " } else { "" },
            run.fmt(s.low.sens),
            s.low.accuracy_pct,
            s.low.avg_ms,
            s.low.over_pct,
            s.low.score
        );
        let hi_txt = format!(
            "{}{} ({:.0}%, {:.0} ms, {:.0}% past, score {:.2})",
            if s.winner == StageWinner::High { "★ " } else { "" },
            run.fmt(s.high.sens),
            s.high.accuracy_pct,
            s.high.avg_ms,
            s.high.over_pct,
            s.high.score
        );
        h += &format!(
            "<tr><td>Stage {}</td><td>±{:.0}%</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
            s.stage,
            s.spread_pct,
            esc(&lo_txt),
            esc(&hi_txt),
            s.winner.label(),
            run.fmt(s.next_center_sens)
        );
    }
    h += "</table></div>";

    if run.ads {
        h += &format!(
            "<div class=\"card\"><p class=\"note\">The view was zoomed in {:.2}x and turned the way {} does while aiming down sights with its default options: ADS Sensitivity Type Relative and Monitor Distance Coefficient 1.33. With other options this multiplier doesn't carry over. It was done at sensitivity {}: if you change that, use Apply in Aim Lens, which converts the multiplier.</p></div>",
            crate::calibrate::ADS_ZOOM,
            esc(&run.game_name),
            format_sens(run.hip_sens)
        );
    } else {
        h += &format!(
            "<div class=\"card\"><p class=\"note\">The calibration turns the view the same way {} does for your sensitivity and field of view, then narrows in on the setting where you combine accuracy, speed and flick control best. Set the recommended sensitivity in the game as well as in Aim Lens, and try it for a few sessions to let muscle memory settle.</p></div>",
            esc(&run.game_name)
        );
    }
    h += "</main></body></html>";
    h
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_inputs_do_not_panic() {
        let set = Settings::new(800.0, 6.0, 100.0);
        let sm = Summary::default();
        let html = session_html(&sm, &set, "Call of Duty", "Empty", "", "", &[], false);
        assert!(html.contains("<!doctype html>"));
        assert!(!html.contains("NaN"));
        let at_empty = aimtest_html(&[], &set, "Call of Duty", "", 0, &[]);
        assert!(at_empty.contains("No rounds were completed"));
        let rows = [AimTestRow { mult: 1.0, hits: 10, misses: 2, avg_ms: 400.0, over_pct: 15.0 }];
        let at_oob = aimtest_html(&rows, &set, "Call of Duty", "", 99, &[]);
        assert!(at_oob.contains("Aim test results"));
        assert!(line(&[1.0], &[2.0], &|x| format!("{x}"), "%", 1.0, None, &|_, _| String::new()).is_empty());
        assert!(line(&[1.0, 1.0], &[2.0, 3.0], &|x| format!("{x}"), "%", 1.0, None, &|_, _| String::new()).is_empty());
        assert!(bars(&[], &[], &[], "%", &[]).is_empty());
    }
}
