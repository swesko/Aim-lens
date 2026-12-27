#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
//! Aim Lens Studio: the window. It reads what the tray recorder saved,
//! shows sessions, compares them and edits the settings. It never touches
//! the mouse or the game itself; the recorder does the listening.

mod pages;
#[allow(dead_code)]
mod theme;
#[allow(dead_code)]
mod widgets;

use aimlens::calibrate::{self, CalibrationRun};
use aimlens::store::{self, Config, SessionData, SessionEntry, Status};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tab {
    Overview,
    Sessions,
    Compare,
    Trends,
    AimTests,
    Calibrate,
    Mouse,
    Settings,
    Log,
}

pub struct Edit {
    pub stem: String,
    pub name: String,
    pub note: String,
    pub game: String,
    pub dpi: f64,
    pub sens: f64,
    pub ads: f64,
    /// accuracy the game showed, if the user knows it
    pub has_acc: bool,
    pub accuracy: f64,
    pub rpm: f64,
}

type AnalysisRx = Receiver<(String, Result<SessionData, String>)>;

pub struct Studio {
    pub base: PathBuf,
    pub cfg: Config,
    pub cfg_dirty_at: Option<f64>,
    pub sessions: Vec<SessionEntry>,
    pub current: Option<String>,
    pub compare: BTreeSet<String>,
    pub calibrations: Vec<CalibrationRun>,
    pub selected_cal: Option<String>,
    pub tab: Tab,
    pub status: Option<Status>,
    pub last_poll: f64,
    /// a recorder is running, but it doesn't report to this folder
    pub other_copy: bool,
    /// Windows' mouse acceleration, None when unknown
    pub pointer_precision: Option<bool>,
    pub opened_at: f64,
    /// recordings that couldn't be read, with the reason
    pub failed: BTreeMap<String, String>,
    /// smoothed curves for the Compare page, per session and analysis version
    pub kde: std::collections::HashMap<(String, u8), Vec<[f64; 2]>>,
    pub working: Option<(AnalysisRx, usize, usize)>,
    pub mouse_check: Option<(f64, f64, String)>,
    pub mousecheck_history: Vec<Vec<String>>,
    pub aimtest_history: Vec<Vec<String>>,
    pub log_lines: Vec<String>,
    pub log_filter: String,
    pub search: String,
    pub edit: Option<Edit>,
    pub confirm_delete: Option<String>,
    pub toast: Option<(String, f64)>,
    pub try_mult: f64,
    pub start_with_windows: bool,
    /// show only this game's sessions (game id), or all
    pub game_filter: Option<String>,
    /// the game opened on the Settings page
    pub open_game: Option<String>,
    /// show the list of windows seen in front on the Settings page
    pub show_recent: bool,
    pub first: bool,
    pub demo: bool,
}

pub fn now() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

impl Studio {
    fn new(base: PathBuf, demo: bool) -> Studio {
        let cfg = Config::load(&base);
        let mut s = Studio {
            base,
            cfg,
            cfg_dirty_at: None,
            sessions: Vec::new(),
            current: None,
            compare: BTreeSet::new(),
            calibrations: Vec::new(),
            selected_cal: None,
            tab: Tab::Overview,
            status: None,
            last_poll: 0.0,
            other_copy: false,
            pointer_precision: recorder::pointer_precision(),
            opened_at: now(),
            failed: BTreeMap::new(),
            kde: std::collections::HashMap::new(),
            working: None,
            mouse_check: None,
            mousecheck_history: Vec::new(),
            aimtest_history: Vec::new(),
            log_lines: Vec::new(),
            log_filter: String::new(),
            search: String::new(),
            edit: None,
            confirm_delete: None,
            toast: None,
            try_mult: 1.0,
            start_with_windows: recorder::start_with_windows(),
            game_filter: None,
            open_game: None,
            show_recent: false,
            first: true,
            demo,
        };
        s.status = store::read_status(&s.base);
        s.reload();
        s.analyse_stale();
        store::log(&s.base, "window", "Aim Lens window opened");
        s
    }

    pub fn reload(&mut self) {
        self.sessions = store::list_sessions(&self.base);
        if self.current.as_ref().map(|c| !self.sessions.iter().any(|e| &e.stem == c)).unwrap_or(true) {
            self.current = self.sessions.iter().find(|e| e.meta.data.is_some()).or(self.sessions.first()).map(|e| e.stem.clone());
        }
        self.compare.retain(|c| self.sessions.iter().any(|e| &e.stem == c));
        self.kde.clear();
        self.mouse_check = store::read_mouse_check(&self.base);
        self.mousecheck_history = store::read_csv(&self.base.join("mousecheck_history.csv"));
        self.aimtest_history = store::read_csv(&self.base.join("aimtest_history.csv"));
        self.calibrations = calibrate::load_history(&self.base);
        if self.selected_cal.as_ref().map(|id| !self.calibrations.iter().any(|r| &r.id == id)).unwrap_or(true) {
            self.selected_cal = self.calibrations.last().map(|r| r.id.clone());
        }
        self.log_lines = store::read_log(&self.base, 2000);
    }

    pub fn entry(&self, stem: &str) -> Option<&SessionEntry> {
        self.sessions.iter().find(|e| e.stem == stem)
    }

    /// The recording the recorder is writing right now, if any.
    pub fn recording_now(&self) -> Option<String> {
        self.status.as_ref().filter(|s| (s.state == "recording" || s.state == "analysing") && self.recorder_alive()).map(|s| s.file.clone()).filter(|f| !f.is_empty())
    }

    /// Analyses, in the background, every session whose saved result is
    /// missing, older than this version or out of date.
    pub fn analyse_stale(&mut self) {
        // settings not saved yet would make the results out of date again
        if self.working.is_some() || self.cfg_dirty_at.is_some() {
            return;
        }
        let (hz, steady) = self.mouse_check.as_ref().map(|m| (m.0, m.1)).unwrap_or((0.0, 0.0));
        let todo: Vec<SessionEntry> = self.sessions.iter().filter(|e| e.stale(&self.cfg, hz, steady) && !self.failed.contains_key(&e.stem)).cloned().collect();
        self.analyse(todo);
    }

    pub fn analyse(&mut self, mut todo: Vec<SessionEntry>) {
        // never analyse the file the recorder is still writing
        if let Some(busy) = self.recording_now() {
            todo.retain(|e| e.stem != busy);
        }
        if todo.is_empty() || self.working.is_some() {
            return;
        }
        let (tx, rx) = channel();
        let base = self.base.clone();
        let n = todo.len();
        std::thread::spawn(move || {
            for e in todo {
                let r = store::analyse_session(&base, &e);
                if tx.send((e.stem.clone(), r)).is_err() {
                    break;
                }
            }
        });
        self.working = Some((rx, 0, n));
    }

    fn poll(&mut self, ctx: &egui::Context) {
        let t = now();
        if let Some((rx, done, total)) = &mut self.working {
            let mut finished = false;
            loop {
                match rx.try_recv() {
                    Ok((stem, r)) => {
                        *done += 1;
                        match r {
                            Ok(_) => store::log(&self.base, "window", &format!("analysed {}", stem)),
                            Err(e) => {
                                store::log(&self.base, "window", &format!("could not analyse {}: {}", stem, e));
                                self.failed.insert(stem, e);
                            }
                        }
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        finished = true;
                        break;
                    }
                }
            }
            if *done >= *total || finished {
                self.working = None;
                self.reload();
                // sessions edited in the meantime
                self.analyse_stale();
            }
            ctx.request_repaint_after(std::time::Duration::from_millis(200));
        }
        if t - self.last_poll > 1.0 {
            self.last_poll = t;
            let before = self.status.as_ref().map(|s| s.state.clone());
            let was_file = self.status.as_ref().map(|s| s.file.clone()).unwrap_or_default();
            self.status = store::read_status(&self.base);
            let after = self.status.as_ref().map(|s| s.state.clone());
            // give a recorder that just started time to report
            self.other_copy = !self.demo && t - self.opened_at > 12.0 && !self.recorder_alive() && recorder::running();
            // a recording just ended: pick up the new session
            let busy = |s: Option<&str>| matches!(s, Some("recording") | Some("analysing"));
            // (or the next one started straight away)
            let now_file = self.status.as_ref().map(|s| s.file.clone()).unwrap_or_default();
            let next_started = busy(after.as_deref()) && !now_file.is_empty() && now_file != was_file;
            if busy(before.as_deref()) && (!busy(after.as_deref()) || next_started) {
                self.reload();
                if !was_file.is_empty() && self.sessions.iter().any(|e| e.stem == was_file) {
                    self.current = Some(was_file);
                    self.toast("Your new session is ready.");
                } else if !was_file.is_empty() {
                    self.toast("That recording had too little movement, so it wasn't kept.");
                }
                self.analyse_stale();
            }
            // a sensitivity calibration just ended: jump straight to its result
            if before.as_deref() == Some("calibrate") && after.as_deref() != Some("calibrate") {
                let prev_len = self.calibrations.len();
                self.reload();
                if self.calibrations.len() > prev_len {
                    self.selected_cal = self.calibrations.last().map(|r| r.id.clone());
                    self.tab = Tab::Calibrate;
                    self.toast("Calibration complete.");
                }
            }
            if self.tab == Tab::Log {
                self.log_lines = store::read_log(&self.base, 2000);
            }
            let ended_tool = (before.as_deref() == Some("aimtest") && after.as_deref() != Some("aimtest"))
                || (before.as_deref() == Some("check") && after.as_deref() != Some("check"));
            if ended_tool {
                self.reload();
                self.analyse_stale();
            }
        }
        // save settings a moment after the last change
        if let Some(at) = self.cfg_dirty_at {
            if t - at > 0.6 && !ctx.input(|i| i.pointer.any_down()) {
                self.cfg.save(&self.base);
                self.cfg_dirty_at = None;
                let on: Vec<String> = self.cfg.games.iter().filter(|g| g.enabled).map(|g| format!("{} {}", g.name, g.sens)).collect();
                store::log(&self.base, "window", &format!("settings saved: DPI {}, games: {}", self.cfg.dpi, on.join(", ")));
                self.toast("Saved. New recordings use these settings.");
                self.analyse_stale();
            }
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(1000));
    }

    pub fn toast(&mut self, text: &str) {
        self.toast = Some((text.to_string(), now()));
    }

    pub fn recorder_alive(&self) -> bool {
        match &self.status {
            Some(s) => s.state != "off" && store::unix_now().saturating_sub(s.updated_unix) < 10,
            None => false,
        }
    }

    /// Quits the copy from the other folder and starts this folder's recorder.
    pub fn take_over(&mut self) {
        recorder::take_over(&self.base);
        self.opened_at = now();
        self.other_copy = false;
        self.toast("Switching to the Aim Lens in this folder.");
    }

    pub fn send(&mut self, cmd: usize) {
        if self.demo {
            self.toast("Demo mode: the recorder isn't running.");
            return;
        }
        match recorder::send(&self.base, cmd) {
            Ok(()) => {}
            Err(e) => self.toast(&e),
        }
    }
}

impl eframe::App for Studio {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if self.first {
            self.first = false;
            #[cfg(windows)]
            recorder::dark_title_bar();
        }
        self.poll(&ctx);
        pages::frame(self, ui);
    }

    /// A setting changed just before the window closes still has to be saved.
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if self.cfg_dirty_at.take().is_some() {
            self.cfg.save(&self.base);
        }
    }
}

fn base_dir() -> PathBuf {
    std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_path_buf())).unwrap_or_else(|| PathBuf::from("."))
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut base = base_dir();
    let demo = args.iter().any(|a| a == "--demo");
    if let Some(i) = args.iter().position(|a| a == "--home") {
        if let Some(p) = args.get(i + 1) {
            base = PathBuf::from(p);
        }
    }
    if demo {
        base = make_demo_home();
    }
    // make sure the recorder runs, so recording keeps working after this window closes
    if !demo {
        recorder::ensure_running(&base);
    }
    let icon = egui::IconData { rgba: theme::icon_rgba(64), width: 64, height: 64 };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Aim Lens")
            .with_app_id("aimlens")
            .with_inner_size([1280.0, 860.0])
            .with_min_inner_size([900.0, 600.0])
            .with_icon(std::sync::Arc::new(icon)),
        persist_window: false,
        ..Default::default()
    };
    let r = eframe::run_native(
        "Aim Lens",
        options,
        Box::new(move |cc| {
            theme::apply(&cc.egui_ctx);
            Ok(Box::new(Studio::new(base, demo)))
        }),
    );
    if let Err(e) = r {
        eprintln!("window error: {e}");
    }
}

/// A folder with simulated sessions, to look around without playing.
fn make_demo_home() -> PathBuf {
    use aimlens::analysis::Settings;
    use aimlens::synth::{self, Profile};
    let home = std::env::temp_dir().join("aimlens-demo");
    let sess = store::sessions_dir(&home);
    if !sess.exists() {
        let _ = std::fs::create_dir_all(&sess);
        let profiles = [
            ("2026-12-18 21:10", 5.0, Profile::high_sens(), "cod"),
            ("2026-12-19 20:40", 5.0, Profile::trigger_happy(), "cod"),
            ("2026-12-20 22:05", 4.5, Profile::good(), "cod"),
            ("2026-12-21 21:30", 3.1, Profile::low_sens(), "cod"),
            ("2026-12-22 16:54", 3.1, Profile::good(), "cod"),
            ("2026-12-23 20:15", 0.3, Profile::high_sens(), "valorant"),
        ];
        let cfg = {
            let mut c = Config { dpi: 1600.0, ..Default::default() };
            for g in c.games.iter_mut() {
                match g.id.as_str() {
                    "cod" => { g.sens = 3.1; g.ads = 0.55; }
                    "valorant" => g.sens = 0.3,
                    _ => {}
                }
            }
            c
        };
        for (i, (date, sens, p, game)) in profiles.iter().enumerate() {
            let gp = cfg.game(game).unwrap();
            let mut set = Settings::new(1600.0, *sens, 100.0);
            set.yaw = gp.yaw;
            let evs = synth::session(p, &set, 900.0, 40 + i as u64);
            let mut h = std::collections::BTreeMap::new();
            h.insert("started".to_string(), date.to_string());
            h.insert("dpi".to_string(), "1600".to_string());
            h.insert("sens".to_string(), sens.to_string());
            h.insert("ads".to_string(), if *game == "cod" { "0.55" } else { "1" }.to_string());
            h.insert("game".to_string(), gp.id.clone());
            h.insert("game_name".to_string(), gp.name.clone());
            h.insert("yaw".to_string(), gp.yaw.to_string());
            h.insert("title".to_string(), gp.titles.clone());
            h.insert("background".to_string(), "0".to_string());
            let stem = format!("aim-{}", date.replace(' ', "_").replace(':', "-"));
            let path = sess.join(format!("{stem}.aimrec"));
            if let Ok(mut w) = aimlens::rec::Writer::create(&path, &h) {
                for e in &evs {
                    let _ = w.push(e);
                }
                let _ = w.finish();
            }
            // accuracy as the game might have shown it
            let acc = [Some(17.5), Some(15.0), Some(22.0), Some(23.5), Some(25.0), None][i];
            if acc.is_some() {
                store::save_meta(&path, &store::SessionMeta { accuracy: acc, ..Default::default() });
            }
        }
        cfg.save(&home);
        store::write_mouse_check(&home, 1000.0, 99.2, 0.0, 0, "2026-12-22 17:20");
        store::append_csv(&home.join("aimtest_history.csv"), &["2026-12-21 18:00".into(), "4.25".into(), "2.10".into(), "1.95".into(), "1.70".into(), "0.85:25:3:520:12".into(), "1.00:25:5:540:20".into(), "1.15:25:8:560:31".into()]);
        store::append_csv(&home.join("aimtest_history.csv"), &["2026-12-22 18:00".into(), "4.25".into(), "2.25".into(), "2.05".into(), "1.80".into(), "0.85:25:2:500:10".into(), "1.00:25:4:520:18".into(), "1.15:25:7:540:28".into()]);
        calibrate::save_history(
            &home,
            &[
                calibrate::demo_run("2026-12-21_19-10", "2026-12-21 19:10", "cod", "Call of Duty", 1600.0, 0.0066, 5.0, 3.35, true),
                calibrate::demo_run("2026-12-22_19-30", "2026-12-22 19:30", "cod", "Call of Duty", 1600.0, 0.0066, 3.4, 3.1, false),
                calibrate::demo_run("2026-12-23_19-05", "2026-12-23 19:05", "cod", "Call of Duty", 1600.0, 0.0066, 3.1, 3.2, false),
                calibrate::demo_ads_run("2026-12-23_19-20", "2026-12-23 19:20", 1600.0, 3.2, 0.55, 0.68),
                calibrate::demo_run("2026-12-23_20-45", "2026-12-23 20:45", "valorant", "Valorant", 1600.0, 0.07, 0.30, 0.22, false),
            ],
        );
        store::log(&home, "demo", "demo folder made");
    }
    home
}

/// Talking to the tray recorder (AimLens.exe).
mod recorder {
    use std::path::Path;

    #[cfg(windows)]
    use windows_sys::Win32::UI::WindowsAndMessaging::{FindWindowW, PostMessageW, SystemParametersInfoW, SPI_GETMOUSE, WM_COMMAND};

    #[cfg(windows)]
    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    #[cfg(windows)]
    fn find() -> windows_sys::Win32::Foundation::HWND {
        let cls = wide("AimLensMain");
        unsafe { FindWindowW(cls.as_ptr(), std::ptr::null()) }
    }

    #[cfg(windows)]
    pub fn ensure_running(base: &Path) {
        if find().is_null() {
            let exe = base.join("AimLens.exe");
            if exe.exists() {
                let _ = std::process::Command::new(exe).arg("--tray").spawn();
            }
        }
    }

    #[cfg(not(windows))]
    pub fn ensure_running(_base: &Path) {}

    #[cfg(windows)]
    pub fn running() -> bool {
        !find().is_null()
    }

    #[cfg(not(windows))]
    pub fn running() -> bool {
        false
    }

    #[cfg(windows)]
    pub fn take_over(base: &Path) {
        let h = find();
        if !h.is_null() {
            unsafe { PostMessageW(h, WM_COMMAND, aimlens::store::cmd::QUIT, 0) };
        }
        let base = base.to_path_buf();
        std::thread::spawn(move || {
            for _ in 0..50 {
                std::thread::sleep(std::time::Duration::from_millis(100));
                if find().is_null() {
                    break;
                }
            }
            // its process ends a moment after its window
            std::thread::sleep(std::time::Duration::from_millis(500));
            ensure_running(&base);
        });
    }

    #[cfg(not(windows))]
    pub fn take_over(_base: &Path) {}

    #[cfg(windows)]
    pub fn send(base: &Path, cmd: usize) -> Result<(), String> {
        let mut h = find();
        if h.is_null() {
            ensure_running(base);
            for _ in 0..30 {
                std::thread::sleep(std::time::Duration::from_millis(100));
                h = find();
                if !h.is_null() {
                    break;
                }
            }
        }
        if h.is_null() {
            return Err("The recorder (AimLens.exe) isn't running. Put it next to this window's .exe and start it.".into());
        }
        unsafe { PostMessageW(h, WM_COMMAND, cmd, 0) };
        Ok(())
    }

    #[cfg(not(windows))]
    pub fn send(_base: &Path, _cmd: usize) -> Result<(), String> {
        Err("The recorder only runs on Windows.".into())
    }

    #[cfg(windows)]
    const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";

    #[cfg(windows)]
    pub fn start_with_windows() -> bool {
        use windows_sys::Win32::System::Registry::*;
        let key = wide(RUN_KEY);
        let val = wide("AimLens");
        let mut size = 0u32;
        unsafe { RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), val.as_ptr(), RRF_RT_REG_SZ, std::ptr::null_mut(), std::ptr::null_mut(), &mut size) == 0 }
    }

    /// Is Windows' "Enhance pointer precision" (mouse acceleration) on?
    #[cfg(windows)]
    pub fn pointer_precision() -> Option<bool> {
        let mut v = [0i32; 3];
        let ok = unsafe { SystemParametersInfoW(SPI_GETMOUSE, 0, v.as_mut_ptr() as *mut _, 0) };
        (ok != 0).then_some(v[2] != 0)
    }

    #[cfg(not(windows))]
    pub fn pointer_precision() -> Option<bool> {
        None
    }

    #[cfg(not(windows))]
    pub fn start_with_windows() -> bool {
        false
    }

    /// Adds or removes the recorder from the user's startup programs
    /// (HKEY_CURRENT_USER, no administrator rights needed).
    #[cfg(windows)]
    pub fn set_start_with_windows(base: &Path, on: bool) -> bool {
        use windows_sys::Win32::System::Registry::*;
        let key = wide(RUN_KEY);
        let val = wide("AimLens");
        unsafe {
            if on {
                let cmd = format!("\"{}\" --tray", base.join("AimLens.exe").display());
                let data = wide(&cmd);
                RegSetKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), val.as_ptr(), REG_SZ, data.as_ptr() as *const _, (data.len() * 2) as u32) == 0
            } else {
                RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), val.as_ptr()) == 0
            }
        }
    }

    #[cfg(not(windows))]
    pub fn set_start_with_windows(_base: &Path, _on: bool) -> bool {
        false
    }

    /// Dark title bar on this program's own windows (not whatever window
    /// happens to be in front while it starts).
    #[cfg(windows)]
    pub fn dark_title_bar() {
        use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM};
        use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
        use windows_sys::Win32::System::Threading::GetCurrentThreadId;
        use windows_sys::Win32::UI::WindowsAndMessaging::{EnumThreadWindows, IsWindowVisible};
        unsafe extern "system" fn each(h: HWND, _: LPARAM) -> BOOL {
            if IsWindowVisible(h) != 0 {
                let on: i32 = 1;
                DwmSetWindowAttribute(h, 20, &on as *const i32 as *const _, 4);
            }
            1
        }
        unsafe { EnumThreadWindows(GetCurrentThreadId(), Some(each), 0) };
    }

    pub fn open(p: &Path) {
        #[cfg(windows)]
        {
            use windows_sys::Win32::UI::Shell::ShellExecuteW;
            let w = wide(&p.to_string_lossy());
            let op = wide("open");
            unsafe { ShellExecuteW(std::ptr::null_mut(), op.as_ptr(), w.as_ptr(), std::ptr::null(), std::ptr::null(), 1) };
        }
        #[cfg(not(windows))]
        {
            let _ = std::process::Command::new("xdg-open").arg(p).spawn();
        }
    }
}

pub use recorder::{open as open_path, set_start_with_windows};
