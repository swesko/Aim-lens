//! Everything Aim Lens keeps on disk next to the .exe: settings, the session
//! index with cached results, the log, mouse checks and aim tests.
//! Shared by the tray recorder and Aim Lens Studio.

use crate::analysis::{self, Level, Settings, Summary, COD_YAW, HEAD_30M_DEG};
use crate::games;
pub use crate::games::cm_per_360;
use crate::rec;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Bump when the analysis changes, so cached results are rebuilt.
pub const ANALYSIS_VERSION: u32 = 6;

// ---------------------------------------------------------------- settings

/// One game's settings: how it turns the mouse into degrees, the player's
/// sensitivity in it, and how to recognise its window.
#[derive(Clone, Debug, PartialEq)]
pub struct GameProfile {
    /// "cod", "valorant"… for built-in games, "custom1"… for added ones
    pub id: String,
    pub name: String,
    /// text the window title contains, comma-separated
    pub titles: String,
    /// degrees per mouse count at sensitivity 1
    pub yaw: f64,
    pub sens: f64,
    pub ads: f64,
    pub fov: f64,
    /// holding the right button aims down sights
    pub right_ads: bool,
    /// fire rate of the main weapon, rounds per minute (0 = one round per click)
    pub rpm: f64,
    /// recognised automatically
    pub enabled: bool,
}

impl GameProfile {
    pub fn from_builtin(g: &games::BuiltIn) -> GameProfile {
        GameProfile {
            id: g.id.to_string(),
            name: g.name.to_string(),
            titles: g.titles.join(", "),
            yaw: g.yaw,
            sens: g.sens_default,
            ads: 1.0,
            fov: g.fov_default,
            right_ads: g.right_ads,
            rpm: g.rpm_default,
            enabled: true,
        }
    }
    pub fn builtin(&self) -> Option<&'static games::BuiltIn> {
        games::builtin(&self.id)
    }
    pub fn is_custom(&self) -> bool {
        self.builtin().is_none()
    }
    pub fn cm360(&self, dpi: f64) -> f64 {
        games::cm_per_360(dpi, self.sens, self.yaw)
    }
    pub fn settings(&self, dpi: f64) -> Settings {
        let mut s = Settings::new(dpi, self.sens, self.fov);
        s.yaw = self.yaw;
        s.ads = if self.right_ads { self.ads } else { 1.0 };
        s.right_ads = self.right_ads;
        s.rpm = self.rpm;
        s
    }
    /// (min, max) for the sensitivity slider
    pub fn sens_range(&self) -> (f64, f64) {
        match self.builtin() {
            Some(b) => (b.sens_min, b.sens_max),
            None => (0.01, 100.0),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    pub dpi: f64,
    pub auto: bool,
    /// the game used for recordings started by hand and for the aim test
    pub main: String,
    pub games: Vec<GameProfile>,
}

impl Default for Config {
    fn default() -> Self {
        Config { dpi: 800.0, auto: true, main: "cod".into(), games: games::BUILT_IN.iter().map(GameProfile::from_builtin).collect() }
    }
}

fn parse_bool(v: &str) -> bool {
    matches!(v.trim(), "1" | "true" | "yes" | "on")
}

impl Config {
    pub fn load(base: &Path) -> Config {
        match std::fs::read_to_string(base.join("aimlens.ini")) {
            Ok(s) => Config::parse(&s),
            Err(_) => Config::default(),
        }
    }

    pub fn parse(s: &str) -> Config {
        let mut c = Config::default();
        for line in s.lines() {
            let Some((k, v)) = line.split_once('=') else { continue };
            let (k, v) = (k.trim(), v.trim());
            // settings from Aim Lens 1.x and 2.0 belong to Call of Duty
            match k {
                "dpi" => c.dpi = v.parse().unwrap_or(c.dpi),
                "auto" => c.auto = parse_bool(v),
                "main" => c.main = v.to_string(),
                "sens" => c.cod().sens = v.parse().unwrap_or(6.0),
                "ads" => c.cod().ads = v.parse().unwrap_or(1.0),
                "fov" => c.cod().fov = v.parse().unwrap_or(100.0),
                "title" => {
                    if !v.is_empty() {
                        c.cod().titles = v.to_string()
                    }
                }
                _ => {
                    let Some(rest) = k.strip_prefix("game.") else { continue };
                    let Some((id, field)) = rest.rsplit_once('.') else { continue };
                    if id.is_empty() || !id.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '-') {
                        continue;
                    }
                    if !c.games.iter().any(|g| g.id == id) {
                        if games::builtin(id).is_some() || !id.starts_with("custom") {
                            continue;
                        }
                        c.games.push(GameProfile { id: id.to_string(), name: id.to_string(), titles: String::new(), yaw: 0.0066, sens: 1.0, ads: 1.0, fov: 100.0, right_ads: true, rpm: 600.0, enabled: true });
                    }
                    let custom = games::builtin(id).is_none();
                    let g = c.games.iter_mut().find(|g| g.id == id).unwrap();
                    match field {
                        "enabled" => g.enabled = parse_bool(v),
                        "sens" => g.sens = v.parse().unwrap_or(g.sens),
                        "ads" => g.ads = v.parse().unwrap_or(g.ads),
                        "fov" => g.fov = v.parse().unwrap_or(g.fov),
                        "right_ads" => g.right_ads = parse_bool(v),
                        "rpm" => g.rpm = v.parse::<f64>().ok().filter(|r| r.is_finite() && *r >= 0.0).unwrap_or(g.rpm),
                        "titles" => g.titles = v.to_string(),
                        "name" if custom => g.name = v.to_string(),
                        "yaw" if custom => g.yaw = v.parse::<f64>().ok().filter(|y| *y > 0.0 && y.is_finite()).unwrap_or(g.yaw),
                        _ => {}
                    }
                }
            }
        }
        if !c.games.iter().any(|g| g.id == c.main) {
            c.main = "cod".into();
        }
        c
    }

    fn cod(&mut self) -> &mut GameProfile {
        if !self.games.iter().any(|g| g.id == "cod") {
            self.games.insert(0, GameProfile::from_builtin(&games::BUILT_IN[0]));
        }
        self.games.iter_mut().find(|g| g.id == "cod").unwrap()
    }

    pub fn to_text(&self) -> String {
        let mut s = format!("dpi={}\nauto={}\nmain={}\n", self.dpi, if self.auto { 1 } else { 0 }, self.main);
        for g in &self.games {
            let one = |s: &mut String, f: &str, v: String| s.push_str(&format!("game.{}.{}={}\n", g.id, f, v.replace('\n', " ")));
            if g.is_custom() {
                one(&mut s, "name", g.name.clone());
                one(&mut s, "yaw", format!("{}", g.yaw));
            }
            one(&mut s, "enabled", (g.enabled as u8).to_string());
            one(&mut s, "sens", format!("{}", g.sens));
            one(&mut s, "ads", format!("{}", g.ads));
            one(&mut s, "fov", format!("{}", g.fov));
            one(&mut s, "right_ads", (g.right_ads as u8).to_string());
            one(&mut s, "rpm", format!("{}", g.rpm));
            one(&mut s, "titles", g.titles.clone());
        }
        s
    }

    /// Saved through a temporary file, so the recorder never reads half a file.
    pub fn save(&self, base: &Path) {
        let tmp = base.join("aimlens.ini.tmp");
        if std::fs::write(&tmp, self.to_text()).is_ok() && std::fs::rename(&tmp, base.join("aimlens.ini")).is_err() {
            let _ = std::fs::write(base.join("aimlens.ini"), self.to_text());
            let _ = std::fs::remove_file(&tmp);
        }
    }

    pub fn game(&self, id: &str) -> Option<&GameProfile> {
        self.games.iter().find(|g| g.id == id)
    }

    pub fn main_game(&self) -> &GameProfile {
        self.game(&self.main).or_else(|| self.game("cod")).unwrap_or(&self.games[0])
    }

    /// The game in a window, from its title and class name.
    pub fn match_window(&self, title: &str, class: &str) -> Option<&GameProfile> {
        if title.trim().is_empty() || games::never_a_game(title, class) {
            return None;
        }
        self.games.iter().filter(|g| g.enabled).find(|g| games::title_matches(title, &g.titles))
    }

    /// Adds an empty custom game and returns its id.
    pub fn add_custom(&mut self) -> String {
        let mut n = 1;
        while self.games.iter().any(|g| g.id == format!("custom{n}")) {
            n += 1;
        }
        let id = format!("custom{n}");
        self.games.push(GameProfile { id: id.clone(), name: format!("My game {n}"), titles: String::new(), yaw: 0.022, sens: 1.0, ads: 1.0, fov: 100.0, right_ads: true, rpm: 600.0, enabled: true });
        id
    }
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
    /// the recording being written (its file stem), so the window leaves it alone
    #[serde(default)]
    pub file: String,
    /// the game being recorded, or the one in front
    #[serde(default)]
    pub game: String,
    /// the window in front now: title and class name
    #[serde(default)]
    pub front_title: String,
    #[serde(default)]
    pub front_class: String,
    /// windows seen in front lately, newest first, to help set up a game
    #[serde(default)]
    pub recent: Vec<RecentWindow>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct RecentWindow {
    pub title: String,
    pub class: String,
    /// the game it was recognised as, or empty
    pub game: String,
    /// skipped on purpose (browser, chat app, File Explorer)
    pub ignored: bool,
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
    #[serde(default)]
    pub game_id: String,
    #[serde(default)]
    pub game: String,
    #[serde(default)]
    pub yaw: f64,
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
    /// aimed flicks that had no shot, only aiming down sights
    #[serde(default)]
    pub ads_only_flicks: usize,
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
    #[serde(default)]
    pub rounds: usize,
    #[serde(default)]
    pub rounds_moving_pct: f64,
    #[serde(default)]
    pub round_miss_pct: f64,
    #[serde(default)]
    pub rpm: f64,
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
    /// the game this session was played in, when the user changed it
    #[serde(default)]
    pub game: Option<String>,
    /// accuracy the game itself showed for this session, in %, typed in by the user
    #[serde(default)]
    pub accuracy: Option<f64>,
    /// fire rate the user set for this session (rounds per minute)
    #[serde(default)]
    pub rpm: Option<f64>,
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

/// The game and settings a session is analysed with.
pub struct SessionSetup {
    pub set: Settings,
    pub game_id: String,
    pub game: String,
}

/// The settings a session is analysed with: its own overrides first, then
/// what was recorded in the file. Recordings from before 2.1 are Call of Duty.
pub fn session_settings(base: &Path, r: &rec::Recording, meta: &SessionMeta) -> SessionSetup {
    let cfg = Config::load(base);
    let mut set = Settings::new(
        meta.dpi.unwrap_or_else(|| r.get_f64("dpi", 800.0)),
        meta.sens.unwrap_or_else(|| r.get_f64("sens", 6.0)),
        r.get_f64("fov", 100.0),
    );
    let rec_game = r.header.get("game").cloned().filter(|g| !g.is_empty()).unwrap_or_else(|| "cod".into());
    let (game_id, game) = match meta.game.as_ref().and_then(|id| cfg.game(id)) {
        // the user picked another game for this session: use that game's maths
        Some(g) if g.id != rec_game => {
            set.yaw = g.yaw;
            set.right_ads = g.right_ads;
            (g.id.clone(), g.name.clone())
        }
        _ => {
            set.yaw = r.get_f64("yaw", COD_YAW);
            set.right_ads = r.header.get("right_ads").map(|v| parse_bool(v)).unwrap_or(true);
            let name = r.header.get("game_name").cloned().filter(|n| !n.is_empty()).or_else(|| cfg.game(&rec_game).map(|g| g.name.clone())).unwrap_or_else(|| "Call of Duty".into());
            (rec_game, name)
        }
    };
    set.ads = if set.right_ads { meta.ads.unwrap_or_else(|| r.get_f64("ads", 1.0)) } else { 1.0 };
    // fire rate: the session's own, then the file's, then the game's current setting
    set.rpm = meta.rpm.unwrap_or_else(|| r.get_f64("rpm", cfg.game(&game_id).map(|g| g.rpm).unwrap_or(0.0)));
    set.background = match r.header.get("background") {
        Some(v) => v == "1",
        None => !r.get("title").trim().is_empty(),
    };
    if let Some(mc) = read_mouse_check(base) {
        set.checked_hz = mc.0;
        set.checked_steady = mc.1;
    }
    SessionSetup { set, game_id, game }
}

fn level_name(l: &Level) -> &'static str {
    match l {
        Level::Good => "good",
        Level::Watch => "watch",
        Level::Problem => "problem",
        Level::Info => "info",
    }
}

pub fn session_data(sm: &Summary, setup: &SessionSetup, started: &str, device: &str) -> SessionData {
    let set = &setup.set;
    use analysis::FlickKind;
    let judged: Vec<&analysis::Flick> = sm
        .flicks
        .iter()
        .filter(|f| f.kind != FlickKind::Unclear && f.size_deg <= 45.0 && (!sm.flick_basis_shots || f.aimed))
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
        game_id: setup.game_id.clone(),
        game: setup.game.clone(),
        yaw: set.yaw,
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
        ads_only_flicks: sm.n_ads_only_flicks,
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
        rounds: sm.rounds,
        rounds_moving_pct: sm.rounds_moving_pct,
        round_miss_pct: sm.round_miss_pct,
        rpm: set.rpm,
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
    let setup = session_settings(base, &r, &entry.meta);
    let sm = analysis::analyze(&r.events, &setup.set);
    let data = session_data(&sm, &setup, &r.get("started"), &r.get("device"));
    let mut meta = load_meta(&entry.rec);
    meta.data = Some(data.clone());
    save_meta(&entry.rec, &meta);
    let html = crate::report::session_html(&sm, &setup.set, &setup.game, "Aim Lens report", &r.get("started"), &r.get("device"), &history_rows(base), false);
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
    fn config_legacy_and_roundtrip() {
        // a 2.0 settings file: its sensitivity belongs to Call of Duty
        let c = Config::parse("dpi=1600\nsens=3.1\nads=0.55\nfov=100\ntitle=Call of Duty\nauto=1\n");
        assert_eq!(c.dpi, 1600.0);
        let cod = c.game("cod").unwrap();
        assert_eq!((cod.sens, cod.ads), (3.1, 0.55));
        assert!(c.game("valorant").is_some());
        assert_eq!(c.main, "cod");
        // a custom game survives a save and load
        let mut c2 = c.clone();
        let id = c2.add_custom();
        {
            let g = c2.games.iter_mut().find(|g| g.id == id).unwrap();
            g.name = "Rainbow Six Siege".into();
            g.titles = "Rainbow Six".into();
            g.sens = 10.0;
            g.yaw = games::yaw_from_cm(40.0, 1600.0, 10.0);
            g.right_ads = false;
        }
        c2.games.iter_mut().find(|g| g.id == "valorant").unwrap().sens = 0.31;
        c2.main = id.clone();
        let c3 = Config::parse(&c2.to_text());
        assert_eq!(c3, c2);
        let r6 = c3.game(&id).unwrap();
        assert!((r6.cm360(1600.0) - 40.0).abs() < 1e-6);
        // window matching
        assert_eq!(c3.match_window("Rainbow Six", "R6Game").map(|g| g.id.as_str()), Some(id.as_str()));
        assert_eq!(c3.match_window("VALORANT  ", "UnrealWindow").map(|g| g.id.as_str()), Some("valorant"));
        assert!(c3.match_window("VALORANT - YouTube - Google Chrome", "Chrome_WidgetWin_1").is_none());
        assert!(c3.match_window("", "").is_none());
        // a game switched off isn't recognised
        let mut c4 = c3.clone();
        c4.games.iter_mut().find(|g| g.id == "valorant").unwrap().enabled = false;
        assert!(c4.match_window("VALORANT", "UnrealWindow").is_none());
        // bad lines are ignored
        let c5 = Config::parse("game.../x.sens=4\ngame.cs2.yaw=99\ngame.custom9.yaw=-1\n");
        assert_eq!(c5.game("cs2").unwrap().yaw, 0.022);
        assert_eq!(c5.game("custom9").unwrap().yaw, 0.0066);
    }

    #[test]
    fn other_game_session() {
        // a Valorant session: degrees come from Valorant's scale
        let base = std::env::temp_dir().join("aimlens_store_test_val");
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(sessions_dir(&base)).unwrap();
        let mut set = Settings::new(800.0, 0.4, 103.0);
        set.yaw = 0.07;
        let evs = crate::synth::session(&crate::synth::Profile::good(), &set, 300.0, 5);
        let mut h = std::collections::BTreeMap::new();
        h.insert("sens".to_string(), "0.4".to_string());
        h.insert("dpi".to_string(), "800".to_string());
        h.insert("game".to_string(), "valorant".to_string());
        h.insert("game_name".to_string(), "Valorant".to_string());
        h.insert("yaw".to_string(), "0.07".to_string());
        h.insert("right_ads".to_string(), "1".to_string());
        h.insert("started".to_string(), "2026-12-23 20:00".to_string());
        let p = sessions_dir(&base).join("aim-2026-12-23_20-00.aimrec");
        let mut w = rec::Writer::create(&p, &h).unwrap();
        for e in &evs {
            w.push(e).unwrap();
        }
        w.finish().unwrap();
        let d = analyse_session(&base, &list_sessions(&base)[0]).unwrap();
        assert_eq!(d.game_id, "valorant");
        assert_eq!(d.game, "Valorant");
        assert!((d.cm360 - 40.82).abs() < 0.05, "{}", d.cm360);
        assert!(d.flicks_judged > 50);
        // moving it to Call of Duty by hand changes the scale
        let mut m = load_meta(&p);
        m.game = Some("cod".into());
        save_meta(&p, &m);
        let d2 = analyse_session(&base, &list_sessions(&base)[0]).unwrap();
        assert_eq!(d2.game_id, "cod");
        assert!(d2.cm360 > d.cm360 * 5.0);
        // a game where the right button isn't aim down sights ignores the ADS multiplier
        let r = rec::read(&p).unwrap();
        let mut m2 = SessionMeta { game: Some("cs2".into()), ads: Some(0.5), ..Default::default() };
        let s2 = session_settings(&base, &r, &m2);
        assert!(!s2.set.right_ads);
        assert_eq!(s2.set.ads, 1.0);
        m2.game = Some("cod".into());
        assert_eq!(session_settings(&base, &r, &m2).set.ads, 0.5);
    }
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
