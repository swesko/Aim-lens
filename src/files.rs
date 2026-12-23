//! Reading recordings and writing reports; shared by the app and the command line.

use crate::analysis::{self, Settings, COD_YAW};
use crate::rec;
use crate::report;
use std::path::{Path, PathBuf};

pub fn read_history(p: &Path) -> Vec<Vec<String>> {
    std::fs::read_to_string(p)
        .map(|s| s.lines().filter(|l| !l.trim().is_empty()).map(|l| l.split(',').map(|c| c.to_string()).collect()).collect())
        .unwrap_or_default()
}

pub fn append_history(p: &Path, row: &[String]) {
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(p) {
        let _ = writeln!(f, "{}", row.iter().map(|c| c.replace(',', ";")).collect::<Vec<_>>().join(","));
    }
}

/// Analyse a recording file and write its report. Returns the report path.
pub fn make_report(base: &Path, recfile: &Path, add_history: bool) -> Result<PathBuf, String> {
    let r = rec::read(recfile).map_err(|e| format!("Could not read {}: {}", recfile.display(), e))?;
    let mut set = Settings::new(r.get_f64("dpi", 800.0), r.get_f64("sens", 6.0), r.get_f64("fov", 100.0));
    set.yaw = r.get_f64("yaw", COD_YAW);
    set.ads = r.get_f64("ads", 1.0);
    // recordings made while the game was in front: Aim Lens was a background app
    set.background = match r.header.get("background") {
        Some(v) => v == "1",
        None => !r.get("title").trim().is_empty(),
    };
    if let Some(mc) = read_mouse_check(base) {
        set.checked_hz = mc.0;
        set.checked_steady = mc.1;
    }
    let sm = analysis::analyze(&r.events, &set);
    let stem = recfile.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "session".into());
    let hist_path = base.join("history.csv");
    let started = r.get("started");
    if add_history && sm.motion_events >= 2000 {
        append_history(&hist_path, &report::history_row(&sm, &set, &started));
    }
    let history = read_history(&hist_path);
    let html = report::session_html(&sm, &set, "Aim Lens report", &started, &r.get("device"), &history, false);
    let dir = base.join("reports");
    let _ = std::fs::create_dir_all(&dir);
    let out = dir.join(format!("{}.html", stem));
    std::fs::write(&out, html).map_err(|e| format!("Could not write the report: {}", e))?;
    Ok(out)
}

pub fn make_demo(base: &Path, profile: &str) -> Result<PathBuf, String> {
    use crate::synth::Profile;
    let p = match profile {
        "high_sens" => Profile::high_sens(),
        "low_sens" => Profile::low_sens(),
        "bad_signal" => Profile::bad_signal(),
        "shaky" => Profile::shaky(),
        "noisy_sensor" => Profile::noisy_sensor(),
        "trigger_happy" => Profile::trigger_happy(),
        _ => Profile::high_sens(),
    };
    let set = Settings::new(800.0, 6.0, 100.0);
    let evs = crate::synth::session(&p, &set, 1200.0, 11);
    let sm = analysis::analyze(&evs, &set);
    let html = report::session_html(&sm, &set, "Aim Lens report (demo)", "Simulated player", "", &[], true);
    let dir = base.join("reports");
    let _ = std::fs::create_dir_all(&dir);
    let out = dir.join("demo.html");
    std::fs::write(&out, html).map_err(|e| e.to_string())?;
    Ok(out)
}


pub use crate::store::{read_mouse_check, write_mouse_check};

/// The newest recording in the sessions folder.
pub fn newest_recording(base: &Path) -> Option<PathBuf> {
    let mut best: Option<(std::time::SystemTime, PathBuf)> = None;
    for e in std::fs::read_dir(base.join("sessions")).ok()?.flatten() {
        let p = e.path();
        if p.extension().map(|x| x == "aimrec").unwrap_or(false) {
            let t = e.metadata().and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH);
            if best.as_ref().map(|(bt, _)| t > *bt).unwrap_or(true) {
                best = Some((t, p));
            }
        }
    }
    best.map(|(_, p)| p)
}
