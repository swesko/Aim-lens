//! Everything Aim Lens keeps on disk next to the .exe: settings, the session
//! index with cached results, the log, mouse checks and aim tests.
//! Shared by the tray recorder and Aim Lens Studio.

use crate::analysis::{self, Level, Settings, Summary, COD_YAW, HEAD_30M_DEG};
use crate::rec;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Bump when the analysis changes, so cached results are rebuilt.
pub const ANALYSIS_VERSION: u32 = 3;

// ---------------------------------------------------------------- settings

#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    pub dpi: f64,
    pub sens: f64,
    pub ads: f64,
    pub fov: f64,
    pub title: String,
    pub auto: bool,
}

impl Default for Config {
    fn default() -> Self {
        Config { dpi: 800.0, sens: 6.0, ads: 1.0, fov: 100.0, title: "Call of Duty".into(), auto: true }
    }
}

impl Config {
    pub fn load(base: &Path) -> Config {
        let mut c = Config::default();
        if let Ok(s) = std::fs::read_to_string(base.join("aimlens.ini")) {
            for line in s.lines() {
                if let Some((k, v)) = line.split_once('=') {
                    let v = v.trim();
                    match k.trim() {
                        "dpi" => c.dpi = v.parse().unwrap_or(c.dpi),
                        "sens" => c.sens = v.parse().unwrap_or(c.sens),
                        "ads" => c.ads = v.parse().unwrap_or(c.ads),
                        "fov" => c.fov = v.parse().unwrap_or(c.fov),
                        "title" => c.title = v.to_string(),
                        "auto" => c.auto = v == "1",
                        _ => {}
                    }
                }
            }
        }
        c
    }
    pub fn save(&self, base: &Path) {
        let s = format!(
            "dpi={}\nsens={}\nads={}\nfov={}\ntitle={}\nauto={}\n",
            self.dpi, self.sens, self.ads, self.fov, self.title.replace('\n', " "), if self.auto { 1 } else { 0 }
        );
        let _ = std::fs::write(base.join("aimlens.ini"), s);
    }
    pub fn settings(&self) -> Settings {
        let mut s = Settings::new(self.dpi, self.sens, self.fov);
        s.ads = self.ads;
        s
    }
}

pub fn cm_per_360(dpi: f64, sens: f64) -> f64 {
    360.0 / (sens * COD_YAW * dpi.max(1.0)).max(1e-9) * 2.54
}

// ---------------------------------------------------------------- log

pub fn now_text() -> String {
    chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string()
}

pub fn log(base: &Path, who: &str, msg: &str) {
    use std::io::Write;
    let p = base.join("aimlens.log");
    // keep the log small: start over past 2 MB, keeping the newest half
    if let Ok(m) = std::fs::metadata(&p) {
        if m.len() > 2_000_000 {
            if let Ok(s) = std::fs::read_to_string(&p) {
                let keep = &s[s.len() / 2..];
                let start = keep.find('\n').map(|i| i + 1).unwrap_or(0);
                let _ = std::fs::write(&p, &keep[start..]);
            }
        }
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&p) {
        let _ = writeln!(f, "{}  {:<8} {}", now_text(), who, msg.replace('\n', " "));
    }
}

pub fn read_log(base: &Path, max_lines: usize) -> Vec<String> {
    let s = std::fs::read_to_string(base.join("aimlens.log")).unwrap_or_default();
    let lines: Vec<String> = s.lines().map(|l| l.to_string()).collect();
    let n = lines.len();
    lines[n.saturating_sub(max_lines)..].to_vec()
}

// ---------------------------------------------------------------- recorder status

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Status {
    pub state: String, // "recording", "waiting", "idle", "aimtest", "check"
    pub secs: u64,
    pub game_in_front: bool,
    pub reports_per_s: u64,
    pub shots: u64,
    pub mb: f64,
    pub device: String,
    pub updated_unix: u64,
}

pub fn unix_now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

pub fn write_status(base: &Path, st: &Status) {
    if let Ok(s) = serde_json::to_string(st) {
        let tmp = base.join("status.tmp");
        if std::fs::write(&tmp, s).is_ok() {
            let _ = std::fs::rename(&tmp, base.join("status.json"));
        }
    }
}

pub fn read_status(base: &Path) -> Option<Status> {
    let s = std::fs::read_to_string(base.join("status.json")).ok()?;
    serde_json::from_str(&s).ok()
}

// ---------------------------------------------------------------- sessions

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct FindingJ {
    pub level: String, // good, watch, problem, info
    pub title: String,
    pub text: String,
}

/// What Studio needs to show and compare a session, without re-reading it.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SessionData {
    pub version: u32,
    pub started: String,
    pub minutes: f64,
    pub aim_minutes: f64,
    pub dpi: f64,
    pub sens: f64,
    pub ads: f64,
    pub cm360: f64,
    pub device: String,
    pub poll_hz: f64,
    pub signal_throttled: bool,
    pub poll_steady_pct: f64,
    pub glitches: usize,
    pub sensor_noise_pct: f64,
    pub interval_bins: [u64; 6],
    pub flicks_judged: usize,
    pub flick_basis_shots: bool,
    pub over_pct: f64,
    pub under_pct: f64,
    pub clean_pct: f64,
    pub median_landing_pct: f64,
    pub median_settle_ms: f64,
    pub median_flick_deg: f64,
    pub landing_bins: [u64; 7],
    /// landing % of each judged flick (for smooth overlays), capped length
    pub landings: Vec<f32>,
    pub settles: Vec<f32>,
    pub shots: usize,
    pub taps: usize,
    pub holds: usize,
    pub rclicks: usize,
    pub click_ctx: [u64; 4],
    pub moving_shot_pct: f64,
    pub reaim_pct: f64,
    pub probable_miss_pct: f64,
    pub shake_mm: f64,
    pub shake_deg: f64,
    pub shake_head_pct: f64,
    pub ads_shake_mm: f64,
    pub ads_shake_deg: f64,
    /// share of flicks past the target in 5-minute blocks
    pub over_by_block: Vec<f32>,
    pub findings: Vec<FindingJ>,
}

/// Per-session things the user can change in Studio.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SessionMeta {
    pub name: String,
    pub note: String,
    pub dpi: Option<f64>,
    pub sens: Option<f64>,
    pub ads: Option<f64>,
    pub data: Option<SessionData>,
}

#[derive(Clone, Debug)]
pub struct SessionEntry {
    pub stem: String,
    pub rec: PathBuf,
    pub size: u64,
    pub meta: SessionMeta,
}

impl SessionEntry {
    pub fn label(&self) -> String {
        if !self.meta.name.trim().is_empty() {
            self.meta.name.clone()
        } else if let Some(d) = &self.meta.data {
            d.started.clone()
        } else {
            self.stem.trim_start_matches("aim-").replace('_', " ")
        }
    }
    pub fn fresh(&self) -> bool {
        self.meta.data.as_ref().map(|d| d.version == ANALYSIS_VERSION).unwrap_or(false)
    }
}

pub fn sessions_dir(base: &Path) -> PathBuf {
    base.join("sessions")
}

fn meta_path(rec: &Path) -> PathBuf {
    rec.with_extension("json")
}

pub fn load_meta(rec: &Path) -> SessionMeta {
    std::fs::read_to_string(meta_path(rec)).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

pub fn save_meta(rec: &Path, m: &SessionMeta) {
    if let Ok(s) = serde_json::to_string_pretty(m) {
        let _ = std::fs::write(meta_path(rec), s);
    }
}

/// All recordings, newest first.
pub fn list_sessions(base: &Path) -> Vec<SessionEntry> {
    let mut v = Vec::new();
    if let Ok(rd) = std::fs::read_dir(sessions_dir(base)) {
        for e in rd.flatten() {
            let p = e.path();
            if p.extension().map(|x| x == "aimrec").unwrap_or(false) {
                let stem = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                let size = e.metadata().map(|m| m.len()).unwrap_or(0);
                v.push(SessionEntry { stem, meta: load_meta(&p), rec: p, size });
            }
        }
    }
    v.sort_by(|a, b| b.stem.cmp(&a.stem));
    v
}

/// The settings a session is analysed with: its own overrides first, then
/// what was recorded in the file.
pub fn session_settings(base: &Path, r: &rec::Recording, meta: &SessionMeta) -> Settings {
    let mut set = Settings::new(
        meta.dpi.unwrap_or_else(|| r.get_f64("dpi", 800.0)),
        meta.sens.unwrap_or_else(|| r.get_f64("sens", 6.0)),
        r.get_f64("fov", 100.0),
    );
    set.yaw = r.get_f64("yaw", COD_YAW);
    set.ads = meta.ads.unwrap_or_else(|| r.get_f64("ads", 1.0));
    set.background = match r.header.get("background") {
        Some(v) => v == "1",
        None => !r.get("title").trim().is_empty(),
    };
    if let Some(mc) = read_mouse_check(base) {
        set.checked_hz = mc.0;
        set.checked_steady = mc.1;
    }
    set
}

fn level_name(l: &Level) -> &'static str {
    match l {
        Level::Good => "good",
        Level::Watch => "watch",
        Level::Problem => "problem",
        Level::Info => "info",
    }
}

pub fn session_data(sm: &Summary, set: &Settings, started: &str, device: &str) -> SessionData {
    use analysis::FlickKind;
    let judged: Vec<&analysis::Flick> = sm
        .flicks
        .iter()
        .filter(|f| f.kind != FlickKind::Unclear && f.size_deg <= 45.0 && (!sm.flick_basis_shots || f.shot))
        .collect();
    let step = (judged.len() / 3000).max(1);
    let mut over_by_block = Vec::new();
    if let Some(first) = judged.first() {
        let t0 = first.t_start_ms;
        let mut tot: Vec<u32> = Vec::new();
        let mut over: Vec<u32> = Vec::new();
        for f in &judged {
            let k = ((f.t_start_ms - t0) / 300_000.0) as usize;
            if tot.len() <= k {
                tot.resize(k + 1, 0);
                over.resize(k + 1, 0);
            }
            tot[k] += 1;
            if f.kind == FlickKind::Over {
                over[k] += 1;
            }
        }
        for k in 0..tot.len() {
            over_by_block.push(if tot[k] >= 8 { over[k] as f32 * 100.0 / tot[k] as f32 } else { f32::NAN });
        }
    }
    SessionData {
        version: ANALYSIS_VERSION,
        started: started.to_string(),
        minutes: sm.duration_s / 60.0,
        aim_minutes: sm.aim_time_s / 60.0,
        dpi: set.dpi,
        sens: set.sens,
        ads: set.ads,
        cm360: set.cm_per_360(),
        device: device.to_string(),
        poll_hz: sm.poll_hz_nominal,
        signal_throttled: sm.signal_throttled,
        poll_steady_pct: sm.poll_steady_pct,
        glitches: sm.glitches,
        sensor_noise_pct: sm.sensor_noise_pct,
        interval_bins: sm.interval_bins,
        flicks_judged: sm.n_clean + sm.n_over + sm.n_under,
        flick_basis_shots: sm.flick_basis_shots,
        over_pct: sm.over_pct,
        under_pct: sm.under_pct,
        clean_pct: sm.clean_pct,
        median_landing_pct: sm.median_landing_pct,
        median_settle_ms: sm.median_settle_ms,
        median_flick_deg: sm.median_flick_deg,
        landing_bins: sm.landing_bins,
        landings: judged.iter().step_by(step).map(|f| f.landing_pct as f32).collect(),
        settles: judged.iter().step_by(step).map(|f| f.settle_ms as f32).collect(),
        shots: sm.clicks,
        taps: sm.taps,
        holds: sm.holds,
        rclicks: sm.rclicks,
        click_ctx: sm.click_ctx,
        moving_shot_pct: sm.moving_shot_pct,
        reaim_pct: sm.reaim_pct,
        probable_miss_pct: sm.probable_miss_pct,
        shake_mm: sm.shake_mm,
        shake_deg: sm.shake_deg,
        shake_head_pct: sm.shake_deg / HEAD_30M_DEG * 100.0,
        ads_shake_mm: sm.ads_shake_mm,
        ads_shake_deg: sm.ads_shake_deg,
        over_by_block,
        findings: sm.findings.iter().map(|f| FindingJ { level: level_name(&f.level).into(), title: f.title.clone(), text: f.text.clone() }).collect(),
    }
}

/// Analyse one recording with its current settings, cache the result next to
/// it, and rewrite its HTML report. Returns the data.
pub fn analyse_session(base: &Path, entry: &SessionEntry) -> Result<SessionData, String> {
    let r = rec::read(&entry.rec).map_err(|e| format!("Could not read {}: {}", entry.rec.display(), e))?;
    let set = session_settings(base, &r, &entry.meta);
    let sm = analysis::analyze(&r.events, &set);
    let data = session_data(&sm, &set, &r.get("started"), &r.get("device"));
    let mut meta = load_meta(&entry.rec);
    meta.data = Some(data.clone());
    save_meta(&entry.rec, &meta);
    let html = crate::report::session_html(&sm, &set, "Aim Lens report", &r.get("started"), &r.get("device"), &history_rows(base), false);
    let dir = base.join("reports");
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::fs::write(dir.join(format!("{}.html", entry.stem)), html);
    Ok(data)
}

pub fn report_path(base: &Path, entry: &SessionEntry) -> PathBuf {
    base.join("reports").join(format!("{}.html", entry.stem))
}

/// The comparison table rows used by HTML reports, built from the index.
pub fn history_rows(base: &Path) -> Vec<Vec<String>> {
    let mut rows: Vec<Vec<String>> = list_sessions(base)
        .into_iter()
        .filter_map(|e| e.meta.data)
        .filter(|d| d.flicks_judged > 0)
        .map(|d| {
            vec![
                d.started.clone(),
                format!("{:.0}", d.minutes),
                format!("{:.2}", d.sens),
                format!("{:.0}%", d.over_pct),
                format!("{:.0}%", d.under_pct),
                format!("{:.2} mm", d.shake_mm),
                format!("{:.0}%", d.moving_shot_pct),
                if d.signal_throttled { "see mouse check".to_string() } else { format!("{:.0}%", d.poll_steady_pct) },
            ]
        })
        .collect();
    rows.reverse(); // oldest first, like the old history.csv
    rows
}

pub fn delete_session(base: &Path, entry: &SessionEntry) {
    let _ = std::fs::remove_file(&entry.rec);
    let _ = std::fs::remove_file(meta_path(&entry.rec));
    let _ = std::fs::remove_file(report_path(base, entry));
}

// ---------------------------------------------------------------- mouse checks and aim tests

/// The last foreground mouse check: (Hz, % on time, date text).
pub fn read_mouse_check(base: &Path) -> Option<(f64, f64, String)> {
    let s = std::fs::read_to_string(base.join("mousecheck.txt")).ok()?;
    let mut hz = 0.0;
    let mut steady = 0.0;
    let mut date = String::new();
    for line in s.lines() {
        if let Some((k, v)) = line.split_once('=') {
            match k.trim() {
                "hz" => hz = v.trim().parse().unwrap_or(0.0),
                "steady" => steady = v.trim().parse().unwrap_or(0.0),
                "date" => date = v.trim().to_string(),
                _ => {}
            }
        }
    }
    if hz > 0.0 {
        Some((hz, steady, date))
    } else {
        None
    }
}

pub fn write_mouse_check(base: &Path, hz: f64, steady: f64, gap_share: f64, glitches: usize, date: &str) {
    let _ = std::fs::write(
        base.join("mousecheck.txt"),
        format!("hz={:.0}\nsteady={:.1}\ngap_share={:.2}\nglitches={}\ndate={}\n", hz, steady, gap_share, glitches, date),
    );
    append_csv(&base.join("mousecheck_history.csv"), &[date.to_string(), format!("{:.0}", hz), format!("{:.1}", steady), format!("{:.2}", gap_share), glitches.to_string()]);
}

pub fn read_csv(p: &Path) -> Vec<Vec<String>> {
    std::fs::read_to_string(p)
        .map(|s| s.lines().filter(|l| !l.trim().is_empty()).map(|l| l.split(',').map(|c| c.to_string()).collect()).collect())
        .unwrap_or_default()
}

pub fn append_csv(p: &Path, row: &[String]) {
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(p) {
        let _ = writeln!(f, "{}", row.iter().map(|c| c.replace(',', ";")).collect::<Vec<_>>().join(","));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn index_roundtrip() {
        let base = std::env::temp_dir().join("aimlens_store_test");
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(sessions_dir(&base)).unwrap();
        let set = Settings::new(1600.0, 3.1, 100.0);
        let evs = crate::synth::session(&crate::synth::Profile::high_sens(), &set, 300.0, 3);
        let mut h = std::collections::BTreeMap::new();
        h.insert("sens".to_string(), "5".to_string());
        h.insert("dpi".to_string(), "1600".to_string());
        h.insert("started".to_string(), "2026-12-22 16:54".to_string());
        let p = sessions_dir(&base).join("aim-2026-12-22_16-54.aimrec");
        let mut w = rec::Writer::create(&p, &h).unwrap();
        for e in &evs {
            w.push(e).unwrap();
        }
        w.finish().unwrap();
        let list = list_sessions(&base);
        assert_eq!(list.len(), 1);
        assert!(!list[0].fresh());
        let d = analyse_session(&base, &list[0]).unwrap();
        assert_eq!(d.sens, 5.0);
        // override the sensitivity: degrees scale, mm don't
        let mut m = load_meta(&p);
        m.sens = Some(3.1);
        m.ads = Some(0.55);
        save_meta(&p, &m);
        let list = list_sessions(&base);
        let d2 = analyse_session(&base, &list[0]).unwrap();
        assert_eq!(d2.sens, 3.1);
        // slow-aim stretches are picked by speed in degrees, so the picked set
        // shifts a little with sensitivity: allow some slack
        let r = d2.shake_deg / d.shake_deg;
        assert!(r > 0.5 && r < 0.85, "{} {}", d2.shake_deg, d.shake_deg);
        assert!((d2.shake_mm / d.shake_mm - 1.0).abs() < 0.3, "{} {}", d2.shake_mm, d.shake_mm);
        assert!(list_sessions(&base)[0].fresh());
        assert!(base.join("reports").join("aim-2026-12-22_16-54.html").exists());
    }
}
