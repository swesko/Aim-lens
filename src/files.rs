//! Reading recordings and writing reports; shared by the app and the command line.

use crate::analysis::{self, Settings};
use crate::rec;
use crate::report;
use std::path::{Path, PathBuf};

pub use crate::store::{append_csv as append_history, read_csv as read_history};

/// Analyse a recording file and write its report. Returns the report path.
pub fn make_report(base: &Path, recfile: &Path, add_history: bool) -> Result<PathBuf, String> {
    let r = rec::read(recfile).map_err(|e| format!("Could not read {}: {}", recfile.display(), e))?;
    let meta = crate::store::load_meta(recfile);
    let setup = crate::store::session_settings(base, &r, &meta);
    let set = setup.set;
    let sm = analysis::analyze(&r.events, &set);
    let stem = recfile.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "session".into());
    let hist_path = base.join("history.csv");
    let started = r.get("started");
    if add_history && sm.motion_events >= 2000 {
        append_history(&hist_path, &report::history_row(&sm, &set, &started));
    }
    let history = read_history(&hist_path);
    let html = report::session_html(&sm, &set, &setup.game, "Aim Lens report", &started, &r.get("device"), &history, false);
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
    let html = report::session_html(&sm, &set, "Call of Duty", "Aim Lens report (demo)", "Simulated player", "", &[], true);
    let dir = base.join("reports");
    let _ = std::fs::create_dir_all(&dir);
    let out = dir.join("demo.html");
    std::fs::write(&out, html).map_err(|e| e.to_string())?;
    Ok(out)
}
