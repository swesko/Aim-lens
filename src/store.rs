//! Everything Aim Lens keeps on disk next to the .exe: settings, the session
//! index with cached results, the log, mouse checks and aim tests.
//! Shared by the tray recorder and Aim Lens Studio.

use crate::analysis::{self, Level, Settings, Summary, COD_YAW, HEAD_30M_DEG};
use crate::games;
pub use crate::games::cm_per_360;
use crate::rec;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Commands the window sends the tray recorder (WM_COMMAND ids).
pub mod cmd {
    pub const TOGGLE_REC: usize = 101;
    pub const AIMTEST: usize = 102;
    pub const OPEN_STUDIO: usize = 103;
    pub const CHECK: usize = 107;
    pub const CALIBRATE: usize = 108;
    pub const CALIBRATE_ADS: usize = 109;
    pub const START_REC: usize = 110;
    pub const STOP_REC: usize = 111;
    pub const QUIT: usize = 202;
}

/// Bump when the analysis changes, so cached results are rebuilt.
pub const ANALYSIS_VERSION: u32 = 10;

// ---------------------------------------------------------------- settings

/// One game's settings: how it turns the mouse into degrees, the player's
/// sensitivity in it, and how to recognise its window.
#[derive(Clone, Debug, PartialEq)]
pub struct GameProfile {
    /// "cod", "valorant"… for built-in games, "custom1"… for added ones
    pub id: String,
    pub name: String,
    /// text the window title contains, or a program name such as "game.exe",
    /// comma-separated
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

/// 2.3.3 and older saved a linked title with its invisible characters. Takes
/// them out, and drops such a title if an earlier text already covers it.
fn tidy_titles(list: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    for part in list.split(',').map(str::trim) {
        let c = games::clean(part);
        if c != part && (c.is_empty() || games::title_matches(&c, &out.join(","))) {
            continue;
        }
        out.push(c);
    }
    out.join(", ")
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
    /// Is this window title this game's?
    pub fn matches_title(&self, title: &str) -> bool {
        games::title_matches(title, &self.titles) || self.builtin().map(|b| games::title_starts(title, b.starts)).unwrap_or(false)
    }
    /// Is this program file this game's: a known one, or one in the list?
    pub fn matches_exe(&self, exe: &str) -> bool {
        self.builtin().map(|b| games::exe_matches(exe, b.exes)).unwrap_or(false)
            || self.titles.split(',').map(str::trim).any(|t| t.to_lowercase().ends_with(".exe") && !t.starts_with('-') && games::exe_matches(exe, &[t]))
    }
    /// Links a window seen on this PC to the game: by its title and, unless many
    /// apps share it, its program name, which stays the same when the title changes.
    pub fn learn_window(&mut self, title: &str, exe: &str) {
        self.learn_title(title);
        if !games::shared_exe(exe) && !exe.contains(',') && exe.to_lowercase().ends_with(".exe") && !self.matches_exe(exe) {
            if !self.titles.trim().is_empty() {
                self.titles.push_str(", ");
            }
            self.titles.push_str(exe.trim());
        }
    }
    /// Adds a window title seen on this PC to the texts that recognise the game.
    pub fn learn_title(&mut self, title: &str) {
        // commas separate the texts, so the title can't keep its own
        let t = games::clean(&title.replace(',', " "));
        if t.is_empty() || self.matches_title(&t) {
            return;
        }
        if !self.titles.trim().is_empty() {
            self.titles.push_str(", ");
        }
        self.titles.push_str(&t);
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

fn yes() -> bool {
    true
}

fn parse_bool(v: &str) -> bool {
    matches!(v.trim(), "1" | "true" | "yes" | "on")
}

fn parse_pos(v: &str) -> Option<f64> {
    v.parse::<f64>().ok().filter(|x| x.is_finite() && *x > 0.0)
}

pub(crate) fn write_atomic(path: &Path, content: &str) {
    let mut tmp_name = path.file_name().unwrap_or_default().to_os_string();
    tmp_name.push(".tmp");
    let tmp = path.with_file_name(tmp_name);
    if std::fs::write(&tmp, content).is_ok() && std::fs::rename(&tmp, path).is_err() {
        let _ = std::fs::write(path, content);
        let _ = std::fs::remove_file(&tmp);
    }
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
                "dpi" => c.dpi = parse_pos(v).unwrap_or(c.dpi),
                "auto" => c.auto = parse_bool(v),
                "main" => c.main = v.to_string(),
                "sens" => c.cod().sens = parse_pos(v).unwrap_or(6.0),
                "ads" => c.cod().ads = parse_pos(v).unwrap_or(1.0),
                "fov" => c.cod().fov = parse_pos(v).unwrap_or(100.0),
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
                        "sens" => g.sens = parse_pos(v).unwrap_or(g.sens),
                        "ads" => g.ads = parse_pos(v).unwrap_or(g.ads),
                        "fov" => g.fov = parse_pos(v).unwrap_or(g.fov),
                        "right_ads" => g.right_ads = parse_bool(v),
                        "rpm" => g.rpm = v.parse::<f64>().ok().filter(|r| r.is_finite() && *r >= 0.0).unwrap_or(g.rpm),
                        "titles" => g.titles = tidy_titles(v),
                        "name" if custom => g.name = v.to_string(),
                        "yaw" if custom => g.yaw = parse_pos(v).unwrap_or(g.yaw),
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
            let one = |s: &mut String, f: &str, v: String| s.push_str(&format!("game.{}.{}={}\n", g.id, f, v.replace(['\r', '\n'], " ")));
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
        write_atomic(&base.join("aimlens.ini"), &self.to_text());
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
        self.games.iter().filter(|g| g.enabled).find(|g| g.matches_title(title))
    }

    /// The same with the program's file name, which is the surest sign: it works
    /// when the title is empty, translated or new.
    pub fn match_front(&self, title: &str, class: &str, exe: &str) -> Option<&GameProfile> {
        self.games.iter().filter(|g| g.enabled).find(|g| g.matches_exe(exe)).or_else(|| self.match_window(title, class))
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
                // the middle can fall inside a letter like é, which must not be cut
                let mid = (s.len() / 2..s.len()).find(|&i| s.is_char_boundary(i)).unwrap_or(s.len());
                let keep = &s[mid..];
                let start = keep.find('\n').map(|i| i + 1).unwrap_or(0);
                let _ = std::fs::write(&p, &keep[start..]);
            }
        }
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&p) {
        let _ = writeln!(f, "{}  {:<8} {}", now_text(), who, msg.replace(['\r', '\n'], " "));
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
    pub state: String, // "recording", "waiting", "idle", "aimtest", "calibrate", "check"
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
    /// a known game that is open but not in front
    #[serde(default)]
    pub open_game: String,
    /// recording was stopped by hand, so auto-record waits until the game is left
    #[serde(default)]
    pub paused: bool,
    /// the recorder's version (empty before 2.3.1)
    #[serde(default)]
    pub version: String,
    /// a finished recording the recorder is analysing now (its file stem)
    #[serde(default)]
    pub analysing: String,
    /// recording with the game in front, but Windows sends no mouse movement
    #[serde(default)]
    pub no_mouse: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct RecentWindow {
    pub title: String,
    pub class: String,
    /// the program's file name
    #[serde(default)]
    pub exe: String,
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
        write_atomic(&base.join("status.json"), &s);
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
    /// the fire rate came from the game's settings, because the recording has
    /// none of its own
    #[serde(default)]
    pub rpm_from_settings: bool,
    /// the right button counted as aiming down sights in this session
    #[serde(default = "yes")]
    pub right_ads: bool,
    /// the mouse check result the findings were written with (0 = none)
    #[serde(default)]
    pub checked_hz: f64,
    #[serde(default)]
    pub checked_steady: f64,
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
    #[serde(deserialize_with = "gaps_as_nan")]
    pub over_by_block: Vec<f32>,
    /// the judged flicks split by size, direction and part of the session
    #[serde(default)]
    pub groups: Vec<FlickGroup>,
    pub findings: Vec<FindingJ>,
}

/// One slice of a session's judged flicks.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FlickGroup {
    /// "size", "side" or "time"
    pub kind: String,
    pub label: String,
    pub n: usize,
    pub over: usize,
    pub under: usize,
    pub settle_ms: f64,
}

/// Fewer flicks than this say nothing about a group.
pub const GROUP_MIN: usize = 15;
/// A session shorter than this has no early and late part to compare.
const THIRDS_MIN_MS: f64 = 15.0 * 60_000.0;

impl FlickGroup {
    pub fn over_pct(&self) -> f64 {
        self.over as f64 * 100.0 / self.n.max(1) as f64
    }
    pub fn under_pct(&self) -> f64 {
        self.under as f64 * 100.0 / self.n.max(1) as f64
    }
}

fn flick_groups(judged: &[&analysis::Flick]) -> Vec<FlickGroup> {
    use analysis::{Flick, FlickKind};
    let group = |kind: &str, label: &str, keep: &dyn Fn(&Flick) -> bool| {
        let f: Vec<&&Flick> = judged.iter().filter(|f| keep(f)).collect();
        let mut settle: Vec<f64> = f.iter().map(|f| f.settle_ms).collect();
        settle.sort_by(f64::total_cmp);
        FlickGroup {
            kind: kind.into(),
            label: label.into(),
            n: f.len(),
            over: f.iter().filter(|f| f.kind == FlickKind::Over).count(),
            under: f.iter().filter(|f| f.kind == FlickKind::Under).count(),
            settle_ms: settle.get(settle.len() / 2).copied().unwrap_or(0.0),
        }
    };
    let across = |f: &Flick| f.dx_deg.abs() >= f.dy_deg.abs();
    let mut out = vec![
        group("size", "Small (4 to 10°)", &|f| f.size_deg < 10.0),
        group("size", "Medium (10 to 20°)", &|f| (10.0..20.0).contains(&f.size_deg)),
        group("size", "Wide (20 to 45°)", &|f| f.size_deg >= 20.0),
        group("side", "To the left", &|f| across(f) && f.dx_deg < 0.0),
        group("side", "To the right", &|f| across(f) && f.dx_deg >= 0.0),
        group("side", "Up", &|f| !across(f) && f.dy_deg >= 0.0),
        group("side", "Down", &|f| !across(f) && f.dy_deg < 0.0),
    ];
    if let (Some(a), Some(b)) = (judged.first().map(|f| f.t_start_ms), judged.last().map(|f| f.t_start_ms)) {
        let third = (b - a) / 3.0;
        if b - a >= THIRDS_MIN_MS {
            out.push(group("time", "First third", &|f| f.t_start_ms < a + third));
            out.push(group("time", "Middle third", &|f| f.t_start_ms >= a + third && f.t_start_ms < b - third));
            out.push(group("time", "Last third", &|f| f.t_start_ms >= b - third));
        }
    }
    out
}

/// The same split over several sessions together.
pub fn pool_groups<'a>(sessions: impl IntoIterator<Item = &'a SessionData>) -> Vec<FlickGroup> {
    let mut out: Vec<FlickGroup> = Vec::new();
    for g in sessions.into_iter().flat_map(|d| &d.groups) {
        match out.iter_mut().find(|o| o.label == g.label) {
            Some(o) => {
                // a typical value, weighted by how many flicks each session adds
                if o.n + g.n > 0 {
                    o.settle_ms = (o.settle_ms * o.n as f64 + g.settle_ms * g.n as f64) / (o.n + g.n) as f64;
                }
                o.n += g.n;
                o.over += g.over;
                o.under += g.under;
            }
            None => out.push(g.clone()),
        }
    }
    out
}

/// Plain sentences for the differences between groups that are too big to be
/// luck. Several pairs are tested at once, so each has to clear a high bar.
pub fn group_differences(groups: &[FlickGroup]) -> Vec<String> {
    let find = |l: &str| groups.iter().find(|g| g.label == l && g.n >= GROUP_MIN);
    let mut out = Vec::new();
    for (la, lb) in [("To the left", "To the right"), ("Up", "Down"), ("Small (4 to 10°)", "Wide (20 to 45°)"), ("First third", "Last third")] {
        let (Some(a), Some(b)) = (find(la), find(lb)) else { continue };
        for (what, ka, kb) in [("go past the target", a.over, b.over), ("stop short", a.under, b.under)] {
            let (na, nb) = (a.n as f64, b.n as f64);
            let (pa, pb) = (ka as f64 / na, kb as f64 / nb);
            let p = (ka + kb) as f64 / (na + nb);
            let se = (p * (1.0 - p) * (1.0 / na + 1.0 / nb)).sqrt();
            if se > 0.0 && (pa - pb).abs() >= 0.10 && (pa - pb).abs() / se >= 2.6 {
                let (hi, ph, lo, pl) = if pa > pb { (la, pa, lb, pb) } else { (lb, pb, la, pa) };
                out.push(format!("{hi}: {:.0}% of flicks {what}, against {:.0}% for \"{}\".", ph * 100.0, pl * 100.0, lo.to_lowercase()));
            }
        }
    }
    out
}

/// Writes every session and calibration to two CSV files for a spreadsheet or
/// Python, and returns their folder.
pub fn export_csv(base: &Path) -> std::io::Result<PathBuf> {
    let dir = base.join("exports");
    std::fs::create_dir_all(&dir)?;
    let q = |s: &str| if s.contains([',', '"', '\n', '\r']) { format!("\"{}\"", s.replace('"', "\"\"")) } else { s.to_string() };
    let mut s = String::from("\u{feff}started,name,note,game,minutes,aim_minutes,dpi,sens,ads,cm_per_360,flicks,past_pct,short_pct,close_pct,settle_ms,typical_flick_deg,trigger_pulls,rounds,rounds_per_minute_setting,fired_moving_pct,est_miss_pct,in_game_accuracy_pct,hand_wobble_mm,wobble_pct_of_head,file\n");
    for e in list_sessions(base).iter().rev() {
        let Some(d) = &e.meta.data else { continue };
        let mut row: Vec<String> = [&d.started, &e.meta.name, &e.meta.note, &d.game].map(|t| q(t)).to_vec();
        for (v, digits) in [(d.minutes, 1), (d.aim_minutes, 1), (d.dpi, 0), (d.sens, 3), (d.ads, 2), (d.cm360, 2), (d.flicks_judged as f64, 0), (d.over_pct, 1), (d.under_pct, 1), (d.clean_pct, 1), (d.median_settle_ms, 0), (d.median_flick_deg, 1), (d.shots as f64, 0), (d.rounds as f64, 0), (d.rpm, 0), (d.moving_shot_pct, 1), (d.probable_miss_pct, 1)] {
            row.push(format!("{v:.digits$}"));
        }
        row.push(e.meta.accuracy.map(|a| format!("{a:.1}")).unwrap_or_default());
        // 0 means there was no slow aim to measure, so leave the cell empty
        row.push(if d.shake_mm > 0.0 { format!("{:.3}", d.shake_mm) } else { String::new() });
        row.push(if d.shake_mm > 0.0 { format!("{:.1}", d.shake_head_pct) } else { String::new() });
        row.push(q(&e.stem));
        s.push_str(&row.join(","));
        s.push('\n');
    }
    std::fs::write(dir.join("aim-lens-sessions.csv"), s)?;
    let mut c = String::from("\u{feff}date,game,dpi,start_sens,recommended_sens,recommended_cm_per_360,confidence,applied,value_is\n");
    for r in crate::calibrate::load_history(base) {
        c.push_str(&format!("{},{},{:.0},{:.3},{:.3},{:.2},{},{},{}\n", q(&r.date), q(&r.game_name), r.dpi, r.start_sens, r.recommended_sens, r.recommended_cm360, r.confidence.label(), if r.applied { "yes" } else { "no" }, r.what()));
    }
    std::fs::write(dir.join("aim-lens-calibrations.csv"), c)?;
    Ok(dir)
}

/// JSON has no NaN: a block with too few flicks is saved as null. Reading it
/// back as a plain number would fail, and with it the whole file.
fn gaps_as_nan<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<f32>, D::Error> {
    Ok(Vec::<Option<f32>>::deserialize(d)?.into_iter().map(|v| v.unwrap_or(f32::NAN)).collect())
}

/// Saved results that can't be read are only a cache: drop them and analyse
/// again, but never lose the name, note and settings next to them.
fn data_or_none<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<SessionData>, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    Ok(serde_json::from_value(v).ok())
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
    #[serde(default, deserialize_with = "data_or_none")]
    pub data: Option<SessionData>,
}

impl SessionMeta {
    /// Everything here that changes the analysis.
    fn overrides(&self) -> (Option<String>, [Option<f64>; 4]) {
        (self.game.clone(), [self.dpi, self.sens, self.ads, self.rpm])
    }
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
    /// Does it need analysing: never done, done by an older version, or done
    /// before a setting or mouse check that it depends on changed?
    pub fn stale(&self, cfg: &Config, checked_hz: f64, checked_steady: f64) -> bool {
        let Some(d) = self.meta.data.as_ref().filter(|_| self.fresh()) else { return true };
        let rpm_changed = d.rpm_from_settings && cfg.game(&d.game_id).map(|g| g.rpm != d.rpm).unwrap_or(false);
        let check_changed = d.signal_throttled && (d.checked_hz != checked_hz || (checked_hz > 0.0 && (d.checked_steady - checked_steady).abs() > 0.05));
        rpm_changed || check_changed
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
        // through a temporary file, so a crash can't leave half a file
        write_atomic(&meta_path(rec), &s);
    }
}

/// A file name for a new recording that no other recording has: two can start
/// in the same minute, and the second must not replace the first.
pub fn new_recording_path(dir: &Path, label: &str) -> PathBuf {
    let mut p = dir.join(format!("aim-{label}.aimrec"));
    let mut n = 2;
    while p.exists() {
        p = dir.join(format!("aim-{label}-{n}.aimrec"));
        n += 1;
    }
    p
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
    /// the fire rate is the game's current setting, not the session's own
    pub rpm_from_settings: bool,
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
    let mut own_rpm = meta.rpm;
    let (game_id, game) = match meta.game.as_ref().and_then(|id| cfg.game(id)) {
        // the user picked another game for this session: use that game's maths
        Some(g) if g.id != rec_game => {
            set.yaw = g.yaw;
            set.right_ads = g.right_ads;
            (g.id.clone(), g.name.clone())
        }
        _ => {
            set.yaw = r.get_f64("yaw", COD_YAW);
            own_rpm = own_rpm.or_else(|| r.header.get("rpm").and_then(|v| v.parse::<f64>().ok()).filter(|r| r.is_finite() && *r >= 0.0));
            set.right_ads = r.header.get("right_ads").map(|v| parse_bool(v)).unwrap_or(true);
            let name = r.header.get("game_name").cloned().filter(|n| !n.is_empty()).or_else(|| cfg.game(&rec_game).map(|g| g.name.clone())).unwrap_or_else(|| "Call of Duty".into());
            (rec_game, name)
        }
    };
    set.ads = if set.right_ads { meta.ads.unwrap_or_else(|| r.get_f64("ads", 1.0)) } else { 1.0 };
    // fire rate: the session's own, then the file's, then the game's current setting
    set.rpm = own_rpm.or_else(|| cfg.game(&game_id).map(|g| g.rpm)).unwrap_or(0.0);
    set.background = match r.header.get("background") {
        Some(v) => v == "1",
        None => !r.get("title").trim().is_empty(),
    };
    if let Some(mc) = read_mouse_check(base) {
        set.checked_hz = mc.0;
        set.checked_steady = mc.1;
    }
    SessionSetup { set, game_id, game, rpm_from_settings: own_rpm.is_none() }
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
            if f.t_start_ms < t0 {
                continue;
            }
            let k = ((f.t_start_ms - t0) / 300_000.0) as usize;
            if k >= 288 {
                continue; // cap at 24 hours to prevent huge allocations on corrupt timestamps
            }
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
        rpm_from_settings: setup.rpm_from_settings,
        right_ads: set.right_ads,
        checked_hz: set.checked_hz,
        checked_steady: set.checked_steady,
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
        groups: flick_groups(&judged),
        findings: sm.findings.iter().map(|f| FindingJ { level: level_name(&f.level).into(), title: f.title.clone(), text: f.text.clone() }).collect(),
    }
}

/// Analyse one recording with its current settings, cache the result next to
/// it, and rewrite its HTML report. Returns the data.
pub fn analyse_session(base: &Path, entry: &SessionEntry) -> Result<SessionData, String> {
    let r = rec::read(&entry.rec).map_err(|e| format!("Could not read {}: {}", entry.rec.display(), e))?;
    // the settings on disk, not the ones in `entry`: they may have been edited since
    let before = load_meta(&entry.rec);
    let setup = session_settings(base, &r, &before);
    let sm = analysis::analyze(&r.events, &setup.set);
    let data = session_data(&sm, &setup, &r.get("started"), &r.get("device"));
    if !entry.rec.exists() {
        return Err("The recording was deleted while it was being analysed.".into());
    }
    let mut meta = load_meta(&entry.rec);
    if meta.overrides() != before.overrides() {
        // edited while this ran: these results are already out of date
        return Ok(data);
    }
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
                games::sens_text(d.sens),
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
    write_atomic(
        &base.join("mousecheck.txt"),
        &format!("hz={:.0}\nsteady={:.1}\ngap_share={:.2}\nglitches={}\ndate={}\n", hz, steady, gap_share, glitches, date),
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
            g.rpm = 860.0;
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
    fn learns_a_window_title() {
        let mut c = Config::parse("game.cod.titles=Call of Duty\n");
        assert!(c.match_window("Warzone", "X").is_some());
        assert!(c.match_window("CoD, Season 1", "X").is_none());
        let g = c.games.iter_mut().find(|g| g.id == "cod").unwrap();
        g.learn_title("CoD, Season 1");
        g.learn_title("CoD, Season 1");
        assert_eq!(g.titles, "Call of Duty, CoD  Season 1");
        let c = Config::parse(&c.to_text());
        assert_eq!(c.match_window("CoD, Season 1", "X").map(|g| g.id.as_str()), Some("cod"));
    }

    #[test]
    fn titles_with_invisible_characters_are_tidied() {
        let real = "C\u{200b}a\u{200b}l\u{200b}l\u{200b} \u{200b}o\u{200b}f\u{200b} \u{200b}D\u{200b}u\u{200b}t\u{200b}y\u{200b}®\u{200b}\u{200b}";
        let c = Config::parse(&format!("game.cod.titles=Call of Duty, {real}, My window\ngame.cs2.titles=One, One more\n"));
        let titles = |id: &str| c.games.iter().find(|g| g.id == id).unwrap().titles.clone();
        assert_eq!(titles("cod"), "Call of Duty, My window");
        assert_eq!(titles("cs2"), "One, One more");
        assert_eq!(Config::default().match_window(real, "COD").map(|g| g.id.as_str()), Some("cod"));
    }

    #[test]
    fn a_game_is_known_by_its_program() {
        let mut c = Config::default();
        let id = |c: &Config, t: &str, e: &str| c.match_front(t, "X", e).map(|g| g.id.clone()).unwrap_or_default();
        assert_eq!(id(&c, "", "cod.exe"), "cod");
        assert_eq!(id(&c, "Some new name", "cod25-cod.exe"), "cod");
        assert_eq!(id(&c, "Call of Duty", ""), "cod");
        assert_eq!(id(&c, "", "notepad.exe"), "");
        // linking a window without a title
        let g = c.games.iter_mut().find(|g| g.id == "cs2").unwrap();
        g.learn_window("", "newgame.exe");
        g.learn_window("Odd title", "javaw.exe");
        assert_eq!(g.titles, "Counter-Strike 2, newgame.exe, Odd title");
        let c = Config::parse(&c.to_text());
        assert_eq!(id(&c, "", "NewGame.exe"), "cs2");
        assert_eq!(id(&c, "", "javaw.exe"), "");
        // a game that is switched off isn't recognised by its program either
        let c = Config::parse("game.cod.enabled=0\n");
        assert_eq!(id(&c, "", "cod.exe"), "");
    }

    #[test]
    fn groups_say_only_what_is_not_luck() {
        let g = |label: &str, n, over| FlickGroup { kind: "side".into(), label: label.into(), n, over, under: 0, settle_ms: 100.0 };
        assert!(group_differences(&[g("To the left", 40, 8), g("To the right", 40, 14)]).is_empty());
        assert!(group_differences(&[g("To the left", 10, 0), g("To the right", 10, 9)]).is_empty());
        let pooled = pool_groups(&[
            SessionData { groups: vec![g("To the left", 10, 1)], ..Default::default() },
            SessionData { groups: vec![g("To the left", 30, 5), g("Up", 0, 0)], ..Default::default() },
        ]);
        assert_eq!((pooled.len(), pooled[0].n, pooled[0].over), (2, 40, 6));
        let d = group_differences(&[g("To the left", 100, 10), g("To the right", 100, 35)]);
        assert_eq!(d.len(), 1);
        assert!(d[0].starts_with("To the right: 35%"), "{}", d[0]);
    }

    #[test]
    fn flicks_are_split_by_direction_and_size() {
        use crate::rec::Ev;
        // 25 flicks of 15° to the right, then 20 of 30° up, each with a stop
        let set = Settings::new(800.0, 5.0, 100.0);
        let (mut evs, mut t) = (Vec::new(), 0u64);
        for i in 0..45 {
            let (deg, up) = if i < 25 { (15.0, false) } else { (30.0, true) };
            let per_ms = (deg / set.deg_per_count() / 100.0) as i16;
            for _ in 0..100 {
                t += 1000;
                evs.push(Ev { t_us: t, dx: if up { 0 } else { per_ms }, dy: if up { -per_ms } else { 0 }, flags: rec::FOCUS, dev: 0 });
            }
            t += 700_000;
        }
        let sm = analysis::analyze(&evs, &set);
        let judged: Vec<&analysis::Flick> = sm.flicks.iter().collect();
        let gs = flick_groups(&judged);
        let n = |l: &str| gs.iter().find(|g| g.label.starts_with(l)).unwrap().n;
        assert_eq!((n("To the right"), n("To the left"), n("Up"), n("Down")), (25, 0, 20, 0));
        assert_eq!((n("Small"), n("Medium"), n("Wide")), (0, 25, 20));
        assert!(!gs.iter().any(|g| g.kind == "time"), "a one-minute session has no early and late part");
    }

    #[test]
    fn log_trim_keeps_whole_letters() {
        let base = std::env::temp_dir().join("aimlens_store_test_log");
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        // the middle byte falls inside an é
        std::fs::write(base.join("aimlens.log"), format!("x{}\nlast line\n", "é".repeat(1_100_000))).unwrap();
        log(&base, "test", "after");
        let l = read_log(&base, 10);
        assert_eq!(l.len(), 2);
        assert_eq!(l[0], "last line");
    }

    /// A recording with a stretch of only a few flicks, saved in `base`.
    fn quiet_end_session(base: &Path) -> PathBuf {
        let _ = std::fs::remove_dir_all(base);
        std::fs::create_dir_all(sessions_dir(base)).unwrap();
        let set = Settings::new(800.0, 6.0, 100.0);
        let evs = crate::synth::session(&crate::synth::Profile::good(), &set, 310.0, 3);
        let h: std::collections::BTreeMap<String, String> = [("sens", "6"), ("dpi", "800"), ("background", "1")].iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        let p = new_recording_path(&sessions_dir(base), "2026-12-22_17-35");
        let mut w = rec::Writer::create(&p, &h).unwrap();
        for e in &evs {
            w.push(e).unwrap();
        }
        w.finish().unwrap();
        p
    }

    #[test]
    fn results_with_a_gap_and_the_name_survive() {
        let base = std::env::temp_dir().join("aimlens_store_test_gap");
        let p = quiet_end_session(&base);
        assert!(new_recording_path(&sessions_dir(&base), "2026-12-22_17-35").ends_with("aim-2026-12-22_17-35-2.aimrec"));
        save_meta(&p, &SessionMeta { name: "new pad".into(), accuracy: Some(21.5), ..Default::default() });
        let d = analyse_session(&base, &list_sessions(&base)[0]).unwrap();
        assert!(d.over_by_block.iter().any(|v| v.is_nan()), "{:?}", d.over_by_block);
        let e = &list_sessions(&base)[0];
        assert!(e.fresh());
        assert_eq!((e.meta.name.as_str(), e.meta.accuracy), ("new pad", Some(21.5)));
        assert!(e.meta.data.as_ref().unwrap().over_by_block.iter().any(|v| v.is_nan()));
        // results that can't be read at all don't take the name with them
        std::fs::write(p.with_extension("json"), r#"{"name":"kept","note":"","dpi":null,"sens":null,"ads":null,"data":{"version":"?"}}"#).unwrap();
        let m = load_meta(&p);
        assert_eq!(m.name, "kept");
        assert!(m.data.is_none());
    }

    #[test]
    fn analysis_follows_settings() {
        let base = std::env::temp_dir().join("aimlens_store_test_follow");
        let p = quiet_end_session(&base);
        let mut cfg = Config::default();
        cfg.save(&base);
        let old = list_sessions(&base)[0].clone();
        let d = analyse_session(&base, &old).unwrap();
        assert!(d.rounds > d.shots, "{} {}", d.rounds, d.shots);
        assert!(!list_sessions(&base)[0].stale(&cfg, 0.0, 0.0));
        // a new fire rate or a mouse check makes the results stale
        cfg.games[0].rpm = 0.0;
        cfg.save(&base);
        write_mouse_check(&base, 1000.0, 99.0, 0.0, 0, "");
        assert!(list_sessions(&base)[0].stale(&cfg, 0.0, 0.0));
        let d = analyse_session(&base, &old).unwrap();
        assert_eq!(d.rounds, d.shots);
        assert_eq!(d.checked_hz, 1000.0);
        assert_eq!(d.checked_steady, 99.0);
        assert!(!list_sessions(&base)[0].stale(&cfg, d.checked_hz, d.checked_steady));
        // a 125 Hz background session is signal_throttled, so mouse check Hz and steadiness changes mark it stale
        let mut p125 = crate::synth::Profile::good();
        p125.poll_hz = 125.0;
        let evs125 = crate::synth::session(&p125, &Settings::new(800.0, 6.0, 100.0), 60.0, 4);
        let h125: std::collections::BTreeMap<String, String> = [("sens", "6"), ("dpi", "800"), ("background", "1")].iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        let path125 = new_recording_path(&sessions_dir(&base), "2026-12-22_18-00");
        let mut w125 = rec::Writer::create(&path125, &h125).unwrap();
        for e in &evs125 {
            w125.push(e).unwrap();
        }
        w125.finish().unwrap();
        let e125 = list_sessions(&base).into_iter().find(|e| e.rec == path125).unwrap();
        let d125 = analyse_session(&base, &e125).unwrap();
        assert!(d125.signal_throttled);
        let e125 = list_sessions(&base).into_iter().find(|e| e.rec == path125).unwrap();
        assert!(!e125.stale(&cfg, 1000.0, 99.0));
        assert!(e125.stale(&cfg, 250.0, 99.0));
        assert!(e125.stale(&cfg, 1000.0, 72.0));
        // settings changed on disk count, even when the caller holds an older copy
        let mut m = load_meta(&p);
        m.sens = Some(3.0);
        save_meta(&p, &m);
        assert_eq!(analyse_session(&base, &old).unwrap().sens, 3.0);
        // invalid numeric values in aimlens.ini are ignored
        let bad = Config::parse("dpi=0\nsens=-5\nads=NaN\nfov=inf\ngame.cod.sens=-2\ngame.cod.ads=0\ngame.cod.fov=-10\n");
        assert_eq!(bad.dpi, 800.0);
        assert_eq!(bad.game("cod").unwrap().sens, 6.0);
        assert_eq!(bad.game("cod").unwrap().ads, 1.0);
        assert_eq!(bad.game("cod").unwrap().fov, 100.0);
        // atomic status write leaves no temp file behind
        write_status(&base, &Status { state: "waiting".into(), ..Default::default() });
        assert_eq!(read_status(&base).unwrap().state, "waiting");
        assert!(!base.join("status.json.tmp").exists());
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
