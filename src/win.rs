//! The tray recorder: listens to the mouse through Raw Input while the game
//! is in front, runs the aim test and the mouse check, and writes what it
//! sees for Aim Lens Studio (the window) to show.
//!
//! Anti-cheat notes, by design:
//! - mouse data comes only from RegisterRawInputDevices/GetRawInputData, the
//!   standard Windows input API that any program may use;
//! - the game is recognised by the title, class and program name of the window in
//!   front, or of the open windows while no game is in front
//!   (GetForegroundWindow, EnumWindows, GetWindowTextW, GetClassNameW). Program
//!   names come from the Toolhelp list of running programs, the one Task
//!   Manager shows. No process handle is opened;
//! - nothing is injected, no game memory is read, nothing is drawn over the
//!   game, no input is sent, no hooks are installed.

#![allow(non_snake_case)]

use crate::analysis::{self, Settings};
use crate::calibrate::{self, CalibrationRun, CalibrationSession, RoundAdvance, StageWinner, STAGES, TARGETS_PER_ROUND as CAL_TARGETS_PER_ROUND};
use crate::rec::{self, Ev};
use crate::report;
use crate::games;
use crate::store::{self, Config, GameProfile, Status};
use crate::synth::Rng;
use std::collections::BTreeMap;
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows_sys::Win32::System::SystemInformation::GetLocalTime;
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::HiDpi::GetDpiForSystem;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture, VK_ESCAPE, VK_SPACE};
use windows_sys::Win32::UI::Input::*;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const RI_LEFT_DOWN: u16 = 0x0001;
const RI_LEFT_UP: u16 = 0x0002;
const RI_RIGHT_DOWN: u16 = 0x0004;
const RI_RIGHT_UP: u16 = 0x0008;
const MOUSE_ABSOLUTE: u16 = 0x0001;
const RIDEV_INPUTSINK_: u32 = 0x0000_0100;
const RIDEV_REMOVE_: u32 = 0x0000_0001;
const RID_INPUT_: u32 = 0x1000_0003;
const RIDI_DEVICENAME_: u32 = 0x2000_0007;
const NIN_BALLOONUSERCLICK_: u32 = WM_USER + 5;

const WM_TRAY: u32 = WM_APP + 1;
const ID_TIMER: usize = 1;
/// Commands, from the tray menu or from Studio (WM_COMMAND).
pub const CMD_TOGGLE_REC: usize = store::cmd::TOGGLE_REC;
pub const CMD_AIMTEST: usize = store::cmd::AIMTEST;
pub const CMD_OPEN_STUDIO: usize = store::cmd::OPEN_STUDIO;
pub const CMD_CHECK: usize = store::cmd::CHECK;
pub const CMD_CALIBRATE: usize = store::cmd::CALIBRATE;
pub const CMD_CALIBRATE_ADS: usize = store::cmd::CALIBRATE_ADS;
pub const CMD_QUIT: usize = store::cmd::QUIT;
pub const CMD_START_REC: usize = store::cmd::START_REC;
pub const CMD_STOP_REC: usize = store::cmd::STOP_REC;
/// a finished recording was analysed on the side thread (wparam 1 = ok)
const WM_ANALYSED: u32 = WM_APP + 2;

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn qpc() -> i64 {
    let mut v = 0i64;
    unsafe { QueryPerformanceCounter(&mut v) };
    v
}

fn now_label(file: bool) -> String {
    let mut st: SYSTEMTIME = unsafe { std::mem::zeroed() };
    unsafe { GetLocalTime(&mut st) };
    if file {
        format!("{:04}-{:02}-{:02}_{:02}-{:02}", st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute)
    } else {
        format!("{:04}-{:02}-{:02} {:02}:{:02}", st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute)
    }
}

fn open_path(p: &Path) {
    let w = wide(&p.to_string_lossy());
    let op = wide("open");
    unsafe { ShellExecuteW(null_mut(), op.as_ptr(), w.as_ptr(), null(), null(), SW_SHOWNORMAL) };
}

fn message(hwnd: HWND, text: &str) {
    let t = wide(text);
    let c = wide("Aim Lens");
    unsafe { MessageBoxW(hwnd, t.as_ptr(), c.as_ptr(), MB_OK | MB_ICONINFORMATION) };
}

fn register_mouse(target: HWND, sink: bool) -> bool {
    let d = RAWINPUTDEVICE { usUsagePage: 1, usUsage: 2, dwFlags: if sink { RIDEV_INPUTSINK_ } else { 0 }, hwndTarget: target };
    unsafe { RegisterRawInputDevices(&d, 1, std::mem::size_of::<RAWINPUTDEVICE>() as u32) != 0 }
}

fn unregister_mouse() {
    let d = RAWINPUTDEVICE { usUsagePage: 1, usUsage: 2, dwFlags: RIDEV_REMOVE_, hwndTarget: null_mut() };
    unsafe { RegisterRawInputDevices(&d, 1, std::mem::size_of::<RAWINPUTDEVICE>() as u32) };
}

struct Raw {
    dev: HANDLE,
    dx: i32,
    dy: i32,
    buttons: u16,
    absolute: bool,
}

fn read_raw(lparam: LPARAM) -> Option<Raw> {
    unsafe {
        let mut buf = [0u64; 16]; // 128 bytes, aligned, larger than RAWINPUT for a mouse
        let mut size = std::mem::size_of_val(&buf) as u32;
        let got = GetRawInputData(lparam as HRAWINPUT, RID_INPUT_, buf.as_mut_ptr() as *mut c_void, &mut size, std::mem::size_of::<RAWINPUTHEADER>() as u32);
        if got == u32::MAX || got == 0 {
            return None;
        }
        let ri = &*(buf.as_ptr() as *const RAWINPUT);
        if ri.header.dwType != 0 {
            return None; // not a mouse
        }
        let m = &ri.data.mouse;
        Some(Raw {
            dev: ri.header.hDevice,
            dx: m.lLastX,
            dy: m.lLastY,
            buttons: m.Anonymous.Anonymous.usButtonFlags,
            absolute: m.usFlags & MOUSE_ABSOLUTE != 0,
        })
    }
}

fn device_label(h: HANDLE) -> String {
    unsafe {
        let mut n = 0u32;
        GetRawInputDeviceInfoW(h, RIDI_DEVICENAME_, null_mut(), &mut n);
        if n == 0 || n > 1024 {
            return String::new();
        }
        let mut buf = vec![0u16; n as usize + 1];
        GetRawInputDeviceInfoW(h, RIDI_DEVICENAME_, buf.as_mut_ptr() as *mut c_void, &mut n);
        let s = String::from_utf16_lossy(&buf).to_uppercase();
        let vid = s.find("VID_").map(|i| s[i + 4..].chars().take(4).collect::<String>());
        let pid = s.find("PID_").map(|i| s[i + 4..].chars().take(4).collect::<String>());
        match (vid, pid) {
            (Some(v), Some(p)) => format!("USB device {}:{}", v, p),
            _ => "mouse".to_string(),
        }
    }
}

use crate::games::sens_text as fmt;

// ---------------------------------------------------------------- state

struct Session {
    writer: rec::Writer,
    path: PathBuf,
    game: GameProfile,
    start_qpc: i64,
    auto: bool,
    last_game_tick: u64,
    /// rounds fired, held fire counted by the weapon's fire rate
    rounds: u64,
    /// when the left button went down, while it is held
    down_us: Option<u64>,
    moves_since_tick: u64,
    rate: u64,
    started_tick: u64,
    /// the file couldn't be written (disk full, drive gone)
    write_failed: bool,
    /// ticks in a row with the game in front and no mouse movement at all
    still_ticks: u32,
    moved: bool,
}

struct App {
    hwnd: HWND,
    hinst: HINSTANCE,
    icon: HICON,
    scale: f64,
    base: PathBuf,
    cfg: Config,
    session: Option<Session>,
    devices: Vec<HANDLE>,
    device_names: Vec<String>,
    qpc_freq: i64,
    cur_flags: u8,
    tick: u64,
    last_status: String,
    test: Option<Box<AimTest>>,
    calibrate: Option<Box<CalibrationWindow>>,
    check: Option<Box<MouseCheck>>,
    /// the known game whose window is in front, if any
    game_in_front: Option<GameProfile>,
    /// a known game that is open behind other windows
    open_game: String,
    /// recording was stopped by hand: don't start by itself until the game
    /// has been away from the front for a while
    paused: bool,
    /// last tick with a known game in front
    front_tick: u64,
    /// a finished recording being analysed on the side thread
    analysing: String,
    /// recordings the side threads haven't finished yet
    analysing_n: usize,
    /// windows seen in front lately (for setting up a game in the window)
    recent: Vec<store::RecentWindow>,
    front: (String, String),
    /// the program that owns the window in front
    front_pid: u32,
    front_exe: String,
    /// message Explorer sends when the taskbar comes back after a restart
    taskbar_msg: u32,
}

static mut APP: *mut App = null_mut();
fn app() -> &'static mut App {
    unsafe { &mut *APP }
}

fn s(v: f64) -> i32 {
    (v * app().scale).round() as i32
}

fn make_font(size_pt: f64, bold: bool, scale: f64) -> HFONT {
    let face = wide("Segoe UI");
    unsafe {
        CreateFontW(
            -((size_pt * 96.0 / 72.0 * scale).round() as i32), 0, 0, 0,
            if bold { 600 } else { 400 }, 0, 0, 0, 1, 0, 0, 5 /*CLEARTYPE*/, 0, face.as_ptr(),
        )
    }
}

fn log(msg: &str) {
    store::log(&app().base, "recorder", msg);
}

/// Opens Aim Lens Studio, the window. It sits next to this .exe.
fn open_studio() {
    let a = app();
    let exe = a.base.join("AimLensStudio.exe");
    if exe.exists() {
        open_path(&exe);
    } else {
        message(a.hwnd, "AimLensStudio.exe was not found next to AimLens.exe. Put both files in the same folder.");
    }
}

fn start_session(auto: bool) {
    let a = app();
    if a.session.is_some() || a.test.is_some() || a.calibrate.is_some() || a.check.is_some() {
        return;
    }
    a.cfg = Config::load(&a.base);
    // the game in front, or for a recording started by hand, the main game
    let game = match a.game_in_front.as_ref().and_then(|g| a.cfg.game(&g.id)) {
        Some(g) => g.clone(),
        None => a.cfg.main_game().clone(),
    };
    let dir = store::sessions_dir(&a.base);
    let _ = std::fs::create_dir_all(&dir);
    let path = store::new_recording_path(&dir, &now_label(true));
    let mut hdr = BTreeMap::new();
    hdr.insert("app".to_string(), format!("Aim Lens {}", env!("CARGO_PKG_VERSION")));
    hdr.insert("started".to_string(), now_label(false));
    hdr.insert("dpi".to_string(), fmt(a.cfg.dpi));
    hdr.insert("game".to_string(), game.id.clone());
    hdr.insert("game_name".to_string(), game.name.clone());
    hdr.insert("sens".to_string(), fmt(game.sens));
    hdr.insert("ads".to_string(), fmt(game.ads));
    hdr.insert("fov".to_string(), fmt(game.fov));
    hdr.insert("yaw".to_string(), game.yaw.to_string());
    hdr.insert("right_ads".to_string(), if game.right_ads { "1" } else { "0" }.to_string());
    hdr.insert("rpm".to_string(), fmt(game.rpm));
    hdr.insert("title".to_string(), game.titles.clone());
    hdr.insert("background".to_string(), "1".to_string());
    let writer = match rec::Writer::create(&path, &hdr) {
        Ok(w) => w,
        Err(e) => {
            log(&format!("could not create {}: {}", path.display(), e));
            start_failed(auto, &format!("Could not create {}: {}. Put Aim Lens in a folder you can write to, such as Documents\\AimLens.", path.display(), e));
            return;
        }
    };
    a.devices.clear();
    a.device_names.clear();
    if !register_mouse(a.hwnd, true) {
        log("Windows refused to register for mouse input");
        drop(writer);
        let _ = std::fs::remove_file(&path);
        start_failed(auto, "Windows did not allow listening to the mouse. Try starting Aim Lens again.");
        return;
    }
    a.paused = false;
    log(&format!(
        "recording started: {} ({}), DPI {}, sens {}, ADS {}, {} rounds per minute",
        game.name,
        if auto { "game came to the front" } else { "started by hand" },
        fmt(a.cfg.dpi), fmt(game.sens), fmt(game.ads), fmt(game.rpm)
    ));
    a.session = Some(Session { writer, path, game, start_qpc: qpc(), auto, last_game_tick: a.tick, rounds: 0, down_us: None, moves_since_tick: 0, rate: 0, started_tick: a.tick, write_failed: false, still_ticks: 0, moved: false });
    write_status(true);
}

/// Says why a recording couldn't start. Auto-record says it with a balloon,
/// because a message box would take the focus from the game, and tries again
/// only after the game was left.
fn start_failed(auto: bool, text: &str) {
    let a = app();
    a.paused = true;
    a.front_tick = a.tick;
    if auto {
        balloon("Aim Lens can't record", text);
    } else {
        message(a.hwnd, text);
    }
}

/// Stopped with the button or the menu. The game may still be in front, so
/// auto-record would start again at once if it weren't paused.
fn stop_by_hand() {
    let a = app();
    if a.session.is_some() {
        a.paused = a.cfg.auto;
        a.front_tick = a.tick;
        stop_session();
    }
}

fn stop_session() {
    let a = app();
    let Some(mut sess) = a.session.take() else { return };
    unregister_mouse();
    if let Some(d) = sess.down_us.take() {
        let now_us = ((qpc() - sess.start_qpc) as i128 * 1_000_000 / a.qpc_freq as i128).max(0) as u64;
        sess.rounds += analysis::rounds_in_hold(now_us.saturating_sub(d) as f64 / 1000.0, sess.game.rpm) as u64;
    }
    let count = sess.writer.count;
    let path = sess.path.clone();
    let _ = sess.writer.finish();
    let mins = (a.tick - sess.started_tick) as f64 / 240.0;
    if count < 500 {
        let _ = std::fs::remove_file(&path);
        log(&format!("recording stopped after {:.1} min with too little movement ({} mouse reports); not kept", mins, count));
        write_status(true);
        return;
    }
    log(&format!("recording stopped after {:.1} min, {} mouse reports, about {} rounds", mins, count, sess.rounds));
    let stem = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let entry = store::SessionEntry { stem: stem.clone(), meta: store::load_meta(&path), size: 0, rec: path };
    // analyse on a side thread, so the tray stays responsive on long sessions
    a.analysing = stem;
    a.analysing_n += 1;
    write_status(true);
    let base = a.base.clone();
    let hwnd = a.hwnd as isize;
    std::thread::spawn(move || {
        let ok = match store::analyse_session(&base, &entry) {
            Ok(d) => {
                store::log(&base, "recorder", &format!("analysed {}: {} flicks judged, {:.0}% past, {:.0}% short, wobble {:.2} mm", entry.stem, d.flicks_judged, d.over_pct, d.under_pct, d.shake_mm));
                1
            }
            Err(e) => {
                store::log(&base, "recorder", &format!("analysis failed: {}", e));
                0
            }
        };
        unsafe { PostMessageW(hwnd as HWND, WM_ANALYSED, ok, 0) };
    });
}

/// Windows is shutting down or signing out: save the file without analysing
/// it (the window analyses it next time it opens).
fn end_session_quick() {
    let a = app();
    let Some(sess) = a.session.take() else { return };
    unregister_mouse();
    let count = sess.writer.count;
    let _ = sess.writer.finish();
    if count < 500 {
        let _ = std::fs::remove_file(&sess.path);
    }
    log("Windows is shutting down: recording saved, it will be analysed when the window opens");
}

fn write_status(force: bool) {
    let a = app();
    let game = a.cur_flags & rec::FOCUS != 0;
    let mut st = Status { game_in_front: game, updated_unix: store::unix_now(), ..Default::default() };
    st.version = env!("CARGO_PKG_VERSION").into();
    st.game = a.game_in_front.as_ref().map(|g| g.name.clone()).unwrap_or_default();
    st.open_game = a.open_game.clone();
    st.paused = a.paused;
    st.front_title = a.front.0.clone();
    st.front_class = a.front.1.clone();
    st.recent = a.recent.clone();
    if let Some(sess) = &a.session {
        st.state = "recording".into();
        st.game = sess.game.name.clone();
        st.file = sess.path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        st.secs = (a.tick - sess.started_tick) / 4;
        st.reports_per_s = sess.rate;
        st.shots = sess.rounds;
        st.no_mouse = !sess.moved && sess.still_ticks >= NO_MOUSE_TICKS;
        st.mb = sess.writer.count as f64 * 10.0 / 1e6;
        st.device = a.device_names.first().cloned().unwrap_or_default();
    } else if !a.analysing.is_empty() {
        st.state = "analysing".into();
        st.analysing = a.analysing.clone();
        st.file = a.analysing.clone();
    } else if a.test.is_some() {
        st.state = "aimtest".into();
    } else if a.calibrate.is_some() {
        st.state = "calibrate".into();
    } else if a.check.is_some() {
        st.state = "check".into();
    } else if a.cfg.auto {
        st.state = "waiting".into();
    } else {
        st.state = "idle".into();
    }
    let key = format!("{}{}{}{}{}{}{}", st.state, st.game_in_front, st.secs, st.game, st.front_title, st.open_game, st.paused);
    if force || key != a.last_status || a.tick.is_multiple_of(8) {
        a.last_status = key;
        store::write_status(&a.base, &st);
    }
}

/// The title and class name of a window. Any program can read these; no
/// access to the program that owns the window is needed.
fn window_names(h: HWND) -> (String, String) {
    let mut buf = [0u16; 256];
    let n = unsafe { GetWindowTextW(h, buf.as_mut_ptr(), 256) };
    let mut cb = [0u16; 128];
    let m = unsafe { GetClassNameW(h, cb.as_mut_ptr(), 128) };
    (games::clean(&String::from_utf16_lossy(&buf[..n.max(0) as usize])), games::clean(&String::from_utf16_lossy(&cb[..m.max(0) as usize])))
}

/// The running programs' file names by process number. This is the list Task
/// Manager shows; it doesn't open any of the programs.
fn program_names() -> std::collections::HashMap<u32, String> {
    use windows_sys::Win32::System::Diagnostics::ToolHelp::*;
    let mut m = std::collections::HashMap::new();
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE {
            return m;
        }
        let mut e: PROCESSENTRY32W = std::mem::zeroed();
        e.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut ok = Process32FirstW(snap, &mut e);
        while ok != 0 {
            let n = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(e.szExeFile.len());
            m.insert(e.th32ProcessID, String::from_utf16_lossy(&e.szExeFile[..n]));
            ok = Process32NextW(snap, &mut e);
        }
        CloseHandle(snap);
    }
    m
}

/// Left, top, width and height of the monitor with the window in front, so the
/// aim test opens where you are looking and not always on the main monitor.
fn screen_in_use() -> (i32, i32, i32, i32) {
    unsafe {
        let mut mi: MONITORINFO = std::mem::zeroed();
        mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        let m = MonitorFromWindow(GetForegroundWindow(), MONITOR_DEFAULTTOPRIMARY);
        if GetMonitorInfoW(m, &mut mi) != 0 {
            let r = mi.rcMonitor;
            if r.right > r.left && r.bottom > r.top {
                return (r.left, r.top, r.right - r.left, r.bottom - r.top);
            }
        }
        (0, 0, GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN))
    }
}

fn window_pid(h: HWND) -> u32 {
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(h, &mut pid) };
    pid
}

/// A known game that is open but not in front, found the same way as the one
/// in front: by window title, class name and program name.
fn find_open_game(cfg: &Config) -> String {
    unsafe extern "system" fn each(h: HWND, lp: LPARAM) -> BOOL {
        if IsWindowVisible(h) != 0 {
            (*(lp as *mut Vec<HWND>)).push(h);
        }
        1
    }
    let mut all: Vec<HWND> = Vec::new();
    unsafe { EnumWindows(Some(each), &mut all as *mut Vec<HWND> as LPARAM) };
    let names = program_names();
    all.into_iter()
        .find_map(|h| {
            let (title, class) = window_names(h);
            let exe = names.get(&window_pid(h)).map(|s| s.as_str()).unwrap_or("");
            cfg.match_front(&title, &class, exe).map(|g| g.name.clone())
        })
        .unwrap_or_default()
}

/// 20 seconds, at 4 ticks a second.
const NO_MOUSE_TICKS: u32 = 80;

fn on_timer() {
    let a = app();
    a.tick += 1;
    // settings changed in Studio take effect here
    if a.tick.is_multiple_of(8) && a.session.is_none() {
        a.cfg = Config::load(&a.base);
    }
    // what is in front? (window title, class and program name, no access to the game process)
    let fg = unsafe { GetForegroundWindow() };
    let (title, class) = if fg.is_null() { Default::default() } else { window_names(fg) };
    let pid = if fg.is_null() { 0 } else { window_pid(fg) };
    if pid != a.front_pid {
        a.front_pid = pid;
        a.front_exe = program_names().remove(&pid).unwrap_or_default();
    }
    let exe = a.front_exe.clone();
    a.game_in_front = a.cfg.match_front(&title, &class, &exe).cloned();
    if a.game_in_front.is_some() {
        a.front_tick = a.tick;
        a.open_game.clear();
    } else {
        if a.paused && a.tick - a.front_tick > 360 {
            a.paused = false;
        }
        // only look around while no game is in front, every 2 seconds
        if a.tick.is_multiple_of(8) {
            a.open_game = if a.session.is_none() { find_open_game(&a.cfg) } else { String::new() };
        }
    }
    // remember what came to the front, so the window can show why a game was or wasn't recognised
    let mut short: String = title.chars().take(120).collect();
    if short.trim().is_empty() && !exe.is_empty() {
        short = format!("(no title) {exe}");
    }
    // (not the desktop, the taskbar or the Alt+Tab switcher, which come between)
    let counts = !short.trim().is_empty() && !short.starts_with("Aim Lens") && !games::windows_shell(&class);
    if counts && (short.clone(), class.clone()) != a.front {
        let rw = store::RecentWindow { title: short.clone(), class: class.clone(), exe: exe.clone(), game: a.game_in_front.as_ref().map(|g| g.name.clone()).unwrap_or_default(), ignored: a.game_in_front.is_none() && games::never_a_game(&title, &class) };
        a.recent.retain(|w| !(w.title == rw.title && w.class == rw.class));
        if !rw.game.is_empty() {
            log(&format!("{} came to the front (window class {}, program {})", rw.game, class, exe));
        } else if !rw.ignored {
            // without the title, which can be private; Settings shows it
            log(&format!("another window came to the front (window class {}, program {}): not a known game", class, exe));
        }
        a.recent.insert(0, rw);
        a.recent.truncate(12);
    }
    // the window itself doesn't count: show the last other window
    if counts {
        a.front = (short, class.clone());
    }
    // while recording, "in front" means the game being recorded is in front
    let is_game = match &a.session {
        Some(sess) => {
            sess.game.titles.trim().is_empty() || sess.game.matches_exe(&exe) || (!games::never_a_game(&title, &class) && sess.game.matches_title(&title))
        }
        None => a.game_in_front.is_some(),
    };
    let mut ci: CURSORINFO = unsafe { std::mem::zeroed() };
    ci.cbSize = std::mem::size_of::<CURSORINFO>() as u32;
    let visible = unsafe { GetCursorInfo(&mut ci) } != 0 && (ci.flags & CURSOR_SHOWING) != 0;
    a.cur_flags = (if is_game { rec::FOCUS } else { 0 }) | (if visible { rec::CURSOR_VISIBLE } else { 0 });

    if a.test.is_none() && a.calibrate.is_none() && a.check.is_none() {
        if is_game {
            if let Some(sess) = a.session.as_mut() {
                sess.last_game_tick = a.tick;
            } else if a.cfg.auto && !a.paused {
                start_session(true);
            }
        } else if let Some(sess) = &a.session {
            // auto sessions end 90 s after the game leaves the front
            if sess.auto && a.tick - sess.last_game_tick > 360 {
                stop_session();
            }
        }
    }
    if a.session.as_ref().is_some_and(|s| s.write_failed) {
        log("recording stopped: the file could not be written");
        stop_by_hand();
        balloon("Recording stopped", "Aim Lens couldn't write the recording. Is the disk full?");
    }
    if let Some(sess) = a.session.as_mut() {
        if is_game && !sess.moved {
            sess.still_ticks += 1;
            if sess.still_ticks == NO_MOUSE_TICKS {
                store::log(&a.base, "recorder", "the game is in front, but Windows sends no mouse movement");
            }
        }
        if a.tick.is_multiple_of(4) {
            sess.rate = sess.moves_since_tick;
            sess.moves_since_tick = 0;
        }
    }
    write_status(false);
}

fn on_raw(lparam: LPARAM) {
    let a = app();
    let Some(r) = read_raw(lparam) else { return };
    let Some(sess) = a.session.as_mut() else { return };
    let idx = match a.devices.iter().position(|&d| d == r.dev) {
        Some(i) => i,
        None => {
            if a.devices.len() < 250 {
                a.devices.push(r.dev);
                a.device_names.push(device_label(r.dev));
            }
            a.devices.len().saturating_sub(1)
        }
    };
    let t_us = ((qpc() - sess.start_qpc) as i128 * 1_000_000 / a.qpc_freq as i128).max(0) as u64;
    let mut flags = a.cur_flags;
    let aiming_now = (flags & rec::FOCUS != 0) && (flags & rec::CURSOR_VISIBLE == 0);
    if r.buttons & RI_LEFT_DOWN != 0 {
        flags |= rec::L_DOWN;
        if aiming_now {
            sess.down_us = Some(t_us);
        }
    }
    if r.buttons & RI_LEFT_UP != 0 {
        flags |= rec::L_UP;
        if let Some(d) = sess.down_us.take() {
            sess.rounds += analysis::rounds_in_hold(t_us.saturating_sub(d) as f64 / 1000.0, sess.game.rpm) as u64;
        }
    }
    if r.buttons & RI_RIGHT_DOWN != 0 {
        flags |= rec::R_DOWN;
    }
    if r.buttons & RI_RIGHT_UP != 0 {
        flags |= rec::R_UP;
    }
    let (dx, dy) = if r.absolute { (0, 0) } else { (r.dx.clamp(-32768, 32767) as i16, r.dy.clamp(-32768, 32767) as i16) };
    if dx == 0 && dy == 0 && flags & 0x0F == 0 {
        return;
    }
    if dx != 0 || dy != 0 {
        sess.moves_since_tick += 1;
        sess.moved = true;
    }
    if sess.writer.push(&Ev { t_us, dx, dy, flags, dev: idx as u8 }).is_err() {
        sess.write_failed = true;
    }
}

// ---------------------------------------------------------------- tray

fn tray(add: bool) {
    let a = app();
    let mut nid: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = a.hwnd;
    nid.uID = 1;
    if add {
        nid.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
        nid.uCallbackMessage = WM_TRAY;
        nid.hIcon = a.icon;
        let tip = wide("Aim Lens");
        let mut tb = [0u16; 128];
        tb[..tip.len()].copy_from_slice(&tip);
        nid.szTip = tb;
        unsafe { Shell_NotifyIconW(NIM_ADD, &nid) };
    } else {
        unsafe { Shell_NotifyIconW(NIM_DELETE, &nid) };
    }
}

fn balloon(title: &str, text: &str) {
    let a = app();
    let mut nid: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = a.hwnd;
    nid.uID = 1;
    nid.uFlags = NIF_INFO;
    let t = wide(title);
    let b = wide(text);
    let tl = t.len().min(63);
    let bl = b.len().min(255);
    let mut tb = [0u16; 64];
    tb[..tl].copy_from_slice(&t[..tl]);
    nid.szInfoTitle = tb;
    let mut ib = [0u16; 256];
    ib[..bl].copy_from_slice(&b[..bl]);
    nid.szInfo = ib;
    nid.dwInfoFlags = NIIF_INFO;
    unsafe { Shell_NotifyIconW(NIM_MODIFY, &nid) };
}

fn menu(hwnd: HWND) {
    let a = app();
    unsafe {
        let m = CreatePopupMenu();
        let add = |id: usize, text: &str, enabled: bool| {
            let w = wide(text);
            AppendMenuW(m, MF_STRING | if enabled { 0 } else { MF_GRAYED }, id, w.as_ptr());
        };
        let busy = a.test.is_some() || a.calibrate.is_some() || a.check.is_some();
        add(CMD_OPEN_STUDIO, "Open Aim Lens", true);
        AppendMenuW(m, MF_SEPARATOR, 0, null());
        add(CMD_TOGGLE_REC, if a.session.is_some() { "Stop recording" } else { "Start recording" }, !busy);
        add(CMD_CHECK, "Check mouse", a.session.is_none() && !busy);
        add(CMD_AIMTEST, "Aim test", a.session.is_none() && !busy);
        add(CMD_CALIBRATE, "Calibrate sensitivity", a.session.is_none() && !busy);
        if a.cfg.main_game().id == "cod" {
            add(CMD_CALIBRATE_ADS, "Calibrate aiming down sights", a.session.is_none() && !busy);
        }
        AppendMenuW(m, MF_SEPARATOR, 0, null());
        add(CMD_QUIT, "Quit Aim Lens", true);
        SetMenuDefaultItem(m, CMD_OPEN_STUDIO as u32, 0);
        let mut pt = POINT { x: 0, y: 0 };
        GetCursorPos(&mut pt);
        SetForegroundWindow(hwnd);
        TrackPopupMenu(m, TPM_RIGHTBUTTON, pt.x, pt.y, 0, hwnd, null());
        DestroyMenu(m);
    }
}

fn quit() {
    close_tools();
    stop_session();
    log("Aim Lens closed");
    let a = app();
    store::write_status(&a.base, &Status { state: "off".into(), updated_unix: store::unix_now(), ..Default::default() });
    unsafe { DestroyWindow(a.hwnd) };
}

/// Aim Lens is closing: a finished aim test or calibration still gets saved.
fn close_tools() {
    close_test(false);
    close_calibrate(false);
    close_check();
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if APP.is_null() {
        return DefWindowProcW(hwnd, msg, wp, lp);
    }
    if msg != 0 && msg == app().taskbar_msg {
        // Explorer restarted: the tray icon has to be added again
        tray(true);
        return 0;
    }
    match msg {
        WM_QUERYENDSESSION => return 1,
        WM_ENDSESSION => {
            if wp != 0 {
                end_session_quick();
                close_tools();
                store::write_status(&app().base, &Status { state: "off".into(), updated_unix: store::unix_now(), ..Default::default() });
            }
            return 0;
        }
        WM_INPUT => {
            on_raw(lp);
            return DefWindowProcW(hwnd, msg, wp, lp);
        }
        WM_TIMER if wp == ID_TIMER => on_timer(),
        WM_COMMAND => match wp & 0xFFFF {
            CMD_TOGGLE_REC => {
                if app().session.is_some() {
                    stop_by_hand();
                } else {
                    start_session(false);
                }
            }
            CMD_START_REC => start_session(false),
            CMD_STOP_REC => stop_by_hand(),
            CMD_AIMTEST => start_test(),
            CMD_CALIBRATE => start_calibrate(false),
            CMD_CALIBRATE_ADS => start_calibrate(true),
            CMD_CHECK => start_check(),
            CMD_OPEN_STUDIO => open_studio(),
            CMD_QUIT => quit(),
            _ => {}
        },
        WM_ANALYSED => {
            let a = app();
            a.analysing_n = a.analysing_n.saturating_sub(1);
            if a.analysing_n == 0 {
                a.analysing.clear();
            }
            if wp == 1 {
                balloon("Aim Lens: your session is ready", "Click here, or the tray icon, to see it.");
            }
            write_status(true);
            return 0;
        }
        WM_TRAY => {
            let ev = (lp as u32) & 0xFFFF;
            if ev == WM_LBUTTONUP || ev == NIN_BALLOONUSERCLICK_ {
                open_studio();
            } else if ev == WM_RBUTTONUP {
                menu(hwnd);
            }
        }
        WM_CLOSE => return 0, // the window is never shown; Quit is in the tray menu
        WM_DESTROY => {
            tray(false);
            PostQuitMessage(0);
        }
        _ => {}
    }
    DefWindowProcW(hwnd, msg, wp, lp)
}

pub fn run(base: PathBuf, open_window: bool) {
    unsafe {
        let mname = wide("AimLens.SingleInstance");
        CreateMutexW(null(), 0, mname.as_ptr());
        if GetLastError() == ERROR_ALREADY_EXISTS {
            // already running in the tray: just open the window
            if open_window {
                let exe = base.join("AimLensStudio.exe");
                let w = wide(&exe.to_string_lossy());
                let op = wide("open");
                ShellExecuteW(null_mut(), op.as_ptr(), w.as_ptr(), null(), null(), SW_SHOWNORMAL);
            }
            return;
        }
        let hinst = GetModuleHandleW(null());
        #[allow(clippy::manual_dangling_ptr)] // Win32 MAKEINTRESOURCEW(1)
        let mut icon = LoadIconW(hinst, 1 as *const u16);
        if icon.is_null() {
            icon = LoadIconW(null_mut(), IDI_APPLICATION);
        }
        let dpi = GetDpiForSystem();
        let scale = if dpi == 0 { 1.0 } else { dpi as f64 / 96.0 };
        let mut freq = 0i64;
        QueryPerformanceFrequency(&mut freq);
        let cfg = Config::load(&base);
        let a = Box::new(App {
            hwnd: null_mut(), hinst, icon, scale, base, cfg, session: None, devices: Vec::new(), device_names: Vec::new(),
            qpc_freq: freq.max(1), cur_flags: 0, tick: 0, last_status: String::new(), test: None, calibrate: None, check: None,
            game_in_front: None, analysing: String::new(), analysing_n: 0, open_game: String::new(), paused: false, front_tick: 0, recent: Vec::new(), front: (String::new(), String::new()), front_pid: 0, front_exe: String::new(), taskbar_msg: { let m = wide("TaskbarCreated"); RegisterWindowMessageW(m.as_ptr()) },
        });
        APP = Box::into_raw(a);
        let cls = wide("AimLensMain");
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: 0,
            lpfnWndProc: Some(wndproc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: icon,
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hbrBackground: null_mut(),
            lpszMenuName: null(),
            lpszClassName: cls.as_ptr(),
            hIconSm: icon,
        };
        RegisterClassExW(&wc);
        register_test_class(hinst);
        register_calibrate_class(hinst);
        register_check_class(hinst);
        let title = wide("Aim Lens recorder");
        let hwnd = CreateWindowExW(WS_EX_TOOLWINDOW, cls.as_ptr(), title.as_ptr(), WS_OVERLAPPED, 0, 0, 10, 10, null_mut(), null_mut(), hinst, null());
        app().hwnd = hwnd;
        tray(true);
        SetTimer(hwnd, ID_TIMER, 250, None);
        log(&format!("Aim Lens {} started", env!("CARGO_PKG_VERSION")));
        write_status(true);
        if open_window {
            open_studio();
        }
        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

// ---------------------------------------------------------------- aim test

const TARGETS_PER_ROUND: u32 = 25;
const TARGET_RADIUS_DEG: f64 = 1.2;

#[derive(PartialEq, Clone, Copy)]
enum TState {
    Intro,
    Playing,
    Between,
    Results,
}

struct Round {
    mult: f64,
    hits: u32,
    misses: u32,
    times: Vec<f64>,
    evs: Vec<Ev>,
}

struct AimTest {
    hwnd: HWND,
    game: String,
    /// top left corner of the monitor it is on
    ox: i32,
    oy: i32,
    w: i32,
    h: i32,
    ppd: f64,
    set: Settings,
    state: TState,
    rounds: Vec<Round>,
    cur: usize,
    yaw: f64,
    pitch: f64,
    target: (f64, f64),
    spawn_qpc: i64,
    start_qpc: i64,
    n_target: u32,
    rng: Rng,
    last_paint: i64,
    font: HFONT,
    font_big: HFONT,
    results: Vec<report::AimTestRow>,
    best: usize,
    flash: i64,
    /// when another window took the focus, so that time isn't counted
    away_qpc: Option<i64>,
}

fn register_test_class(hinst: HINSTANCE) {
    let cls = wide("AimLensTest");
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        style: 0,
        lpfnWndProc: Some(test_proc),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: hinst,
        hIcon: app().icon,
        hCursor: null_mut(),
        hbrBackground: null_mut(),
        lpszMenuName: null(),
        lpszClassName: cls.as_ptr(),
        hIconSm: app().icon,
    };
    unsafe { RegisterClassExW(&wc) };
}

fn start_test() {
    let a = app();
    if a.session.is_some() || a.test.is_some() || a.calibrate.is_some() || a.check.is_some() {
        return;
    }
    let cfg = Config::load(&a.base);
    a.cfg = cfg.clone();
    let game = cfg.main_game().clone();
    log(&format!("aim test started ({}, sens {})", game.name, fmt(game.sens)));
    let (ox, oy, w, h) = screen_in_use();
    let mut rng = Rng::new(qpc() as u64);
    let mut mults = [0.85, 1.0, 1.15];
    for i in (1..mults.len()).rev() {
        let j = (rng.next_u64() % (i as u64 + 1)) as usize;
        mults.swap(i, j);
    }
    let rounds = mults.iter().map(|&m| Round { mult: m, hits: 0, misses: 0, times: Vec::new(), evs: Vec::new() }).collect();
    let t = Box::new(AimTest {
        hwnd: null_mut(), ox, oy, w, h, ppd: w as f64 / game.fov.clamp(40.0, 150.0), set: game.settings(cfg.dpi), game: game.name.clone(), state: TState::Intro, rounds, cur: 0,
        yaw: 0.0, pitch: 0.0, target: (0.0, 0.0), spawn_qpc: 0, start_qpc: qpc(), n_target: 0, rng, last_paint: 0,
        font: make_font(13.0, false, a.scale), font_big: make_font(24.0, true, a.scale), results: Vec::new(), best: 0, flash: 0, away_qpc: None,
    });
    a.test = Some(t);
    let cls = wide("AimLensTest");
    let title = wide("Aim Lens - aim test");
    unsafe {
        let hw = CreateWindowExW(WS_EX_TOPMOST, cls.as_ptr(), title.as_ptr(), WS_POPUP | WS_VISIBLE, ox, oy, w, h, null_mut(), null_mut(), a.hinst, null());
        a.test.as_mut().unwrap().hwnd = hw;
        SetForegroundWindow(hw);
        register_mouse(hw, false);
        let rc = RECT { left: ox, top: oy, right: ox + w, bottom: oy + h };
        ClipCursor(&rc);
        while ShowCursor(0) >= 0 {}
        SetCapture(hw);
    }
    write_status(true);
}

fn spawn_target(t: &mut AimTest) {
    let half_h = t.set.fov / 2.0;
    let half_v = half_h * t.h as f64 / t.w as f64;
    for attempt in 0..60 {
        let shrink = 1.0 - attempt as f64 / 80.0;
        let d = t.rng.range(8.0, 35.0) * shrink;
        let a = t.rng.range(0.0, std::f64::consts::TAU);
        let (dy, dp) = (d * a.cos(), d * a.sin());
        let np = t.pitch + dp;
        if dy.abs() <= 0.85 * half_h && dp.abs() <= 0.85 * half_v && np.abs() <= 30.0 {
            t.target = (t.yaw + dy, np);
            t.spawn_qpc = qpc();
            return;
        }
    }
    t.target = (t.yaw + 10.0, t.pitch);
    t.spawn_qpc = qpc();
}

fn test_raw(lparam: LPARAM) {
    let freq = app().qpc_freq;
    let Some(t) = app().test.as_mut() else { return };
    let Some(r) = read_raw(lparam) else { return };
    if r.absolute {
        return;
    }
    let now = qpc();
    // keep the hidden pointer in the middle so it never sits on a screen edge
    unsafe { SetCursorPos(t.ox + t.w / 2, t.oy + t.h / 2) };
    if t.state == TState::Playing {
        let round = &mut t.rounds[t.cur];
        let dpc = t.set.deg_per_count() * round.mult;
        t.yaw += r.dx as f64 * dpc;
        t.pitch = (t.pitch - r.dy as f64 * dpc).clamp(-85.0, 85.0);
        let t_us = ((now - t.start_qpc) as i128 * 1_000_000 / freq as i128).max(0) as u64;
        let mut flags = rec::FOCUS;
        if r.buttons & RI_LEFT_DOWN != 0 {
            flags |= rec::L_DOWN;
        }
        if r.buttons & RI_LEFT_UP != 0 {
            flags |= rec::L_UP;
        }
        if r.dx != 0 || r.dy != 0 || flags != rec::FOCUS {
            round.evs.push(Ev { t_us, dx: r.dx.clamp(-32768, 32767) as i16, dy: r.dy.clamp(-32768, 32767) as i16, flags, dev: 0 });
        }
        if r.buttons & RI_LEFT_DOWN != 0 {
            let d = ((t.yaw - t.target.0).powi(2) + (t.pitch - t.target.1).powi(2)).sqrt();
            if d <= TARGET_RADIUS_DEG {
                round.hits += 1;
                round.times.push((now - t.spawn_qpc) as f64 * 1000.0 / freq as f64);
                t.n_target += 1;
                t.flash = now;
                if t.n_target >= TARGETS_PER_ROUND {
                    t.state = if t.cur + 1 < t.rounds.len() { TState::Between } else { TState::Results };
                    if t.state == TState::Results {
                        finish_test_results(t);
                    }
                } else {
                    spawn_target(t);
                }
            } else {
                round.misses += 1;
            }
        }
    }
    unsafe {
        InvalidateRect(t.hwnd, null(), 0);
        if (now - t.last_paint) * 1000 / freq >= 4 {
            UpdateWindow(t.hwnd);
        }
    }
}

fn finish_test_results(t: &mut AimTest) {
    t.results.clear();
    for r in &t.rounds {
        let set = Settings { sens: t.set.sens * r.mult, ..t.set };
        let sm = analysis::analyze(&r.evs, &set);
        let avg = if r.times.is_empty() { 0.0 } else { r.times.iter().sum::<f64>() / r.times.len() as f64 };
        t.results.push(report::AimTestRow { mult: r.mult, hits: r.hits, misses: r.misses, avg_ms: avg, over_pct: sm.over_pct });
    }
    // present in sensitivity order
    t.results.sort_by(|a, b| a.mult.total_cmp(&b.mult));
    let mut best = 0;
    for (i, r) in t.results.iter().enumerate() {
        if report::score(r) > report::score(&t.results[best]) {
            best = i;
        }
    }
    t.best = best;
}

fn close_test(show: bool) {
    let a = app();
    let Some(t) = a.test.take() else { return };
    unsafe {
        ClipCursor(null());
        while ShowCursor(1) < 0 {}
        ReleaseCapture();
        unregister_mouse();
        DestroyWindow(t.hwnd);
        DeleteObject(t.font);
        DeleteObject(t.font_big);
    }
    if t.state == TState::Results && !t.results.is_empty() {
        let hp = a.base.join("aimtest_history.csv");
        let mut row = vec![now_label(false), fmt(t.set.sens * t.results[t.best].mult)];
        for r in &t.results {
            row.push(format!("{:.2}", report::score(r)));
        }
        // detail per setting: mult:hits:misses:avg_ms:over%
        for r in &t.results {
            row.push(format!("{:.2}:{}:{}:{:.0}:{:.0}", r.mult, r.hits, r.misses, r.avg_ms, r.over_pct));
        }
        row.push(t.game.clone());
        store::append_csv(&hp, &row);
        let html = report::aimtest_html(&t.results, &t.set, &t.game, &now_label(false), t.best, &store::read_csv(&hp));
        let dir = a.base.join("reports");
        let _ = std::fs::create_dir_all(&dir);
        let out = dir.join(format!("aimtest-{}.html", now_label(true)));
        let _ = std::fs::write(&out, html);
        log(&format!("aim test finished: best sensitivity {}", fmt(t.set.sens * t.results[t.best].mult)));
        if show {
            open_studio();
        }
    } else {
        log("aim test stopped before the end");
    }
    write_status(true);
}

fn draw_text(dc: HDC, text: &str, rc: &mut RECT, flags: u32) {
    let w: Vec<u16> = text.encode_utf16().collect();
    unsafe { DrawTextW(dc, w.as_ptr(), w.len() as i32, rc, flags) };
}

fn paint_test(t: &mut AimTest) {
    unsafe {
        let mut ps: PAINTSTRUCT = std::mem::zeroed();
        let hdc = BeginPaint(t.hwnd, &mut ps);
        let mdc = CreateCompatibleDC(hdc);
        let bmp = CreateCompatibleBitmap(hdc, t.w, t.h);
        let old_bmp = SelectObject(mdc, bmp);
        let old_font = SelectObject(mdc, t.font);
        let bg = CreateSolidBrush(0x001A1715);
        let full = RECT { left: 0, top: 0, right: t.w, bottom: t.h };
        FillRect(mdc, &full, bg);
        DeleteObject(bg);
        let cx = t.w as f64 / 2.0;
        let cy = t.h as f64 / 2.0;
        // world grid every 10 degrees
        let grid = CreatePen(PS_SOLID, 1, 0x002C2723);
        let horizon = CreatePen(PS_SOLID, 1, 0x00483F38);
        let oldp = SelectObject(mdc, grid);
        let half_h = t.set.fov / 2.0 + 10.0;
        let half_v = half_h * t.h as f64 / t.w as f64 + 10.0;
        let mut g = ((t.yaw - half_h) / 10.0).floor() * 10.0;
        while g <= t.yaw + half_h {
            let x = (cx + (g - t.yaw) * t.ppd) as i32;
            MoveToEx(mdc, x, 0, null_mut());
            LineTo(mdc, x, t.h);
            g += 10.0;
        }
        let mut g = ((t.pitch - half_v) / 10.0).floor() * 10.0;
        while g <= t.pitch + half_v {
            let y = (cy - (g - t.pitch) * t.ppd) as i32;
            SelectObject(mdc, if g.abs() < 1e-6 { horizon } else { grid });
            MoveToEx(mdc, 0, y, null_mut());
            LineTo(mdc, t.w, y);
            g += 10.0;
        }
        SelectObject(mdc, oldp);
        DeleteObject(grid);
        DeleteObject(horizon);
        SetBkMode(mdc, TRANSPARENT as i32);
        let freq = app().qpc_freq;
        if t.state == TState::Playing {
            // target
            let tx = cx + (t.target.0 - t.yaw) * t.ppd;
            let ty = cy - (t.target.1 - t.pitch) * t.ppd;
            let rad = TARGET_RADIUS_DEG * t.ppd;
            let fill = CreateSolidBrush(0x003072F4);
            let ring = CreatePen(PS_SOLID, 2, 0x00FFFFFF);
            let ob = SelectObject(mdc, fill);
            let op = SelectObject(mdc, ring);
            Ellipse(mdc, (tx - rad) as i32, (ty - rad) as i32, (tx + rad) as i32, (ty + rad) as i32);
            SelectObject(mdc, ob);
            SelectObject(mdc, op);
            DeleteObject(fill);
            DeleteObject(ring);
            let r = &t.rounds[t.cur];
            SelectObject(mdc, t.font);
            SetTextColor(mdc, 0x00DDDDDD);
            let mut rc = RECT { left: 24, top: 18, right: t.w - 24, bottom: 80 };
            draw_text(mdc, &format!("Round {} of 3  ·  target {} of {}  ·  hits {}  ·  misses {}  ·  Esc to stop", t.cur + 1, t.n_target + 1, TARGETS_PER_ROUND, r.hits, r.misses), &mut rc, DT_LEFT);
        }
        // crosshair (green, brief white flash on a hit)
        let col = if (qpc() - t.flash) * 1000 / freq < 120 { 0x00FFFFFF } else { 0x0076E600 };
        let cp = CreatePen(PS_SOLID, 2, col);
        let op = SelectObject(mdc, cp);
        let (ix, iy) = (cx as i32, cy as i32);
        for (x1, y1, x2, y2) in [(ix - 11, iy, ix - 4, iy), (ix + 4, iy, ix + 11, iy), (ix, iy - 11, ix, iy - 4), (ix, iy + 4, ix, iy + 11)] {
            MoveToEx(mdc, x1, y1, null_mut());
            LineTo(mdc, x2, y2);
        }
        SelectObject(mdc, op);
        DeleteObject(cp);

        let panel = |title: &str, body: &str| {
            SelectObject(mdc, t.font_big);
            SetTextColor(mdc, 0x00FFFFFF);
            let mut rc = RECT { left: t.w / 6, top: t.h / 5, right: t.w * 5 / 6, bottom: t.h / 5 + 80 };
            draw_text(mdc, title, &mut rc, DT_CENTER | DT_WORDBREAK);
            SelectObject(mdc, t.font);
            SetTextColor(mdc, 0x00DDDDDD);
            let mut rc = RECT { left: t.w / 5, top: t.h / 5 + 90, right: t.w * 4 / 5, bottom: t.h };
            draw_text(mdc, body, &mut rc, DT_CENTER | DT_WORDBREAK);
        };
        match t.state {
            TState::Intro => panel(
                "Aim test",
                &format!("Three rounds of {} targets. Each round uses a slightly different sensitivity around your {}, and you won't be told which. Turn with the mouse and click each orange target as fast as you can without missing.\n\nPlay it when you are not in a game. Space to start, Esc to stop.", TARGETS_PER_ROUND, fmt(t.set.sens)),
            ),
            TState::Between => panel(&format!("Round {} done", t.cur + 1), "Take a breath. Press Space for the next round."),
            TState::Results => {
                let mut body = String::new();
                for (i, r) in t.results.iter().enumerate() {
                    let acc = r.hits as f64 * 100.0 / (r.hits + r.misses).max(1) as f64;
                    body += &format!("{}Sensitivity {}:  {:.0}% accuracy,  {:.0} ms per target,  score {:.2}\n", if i == t.best { "Best:  " } else { "" }, fmt(t.set.sens * r.mult), acc, r.avg_ms, report::score(r));
                }
                body += "\nPress Esc to close. The results are saved in Aim Lens, under Aim tests.";
                panel("Results", &body);
            }
            TState::Playing => {}
        }
        BitBlt(hdc, 0, 0, t.w, t.h, mdc, 0, 0, SRCCOPY);
        SelectObject(mdc, old_font);
        SelectObject(mdc, old_bmp);
        DeleteObject(bmp);
        DeleteDC(mdc);
        EndPaint(t.hwnd, &ps);
        t.last_paint = qpc();
    }
}

unsafe extern "system" fn test_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if APP.is_null() || app().test.is_none() {
        return DefWindowProcW(hwnd, msg, wp, lp);
    }
    match msg {
        WM_INPUT => {
            test_raw(lp);
            return DefWindowProcW(hwnd, msg, wp, lp);
        }
        WM_PAINT => {
            if let Some(t) = app().test.as_mut() {
                paint_test(t);
            }
            return 0;
        }
        WM_ERASEBKGND => return 1,
        WM_KEYDOWN => {
            let key = wp as u16;
            if key == VK_ESCAPE {
                close_test(true);
                return 0;
            }
            if key == VK_SPACE {
                if let Some(t) = app().test.as_mut() {
                    match t.state {
                        TState::Intro => {
                            t.state = TState::Playing;
                            t.n_target = 0;
                            spawn_target(t);
                        }
                        TState::Between => {
                            t.cur += 1;
                            t.n_target = 0;
                            t.state = TState::Playing;
                            spawn_target(t);
                        }
                        _ => {}
                    }
                    InvalidateRect(hwnd, null(), 0);
                }
                return 0;
            }
        }
        WM_CLOSE => {
            // Alt+F4: without this the window goes but the test counts as running
            close_test(true);
            return 0;
        }
        WM_ACTIVATE => {
            // keep the pointer locked while the test window is active
            if (wp & 0xFFFF) != 0 {
                if let Some(t) = app().test.as_mut() {
                    if let Some(at) = t.away_qpc.take() {
                        let away = qpc() - at;
                        t.spawn_qpc += away;
                        t.start_qpc += away;
                    }
                    SetCapture(hwnd);
                    let rc = RECT { left: t.ox, top: t.oy, right: t.ox + t.w, bottom: t.oy + t.h };
                    ClipCursor(&rc);
                }
            } else {
                // another window took the focus: let the pointer go
                ClipCursor(null());
                if let Some(t) = app().test.as_mut() {
                    t.away_qpc = Some(qpc());
                }
            }
        }
        _ => {}
    }
    DefWindowProcW(hwnd, msg, wp, lp)
}

// ---------------------------------------------------------------- mouse check
// While a game is in front, Windows bundles the mouse messages that background
// programs get (about 125 a second). This check runs with Aim Lens in front,
// so it sees every report the mouse sends.

const CHECK_MS: f64 = 4000.0;

struct MouseCheck {
    hwnd: HWND,
    evs: Vec<Ev>,
    start_qpc: i64,
    fast_ms: f64,
    last_t: u64,
    result: Option<String>,
    font: HFONT,
    font_big: HFONT,
}

fn register_check_class(hinst: HINSTANCE) {
    let cls = wide("AimLensCheck");
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        style: 0,
        lpfnWndProc: Some(check_proc),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: hinst,
        hIcon: app().icon,
        hCursor: unsafe { LoadCursorW(null_mut(), IDC_ARROW) },
        hbrBackground: null_mut(),
        lpszMenuName: null(),
        lpszClassName: cls.as_ptr(),
        hIconSm: app().icon,
    };
    unsafe { RegisterClassExW(&wc) };
}

fn start_check() {
    let a = app();
    if a.session.is_some() || a.test.is_some() || a.calibrate.is_some() || a.check.is_some() {
        return;
    }
    let c = Box::new(MouseCheck {
        hwnd: null_mut(), evs: Vec::new(), start_qpc: qpc(), fast_ms: 0.0, last_t: 0, result: None,
        font: make_font(12.0, false, a.scale), font_big: make_font(18.0, true, a.scale),
    });
    a.check = Some(c);
    let cls = wide("AimLensCheck");
    let title = wide("Aim Lens - check mouse");
    let (ox, oy, sw, sh) = screen_in_use();
    let (w, h) = (s(680.0), s(380.0));
    unsafe {
        let hw = CreateWindowExW(WS_EX_TOPMOST, cls.as_ptr(), title.as_ptr(), WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_VISIBLE, ox + (sw - w) / 2, oy + (sh - h) / 2, w, h, null_mut(), null_mut(), a.hinst, null());
        a.check.as_mut().unwrap().hwnd = hw;
        SetForegroundWindow(hw);
        register_mouse(hw, false);
    }
    log("mouse check started");
    write_status(true);
}

fn check_raw(lparam: LPARAM) {
    let freq = app().qpc_freq;
    let base = app().base.clone();
    let Some(c) = app().check.as_mut() else { return };
    if c.result.is_some() {
        return;
    }
    let Some(r) = read_raw(lparam) else { return };
    if r.absolute || (r.dx == 0 && r.dy == 0) {
        return;
    }
    let t_us = ((qpc() - c.start_qpc) as i128 * 1_000_000 / freq as i128).max(0) as u64;
    let fast = r.dx.unsigned_abs() + r.dy.unsigned_abs() >= 3;
    if fast && !c.evs.is_empty() && t_us.saturating_sub(c.last_t) < 50_000 {
        c.fast_ms += t_us.saturating_sub(c.last_t) as f64 / 1000.0;
    }
    c.last_t = t_us;
    let dev = 0u8;
    c.evs.push(Ev { t_us, dx: r.dx.clamp(-32768, 32767) as i16, dy: r.dy.clamp(-32768, 32767) as i16, flags: 0, dev });
    if c.fast_ms >= CHECK_MS {
        let sm = analysis::analyze(&c.evs, &Settings::new(800.0, 6.0, 100.0));
        let hz = sm.poll_hz_nominal;
        // share of reports that came after a long gap (a 4 s check is too short for "per minute")
        let gap_share = sm.hiccups_per_min / (60.0 * hz.max(1.0)) * 100.0;
        store::write_mouse_check(&base, hz, sm.poll_steady_pct, gap_share, sm.glitches, &now_label(false));
        store::log(&base, "recorder", &format!("mouse check: {:.0} Hz, {:.0}% on time, {:.2}% after a long gap, {} sensor jumps", hz, sm.poll_steady_pct, gap_share, sm.glitches));
        let verdict = if hz < 400.0 {
            format!("Your mouse sends only {:.0} reports a second. On a fast screen (240 Hz) the crosshair then can't move smoothly on every frame, which feels juddery. Set the polling rate (report rate) to 1000 Hz in your mouse software, then check again.", hz)
        } else if sm.poll_steady_pct < 85.0 || gap_share > 1.0 {
            "The reports arrive unevenly. Try another USB port on the back of the PC (not a hub or the front panel), keep a wireless receiver close to the mouse, and if you use 4000 or 8000 Hz, try 1000 or 2000 Hz.".to_string()
        } else if sm.glitches >= 3 {
            "The rate is fine, but the sensor jumped a few times. Clean the sensor and check the mouse pad.".to_string()
        } else {
            "That's a good, steady signal. Judder isn't coming from the mouse connection.".to_string()
        };
        c.result = Some(format!(
            "About {:.0} reports a second, {:.0}% on time, {:.1}% after a long gap.\n\n{}\n\nEsc or the X closes this window. The result is saved in Aim Lens.",
            hz, sm.poll_steady_pct, gap_share, verdict
        ));
    }
    unsafe { InvalidateRect(c.hwnd, null(), 0) };
}

fn paint_check(c: &mut MouseCheck) {
    unsafe {
        let mut ps: PAINTSTRUCT = std::mem::zeroed();
        let hdc = BeginPaint(c.hwnd, &mut ps);
        let mut rc: RECT = std::mem::zeroed();
        GetClientRect(c.hwnd, &mut rc);
        let mdc = CreateCompatibleDC(hdc);
        let bmp = CreateCompatibleBitmap(hdc, rc.right, rc.bottom);
        let ob = SelectObject(mdc, bmp);
        let old_font = SelectObject(mdc, c.font);
        let bg = CreateSolidBrush(0x00FFFFFF);
        FillRect(mdc, &rc, bg);
        DeleteObject(bg);
        SetBkMode(mdc, TRANSPARENT as i32);
        SetTextColor(mdc, 0x00191919);
        let pad = rc.right / 16;
        SelectObject(mdc, c.font_big);
        let mut t = RECT { left: pad, top: pad / 2, right: rc.right - pad, bottom: pad / 2 + rc.bottom / 6 };
        draw_text(mdc, if c.result.is_some() { "Mouse check done" } else { "Check mouse" }, &mut t, DT_LEFT);
        SelectObject(mdc, c.font);
        let mut body = RECT { left: pad, top: pad / 2 + rc.bottom / 6, right: rc.right - pad, bottom: rc.bottom - pad };
        match &c.result {
            Some(r) => draw_text(mdc, r, &mut body, DT_LEFT | DT_WORDBREAK),
            None => {
                draw_text(mdc, "Keep this window in front and move your mouse in big, fast circles on the pad until the bar is full (about 4 seconds of fast movement). Clicks don't matter. Esc cancels.", &mut body, DT_LEFT | DT_WORDBREAK);
                let frac = (c.fast_ms / CHECK_MS).clamp(0.0, 1.0);
                let y = rc.bottom - pad - rc.bottom / 10;
                let full = RECT { left: pad, top: y, right: rc.right - pad, bottom: y + rc.bottom / 14 };
                let gray = CreateSolidBrush(0x00E4E4E4);
                FillRect(mdc, &full, gray);
                DeleteObject(gray);
                let done = RECT { left: pad, top: y, right: pad + ((full.right - pad) as f64 * frac) as i32, bottom: full.bottom };
                let blue = CreateSolidBrush(0x00E07D25);
                FillRect(mdc, &done, blue);
                DeleteObject(blue);
            }
        }
        BitBlt(hdc, 0, 0, rc.right, rc.bottom, mdc, 0, 0, SRCCOPY);
        SelectObject(mdc, old_font);
        SelectObject(mdc, ob);
        DeleteObject(bmp);
        DeleteDC(mdc);
        EndPaint(c.hwnd, &ps);
    }
}

fn close_check() {
    let a = app();
    let Some(c) = a.check.take() else { return };
    unsafe {
        unregister_mouse();
        DestroyWindow(c.hwnd);
        DeleteObject(c.font);
        DeleteObject(c.font_big);
    }
    write_status(true);
}

unsafe extern "system" fn check_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if APP.is_null() || app().check.is_none() {
        return DefWindowProcW(hwnd, msg, wp, lp);
    }
    match msg {
        WM_INPUT => {
            check_raw(lp);
            return DefWindowProcW(hwnd, msg, wp, lp);
        }
        WM_PAINT => {
            if let Some(c) = app().check.as_mut() {
                paint_check(c);
            }
            return 0;
        }
        WM_ERASEBKGND => return 1,
        WM_KEYDOWN if wp as u16 == VK_ESCAPE => {
            close_check();
            return 0;
        }
        WM_CLOSE => {
            close_check();
            return 0;
        }
        _ => {}
    }
    DefWindowProcW(hwnd, msg, wp, lp)
}

// ---------------------------------------------------------------- calibration
// Guided 5-stage blind adaptive narrowing (PSA-style). Runs fullscreen with
// Raw Input, scores each blind pair automatically on accuracy, speed and flick
// control, narrows the bracket toward the winner, and saves the result for
// Studio to show and apply in one click.

#[derive(PartialEq, Clone, Copy)]
enum CalState {
    Intro,
    Playing,
    Between,
    Results,
}

struct CalibrationWindow {
    hwnd: HWND,
    /// top left corner of the monitor it is on
    ox: i32,
    oy: i32,
    w: i32,
    h: i32,
    ppd: f64,
    session: CalibrationSession,
    state: CalState,
    yaw: f64,
    pitch: f64,
    target: (f64, f64),
    spawn_qpc: i64,
    round_start_qpc: i64,
    n_target: u32,
    hits: u32,
    misses: u32,
    times: Vec<f64>,
    evs: Vec<Ev>,
    rng: Rng,
    last_paint: i64,
    font: HFONT,
    font_big: HFONT,
    between_title: String,
    between_body: String,
    finished: Option<CalibrationRun>,
    hit_flash: i64,
    miss_flash: i64,
    /// when another window took the focus, so that time isn't counted
    away_qpc: Option<i64>,
    /// Aiming down sights: since when the right button is up. The view stands
    /// still and the clock waits until it is held again.
    unaimed_qpc: Option<i64>,
}

fn register_calibrate_class(hinst: HINSTANCE) {
    let cls = wide("AimLensCalibrate");
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        style: 0,
        lpfnWndProc: Some(calibrate_proc),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: hinst,
        hIcon: app().icon,
        hCursor: null_mut(),
        hbrBackground: null_mut(),
        lpszMenuName: null(),
        lpszClassName: cls.as_ptr(),
        hIconSm: app().icon,
    };
    unsafe { RegisterClassExW(&wc) };
}

fn start_calibrate(ads: bool) {
    let a = app();
    if a.session.is_some() || a.test.is_some() || a.calibrate.is_some() || a.check.is_some() {
        return;
    }
    let cfg = Config::load(&a.base);
    a.cfg = cfg.clone();
    let game = cfg.main_game().clone();
    let set = game.settings(cfg.dpi);
    // only Call of Duty's zoom is known well enough
    if ads && game.id != "cod" {
        log("the aim-down-sights calibration is for Call of Duty: make it the main game in Settings");
        return;
    }
    if ads {
        log(&format!("aim-down-sights calibration started ({}, sens {}, starting multiplier {})", game.name, fmt(game.sens), fmt(game.ads)));
    } else {
        log(&format!("sensitivity calibration started ({}, starting sens {})", game.name, fmt(game.sens)));
    }
    let (ox, oy, w, h) = screen_in_use();
    let now = qpc();
    let seed = (now as u64) ^ 0xA1E1_CAFE_1234_5678;
    let session = if ads {
        CalibrationSession::new_ads(game.id.clone(), game.name.clone(), set, seed)
    } else {
        let (smin, smax) = game.sens_range();
        CalibrationSession::new(game.id.clone(), game.name.clone(), set, smin, smax, seed)
    };
    let cal = Box::new(CalibrationWindow {
        hwnd: null_mut(),
        ox,
        oy,
        w,
        h,
        ppd: w as f64 / game.fov.clamp(40.0, 150.0) * session.zoom(),
        session,
        state: CalState::Intro,
        yaw: 0.0,
        pitch: 0.0,
        target: (0.0, 0.0),
        spawn_qpc: 0,
        round_start_qpc: now,
        n_target: 0,
        hits: 0,
        misses: 0,
        times: Vec::new(),
        evs: Vec::new(),
        rng: Rng::new(seed.wrapping_add(1)),
        last_paint: 0,
        font: make_font(13.0, false, a.scale),
        font_big: make_font(24.0, true, a.scale),
        between_title: String::new(),
        between_body: String::new(),
        finished: None,
        hit_flash: 0,
        miss_flash: 0,
        away_qpc: None,
        unaimed_qpc: ads.then_some(now),
    });
    a.calibrate = Some(cal);
    let cls = wide("AimLensCalibrate");
    let title = wide("Aim Lens - sensitivity calibration");
    unsafe {
        let hw = CreateWindowExW(WS_EX_TOPMOST, cls.as_ptr(), title.as_ptr(), WS_POPUP | WS_VISIBLE, ox, oy, w, h, null_mut(), null_mut(), a.hinst, null());
        a.calibrate.as_mut().unwrap().hwnd = hw;
        SetForegroundWindow(hw);
        register_mouse(hw, false);
        let rc = RECT { left: ox, top: oy, right: ox + w, bottom: oy + h };
        ClipCursor(&rc);
        while ShowCursor(0) >= 0 {}
        SetCapture(hw);
    }
    write_status(true);
}

fn spawn_cal_target(c: &mut CalibrationWindow) {
    let half_h = c.session.base_set.fov / 2.0 / c.session.zoom();
    let (near, far) = c.session.target_distance_deg();
    let half_v = half_h * c.h as f64 / c.w as f64;
    for attempt in 0..60 {
        let shrink = 1.0 - attempt as f64 / 80.0;
        let d = c.rng.range(near, far) * shrink;
        let a = c.rng.range(0.0, std::f64::consts::TAU);
        let (dy, dp) = (d * a.cos(), d * a.sin());
        let np = c.pitch + dp;
        if dy.abs() <= 0.85 * half_h && dp.abs() <= 0.85 * half_v && np.abs() <= 30.0 {
            c.target = (c.yaw + dy, np);
            c.spawn_qpc = qpc();
            return;
        }
    }
    c.target = (c.yaw + 10.0, c.pitch);
    c.spawn_qpc = qpc();
}

fn start_cal_round(c: &mut CalibrationWindow) {
    c.n_target = 0;
    c.hits = 0;
    c.misses = 0;
    c.times.clear();
    c.evs.clear();
    c.yaw = 0.0;
    c.pitch = 0.0;
    c.round_start_qpc = qpc();
    c.state = CalState::Playing;
    spawn_cal_target(c);
    if let Some(at) = c.unaimed_qpc.as_mut() {
        *at = c.spawn_qpc;
    }
}

fn cal_raw(lparam: LPARAM) {
    let freq = app().qpc_freq;
    let Some(c) = app().calibrate.as_mut() else { return };
    let Some(r) = read_raw(lparam) else { return };
    if r.absolute {
        return;
    }
    let now = qpc();
    unsafe { SetCursorPos(c.ox + c.w / 2, c.oy + c.h / 2) };
    if c.session.ads.is_some() {
        if r.buttons & RI_RIGHT_DOWN != 0 {
            if let Some(at) = c.unaimed_qpc.take() {
                c.spawn_qpc += now - at;
                c.round_start_qpc += now - at;
            }
        }
        if r.buttons & RI_RIGHT_UP != 0 && c.unaimed_qpc.is_none() {
            c.unaimed_qpc = Some(now);
        }
    }
    if c.state == CalState::Playing && c.unaimed_qpc.is_none() {
        let sens = c.session.turn_sens(c.session.current_round_sens());
        let dpc = (sens * c.session.base_set.yaw).max(1e-6);
        c.yaw += r.dx as f64 * dpc;
        c.pitch = (c.pitch - r.dy as f64 * dpc).clamp(-85.0, 85.0);
        let t_us = ((now - c.round_start_qpc) as i128 * 1_000_000 / freq as i128).max(0) as u64;
        let mut flags = rec::FOCUS;
        if r.buttons & RI_LEFT_DOWN != 0 {
            flags |= rec::L_DOWN;
        }
        if r.buttons & RI_LEFT_UP != 0 {
            flags |= rec::L_UP;
        }
        if r.dx != 0 || r.dy != 0 || flags != rec::FOCUS {
            c.evs.push(Ev { t_us, dx: r.dx.clamp(-32768, 32767) as i16, dy: r.dy.clamp(-32768, 32767) as i16, flags, dev: 0 });
        }
        if r.buttons & RI_LEFT_DOWN != 0 {
            let d = ((c.yaw - c.target.0).powi(2) + (c.pitch - c.target.1).powi(2)).sqrt();
            if d <= c.session.target_radius_deg() {
                c.hits += 1;
                c.times.push((now - c.spawn_qpc) as f64 * 1000.0 / freq as f64);
                c.n_target += 1;
                c.hit_flash = now;
                if c.n_target >= CAL_TARGETS_PER_ROUND {
                    let stage_done = c.session.stage_number();
                    let date = now_label(false);
                    let id = now_label(true);
                    let adv = c.session.record_round(c.hits, c.misses, &c.times, &c.evs, &date, &id);
                    match adv {
                        RoundAdvance::NextRoundInStage => {
                            c.between_title = format!("Stage {} of {}  ·  Round A done", stage_done, STAGES);
                            c.between_body = "Take a breath. Round B uses the other setting in this pair (order is blind).\n\nPress Space to start Round B.".into();
                            c.state = CalState::Between;
                        }
                        RoundAdvance::NextStage { next_spread_pct, .. } => {
                            c.between_title = format!("Stage {} of {} complete", stage_done, STAGES);
                            c.between_body = format!(
                                "Bracket narrowed to ±{:.0}% around your better setting.\nTake a short breath, then press Space for Stage {} of {}.",
                                next_spread_pct,
                                stage_done + 1,
                                STAGES
                            );
                            c.state = CalState::Between;
                        }
                        RoundAdvance::Finished(run) => {
                            // how sure it is depends on the earlier runs too
                            let mut runs = calibrate::load_history(&app().base);
                            runs.push(run);
                            calibrate::cap_confidence(&mut runs);
                            c.finished = runs.pop();
                            c.state = CalState::Results;
                        }
                    }
                } else {
                    spawn_cal_target(c);
                }
            } else {
                c.misses += 1;
                c.miss_flash = now;
            }
        }
    }
    unsafe {
        InvalidateRect(c.hwnd, null(), 0);
        if (now - c.last_paint) * 1000 / freq >= 4 {
            UpdateWindow(c.hwnd);
        }
    }
}

fn close_calibrate(show: bool) {
    let a = app();
    let Some(c) = a.calibrate.take() else { return };
    unsafe {
        ClipCursor(null());
        while ShowCursor(1) < 0 {}
        ReleaseCapture();
        unregister_mouse();
        DestroyWindow(c.hwnd);
        DeleteObject(c.font);
        DeleteObject(c.font_big);
    }
    if let Some(run) = c.finished {
        let run = calibrate::append_run(&a.base, run);
        let html = report::calibration_html(&run);
        let dir = a.base.join("reports");
        let _ = std::fs::create_dir_all(&dir);
        let out = dir.join(format!("calibrate-{}.html", run.id));
        let _ = std::fs::write(&out, html);
        log(&format!(
            "{} calibration finished ({}): recommended {} ({:.1} cm/360°)",
            run.what(),
            run.game_name,
            run.fmt(run.recommended_sens),
            run.recommended_cm360
        ));
        if show {
            open_studio();
        }
    } else {
        log("calibration stopped before the end");
    }
    write_status(true);
}

fn paint_calibrate(c: &mut CalibrationWindow) {
    unsafe {
        let mut ps: PAINTSTRUCT = std::mem::zeroed();
        let hdc = BeginPaint(c.hwnd, &mut ps);
        let mdc = CreateCompatibleDC(hdc);
        let bmp = CreateCompatibleBitmap(hdc, c.w, c.h);
        let old_bmp = SelectObject(mdc, bmp);
        let old_font = SelectObject(mdc, c.font);
        let bg = CreateSolidBrush(0x001A1715);
        let full = RECT { left: 0, top: 0, right: c.w, bottom: c.h };
        FillRect(mdc, &full, bg);
        DeleteObject(bg);
        let cx = c.w as f64 / 2.0;
        let cy = c.h as f64 / 2.0;
        // world grid every 10 degrees
        let grid = CreatePen(PS_SOLID, 1, 0x002C2723);
        let horizon = CreatePen(PS_SOLID, 1, 0x00483F38);
        let oldp = SelectObject(mdc, grid);
        let half_h = c.session.base_set.fov / 2.0 + 10.0;
        let half_v = half_h * c.h as f64 / c.w as f64 + 10.0;
        let mut g = ((c.yaw - half_h) / 10.0).floor() * 10.0;
        while g <= c.yaw + half_h {
            let x = (cx + (g - c.yaw) * c.ppd) as i32;
            MoveToEx(mdc, x, 0, null_mut());
            LineTo(mdc, x, c.h);
            g += 10.0;
        }
        let mut g = ((c.pitch - half_v) / 10.0).floor() * 10.0;
        while g <= c.pitch + half_v {
            let y = (cy - (g - c.pitch) * c.ppd) as i32;
            SelectObject(mdc, if g.abs() < 1e-6 { horizon } else { grid });
            MoveToEx(mdc, 0, y, null_mut());
            LineTo(mdc, c.w, y);
            g += 10.0;
        }
        SelectObject(mdc, oldp);
        DeleteObject(grid);
        DeleteObject(horizon);
        SetBkMode(mdc, TRANSPARENT as i32);
        let freq = app().qpc_freq;
        let now = qpc();

        if c.state == CalState::Playing {
            let tx = cx + (c.target.0 - c.yaw) * c.ppd;
            let ty = cy - (c.target.1 - c.pitch) * c.ppd;
            let rad = c.session.target_radius_deg() * c.ppd;
            let fill = CreateSolidBrush(0x003072F4);
            let ring = CreatePen(PS_SOLID, 2, 0x00FFFFFF);
            let ob = SelectObject(mdc, fill);
            let op = SelectObject(mdc, ring);
            Ellipse(mdc, (tx - rad) as i32, (ty - rad) as i32, (tx + rad) as i32, (ty + rad) as i32);
            SelectObject(mdc, ob);
            SelectObject(mdc, op);
            DeleteObject(fill);
            DeleteObject(ring);

            SelectObject(mdc, c.font);
            SetTextColor(mdc, 0x00DDDDDD);
            let mut rc = RECT { left: 24, top: 18, right: c.w - 24, bottom: 80 };
            draw_text(
                mdc,
                &format!(
                    "Stage {} of {} (±{:.0}%)  ·  Round {}  ·  target {} of {}  ·  hits {}  ·  misses {}  ·  Esc to stop",
                    c.session.stage_number(),
                    STAGES,
                    c.session.current_spread_pct(),
                    c.session.round_letter(),
                    c.n_target + 1,
                    CAL_TARGETS_PER_ROUND,
                    c.hits,
                    c.misses
                ),
                &mut rc,
                DT_LEFT,
            );
            if c.unaimed_qpc.is_some() {
                SelectObject(mdc, c.font_big);
                SetTextColor(mdc, 0x00FFFFFF);
                let mut rc = RECT { left: c.w / 6, top: c.h / 6, right: c.w * 5 / 6, bottom: c.h / 6 + 80 };
                draw_text(mdc, "Hold the right mouse button to aim", &mut rc, DT_CENTER | DT_WORDBREAK);
            }
        }

        // crosshair: green, white flash on hit, red flash on miss
        let col = if (now - c.hit_flash) * 1000 / freq < 120 {
            0x00FFFFFF
        } else if (now - c.miss_flash) * 1000 / freq < 100 {
            0x004848F0
        } else {
            0x0076E600
        };
        let cp = CreatePen(PS_SOLID, 2, col);
        let op = SelectObject(mdc, cp);
        let (ix, iy) = (cx as i32, cy as i32);
        for (x1, y1, x2, y2) in [(ix - 11, iy, ix - 4, iy), (ix + 4, iy, ix + 11, iy), (ix, iy - 11, ix, iy - 4), (ix, iy + 4, ix, iy + 11)] {
            MoveToEx(mdc, x1, y1, null_mut());
            LineTo(mdc, x2, y2);
        }
        SelectObject(mdc, op);
        DeleteObject(cp);

        let panel = |title: &str, body: &str| {
            SelectObject(mdc, c.font_big);
            SetTextColor(mdc, 0x00FFFFFF);
            let mut rc = RECT { left: c.w / 6, top: c.h / 6, right: c.w * 5 / 6, bottom: c.h / 6 + 80 };
            draw_text(mdc, title, &mut rc, DT_CENTER | DT_WORDBREAK);
            SelectObject(mdc, c.font);
            SetTextColor(mdc, 0x00DDDDDD);
            let mut rc = RECT { left: c.w / 6, top: c.h / 6 + 90, right: c.w * 5 / 6, bottom: c.h };
            draw_text(mdc, body, &mut rc, DT_CENTER | DT_WORDBREAK);
        };
        match c.state {
            CalState::Intro if c.session.ads.is_some() => panel(
                "Aim-down-sights calibration",
                &format!(
                    "{}  ·  sensitivity {}  ·  starting at multiplier {}\n\nKeep the right mouse button held, as you do in the game, and click the targets.\nThe clock stops while the button is up. In the game you may toggle it; here, hold it.\n\n{} blind stages, 2 short rounds of {} targets per stage (~2 minutes total).\nYour normal sensitivity stays the same. Only the multiplier changes between rounds.\n\nRun this outside the game. Press Space to begin, Esc to stop.",
                    c.session.game_name,
                    calibrate::format_sens(c.session.base_hip_sens()),
                    c.session.fmt(c.session.start_sens),
                    STAGES,
                    CAL_TARGETS_PER_ROUND
                ),
            ),
            CalState::Intro => {
                let cm = games::cm_per_360(c.session.base_set.dpi, c.session.start_sens, c.session.base_set.yaw);
                panel(
                    "Sensitivity calibration",
                    &format!(
                        "{}  ·  starting at {} ({:.1} cm/360°)\n\n{} blind stages, 2 short rounds of {} targets per stage (~2 minutes total).\nEach stage tests a lower and a higher sensitivity in random order, scores accuracy, speed and flick control automatically, and narrows in on your best sensitivity.\n\nRun this outside the game. Press Space to begin, Esc to stop.",
                        c.session.game_name,
                        calibrate::format_sens(c.session.start_sens),
                        cm,
                        STAGES,
                        CAL_TARGETS_PER_ROUND
                    ),
                );
            }
            CalState::Between => panel(&c.between_title, &c.between_body),
            CalState::Results => {
                if let Some(run) = &c.finished {
                    let mut body = format!(
                        "{}\nConfidence: {}\n\n",
                        run.verdict,
                        run.confidence.label()
                    );
                    for s in &run.stages {
                        let mark_lo = if s.winner == StageWinner::Low { "*" } else { " " };
                        let mark_hi = if s.winner == StageWinner::High { "*" } else { " " };
                        body += &format!(
                            "Stage {} (±{:.0}%):  {}low {} ({:.0}%, {:.0} ms)   vs   {}high {} ({:.0}%, {:.0} ms)   ->   {}\n",
                            s.stage,
                            s.spread_pct,
                            mark_lo,
                            run.fmt(s.low.sens),
                            s.low.accuracy_pct,
                            s.low.avg_ms,
                            mark_hi,
                            run.fmt(s.high.sens),
                            s.high.accuracy_pct,
                            s.high.avg_ms,
                            run.fmt(s.next_center_sens)
                        );
                    }
                    body += "\nPress Esc to close and open Aim Lens to see the convergence chart or use this value. Set it in the game too.";
                    panel(
                        &format!("Recommended: {}  ({:.1} cm/360°)", run.fmt(run.recommended_sens), run.recommended_cm360),
                        &body,
                    );
                }
            }
            CalState::Playing => {}
        }
        BitBlt(hdc, 0, 0, c.w, c.h, mdc, 0, 0, SRCCOPY);
        SelectObject(mdc, old_font);
        SelectObject(mdc, old_bmp);
        DeleteObject(bmp);
        DeleteDC(mdc);
        EndPaint(c.hwnd, &ps);
        c.last_paint = qpc();
    }
}

unsafe extern "system" fn calibrate_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if APP.is_null() || app().calibrate.is_none() {
        return DefWindowProcW(hwnd, msg, wp, lp);
    }
    match msg {
        WM_INPUT => {
            cal_raw(lp);
            return DefWindowProcW(hwnd, msg, wp, lp);
        }
        WM_PAINT => {
            if let Some(c) = app().calibrate.as_mut() {
                paint_calibrate(c);
            }
            return 0;
        }
        WM_ERASEBKGND => return 1,
        WM_KEYDOWN => {
            let key = wp as u16;
            if key == VK_ESCAPE {
                close_calibrate(true);
                return 0;
            }
            if key == VK_SPACE {
                if let Some(c) = app().calibrate.as_mut() {
                    if matches!(c.state, CalState::Intro | CalState::Between) {
                        start_cal_round(c);
                        InvalidateRect(hwnd, null(), 0);
                    }
                }
                return 0;
            }
        }
        WM_CLOSE => {
            // Alt+F4: without this the window goes but the calibration counts as running
            close_calibrate(true);
            return 0;
        }
        WM_ACTIVATE => {
            if (wp & 0xFFFF) != 0 {
                if let Some(c) = app().calibrate.as_mut() {
                    if let Some(at) = c.away_qpc.take() {
                        let away = qpc() - at;
                        c.spawn_qpc += away;
                        c.round_start_qpc += away;
                        if let Some(u) = c.unaimed_qpc.as_mut() {
                            *u += away;
                        }
                    }
                    SetCapture(hwnd);
                    let rc = RECT { left: c.ox, top: c.oy, right: c.ox + c.w, bottom: c.oy + c.h };
                    ClipCursor(&rc);
                }
            } else {
                // another window took the focus: let the pointer go
                ClipCursor(null());
                if let Some(c) = app().calibrate.as_mut() {
                    c.away_qpc = Some(qpc());
                    // the button's release would go unseen
                    if c.session.ads.is_some() {
                        c.unaimed_qpc.get_or_insert(qpc());
                    }
                }
            }
        }
        _ => {}
    }
    DefWindowProcW(hwnd, msg, wp, lp)
}
