//! The pages of the window.

use super::theme::*;
use super::widgets::*;
use super::{now, open_path, set_start_with_windows, Edit, Studio, Tab};
use aimlens::analysis::{COD_YAW, HEAD_30M_DEG};
use aimlens::calibrate::{self, format_sens, CalibrationRun, Confidence, StageWinner, STAGES, TARGETS_PER_ROUND as CAL_TARGETS_PER_ROUND};
use aimlens::games::{self, sens_text};
use aimlens::report;
use aimlens::store::{self, cm_per_360, SessionData, SessionEntry};
use egui::{vec2, Align, CornerRadius, Layout, Margin, RichText, Stroke, Ui};

use aimlens::store::cmd::{AIMTEST as CMD_AIMTEST, CALIBRATE as CMD_CALIBRATE, CALIBRATE_ADS as CMD_CALIBRATE_ADS, CHECK as CMD_CHECK, START_REC as CMD_START, STOP_REC as CMD_STOP};

const LANDING_LABELS: [&str; 7] = ["far\nshort", "short", "a bit\nshort", "on\ntarget", "a bit\npast", "past", "far\npast"];
const CTX_LABELS: [&str; 4] = ["stopped", "following", "still\nflicking", "correcting"];

/// The yaw a session was analysed with (sessions cached before 2.1 have none).
fn yaw_of(d: &SessionData) -> f64 {
    if d.yaw > 0.0 {
        d.yaw
    } else {
        COD_YAW
    }
}

fn game_of(d: &SessionData) -> String {
    if d.game.is_empty() {
        "Call of Duty".into()
    } else {
        d.game.clone()
    }
}

fn game_id_of(d: &SessionData) -> String {
    if d.game_id.is_empty() {
        "cod".into()
    } else {
        d.game_id.clone()
    }
}

/// Does a session pass the game filter?
fn in_filter(st: &Studio, e: &SessionEntry) -> bool {
    match (&st.game_filter, &e.meta.data) {
        (None, _) => true,
        (Some(f), Some(d)) => &game_id_of(d) == f,
        (Some(_), None) => false,
    }
}

/// A "Game" picker: All games, or one game that has sessions.
fn game_filter_box(st: &mut Studio, ui: &mut Ui, salt: &str) {
    let mut ids: Vec<(String, String)> = Vec::new();
    for e in &st.sessions {
        if let Some(d) = &e.meta.data {
            let id = game_id_of(d);
            if !ids.iter().any(|(i, _)| i == &id) {
                ids.push((id, game_of(d)));
            }
        }
    }
    if ids.len() < 2 && st.game_filter.is_none() {
        return;
    }
    let cur = match &st.game_filter {
        None => "All games".to_string(),
        Some(f) => ids.iter().find(|(i, _)| i == f).map(|(_, n)| n.clone()).unwrap_or_else(|| f.clone()),
    };
    egui::ComboBox::from_id_salt(salt).selected_text(cur).width(170.0).show_ui(ui, |ui| {
        if ui.selectable_label(st.game_filter.is_none(), "All games").clicked() {
            st.game_filter = None;
        }
        for (id, n) in ids {
            if ui.selectable_label(st.game_filter.as_ref() == Some(&id), n).clicked() {
                st.game_filter = Some(id);
            }
        }
    });
}

fn landing_colors() -> [egui::Color32; 7] {
    [hex(0x9dc8f7), hex(0x338ced), hex(0x1b64be), hex(0x6f7480), hex(0xa33a3a), hex(0xeb6263), hex(0xf5a3a3)]
}

pub fn frame(st: &mut Studio, ui: &mut Ui) {
    egui::Panel::top("header").frame(egui::Frame::new().fill(hex(0x12151c)).inner_margin(Margin::symmetric(18, 10))).show(ui, |ui| header(st, ui));
    egui::Panel::left("nav")
        .resizable(false)
        .exact_size(196.0)
        .frame(egui::Frame::new().fill(hex(0x12151c)).inner_margin(Margin::symmetric(12, 14)))
        .show(ui, |ui| nav(st, ui));
    egui::CentralPanel::no_frame().frame(egui::Frame::new().fill(PAGE).inner_margin(Margin::symmetric(22, 16))).show(ui, |ui| {
        egui::ScrollArea::vertical().id_salt(("page", st.tab as u8)).auto_shrink([false, false]).show(ui, |ui| match st.tab {
            Tab::Overview => overview(st, ui),
            Tab::Sessions => sessions(st, ui),
            Tab::Compare => compare(st, ui),
            Tab::Trends => trends(st, ui),
            Tab::AimTests => aimtests(st, ui),
            Tab::Calibrate => calibrate_page(st, ui),
            Tab::Mouse => mouse(st, ui),
            Tab::Settings => settings(st, ui),
            Tab::Log => log(st, ui),
        });
    });
    toast(st, ui);
    delete_dialog(st, ui);
}

fn header(st: &mut Studio, ui: &mut Ui) {
    ui.horizontal(|ui| {
        logo(ui, 26.0);
        ui.label(RichText::new("Aim Lens").font(bold(19.0)).color(INK));
        ui.add_space(14.0);
        let alive = st.recorder_alive() || st.demo;
        let s = st.status.clone().unwrap_or_default();
        let (text, col) = if st.demo {
            ("Demo: simulated sessions".to_string(), S7)
        } else if !alive && st.other_copy {
            ("Another copy of Aim Lens is recording into a different folder".to_string(), CRIT)
        } else if !alive {
            ("Recorder isn't running".to_string(), MUTED)
        } else {
            match s.state.as_str() {
                "recording" if s.no_mouse => (format!("{} is in front, but no mouse movement arrives. Is the game running as administrator?", s.game), CRIT),
                "recording" => (
                    format!(
                        "Recording {}  {:02}:{:02}  ·  {}  ·  ~{} rounds",
                        s.game,
                        s.secs / 60,
                        s.secs % 60,
                        if s.game_in_front { "game in front" } else { "game not in front" },
                        s.shots
                    ),
                    CRIT,
                ),
                _ if old_recorder(&s) => ("Another version of the recorder is running: quit it in the tray, then open Aim Lens again".to_string(), CRIT),
                "waiting" if s.paused => ("Stopped by you. Auto-record is back once you leave the game for 90 s".to_string(), S4),
                "waiting" if s.game.is_empty() && !s.open_game.is_empty() => (format!("{} is open: recording starts when you go back to it", s.open_game), GOOD),
                "analysing" => ("Analysing your session…".to_string(), S4),
                "waiting" => (
                    if !s.game.is_empty() {
                        format!("{} in front", s.game)
                    } else if !s.front_title.is_empty() {
                        format!("Waiting for a game  ·  last window in front: {}", s.front_title.chars().take(40).collect::<String>())
                    } else {
                        "Waiting for a game".to_string()
                    },
                    GOOD,
                ),
                "aimtest" => ("Aim test running".to_string(), S4),
                "calibrate" => ("Sensitivity calibration running".to_string(), S6),
                "check" => ("Mouse check running".to_string(), S4),
                _ => ("Not recording".to_string(), S1),
            }
        };
        pill(ui, &text, col);
        if !alive && st.other_copy && ui.small_button("Use this one").on_hover_text("Quits the other copy in the tray and starts the recorder from this folder").clicked() {
            st.take_over();
        }
        if alive && !st.demo && s.state == "waiting" && s.game.is_empty() && s.open_game.is_empty() && !old_recorder(&s) && ui.small_button("Game not recognised?").on_hover_text("Shows the windows Aim Lens saw in front, and lets you link one to a game").clicked() {
            st.tab = Tab::Settings;
            st.show_recent = true;
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let state = if alive { s.state.as_str() } else { "" };
            let busy = matches!(state, "aimtest" | "calibrate" | "check");
            if ui.add_enabled(!busy && state != "recording", egui::Button::new("Calibrate")).on_hover_text("5 blind stages to narrow down your best sensitivity automatically. Not while a game is open.").clicked() {
                st.send(CMD_CALIBRATE);
            }
            if ui.add_enabled(!busy && state != "recording", egui::Button::new("Aim test")).on_hover_text("Three blind rounds at your sensitivity, 15% lower and 15% higher. Not while a game is open.").clicked() {
                st.send(CMD_AIMTEST);
            }
            if ui.add_enabled(!busy && state != "recording", egui::Button::new("Check mouse")).on_hover_text("Measures how often your mouse really reports, in about 4 seconds").clicked() {
                st.send(CMD_CHECK);
            }
            if state == "recording" {
                if ui.add(egui::Button::new(RichText::new("Stop recording").color(INK)).fill(hex(0x7a2326))).clicked() {
                    st.send(CMD_STOP);
                }
            } else if ui.add_enabled(!busy, egui::Button::new(RichText::new("Record").color(INK)).fill(hex(0x7a2326))).on_hover_text("Records until you press Stop. With auto-record on, recording also starts by itself when the game is in front.").clicked() {
                st.send(CMD_START);
            }
            if let Some((_, done, total)) = &st.working {
                ui.add(egui::Spinner::new());
                ui.label(small(format!("Analysing sessions {}/{}", done, total)));
            }
        });
    });
}

/// A recorder from another version is still in the tray (it says no version before 2.3).
fn old_recorder(s: &store::Status) -> bool {
    s.version != env!("CARGO_PKG_VERSION")
}

/// Adds or removes a session on the Compare page, which holds up to 6.
fn set_compare(st: &mut Studio, stem: &str, on: bool) {
    if !on {
        st.compare.remove(stem);
    } else if st.compare.len() < 6 {
        st.compare.insert(stem.to_string());
    } else {
        st.toast("Compare holds up to 6 sessions. Untick one first.");
    }
}

fn nav(st: &mut Studio, ui: &mut Ui) {
    let items = [
        (Tab::Overview, S1, "Overview"),
        (Tab::Sessions, S3, "Sessions"),
        (Tab::Compare, S2, "Compare"),
        (Tab::Trends, S7, "Trends"),
        (Tab::AimTests, S4, "Aim tests"),
        (Tab::Calibrate, S6, "Calibrate"),
        (Tab::Mouse, S5, "Mouse"),
        (Tab::Settings, INK2, "Settings"),
        (Tab::Log, INK2, "Log"),
    ];
    for (tab, dot, name) in items {
        let sel = st.tab == tab;
        let extra = if tab == Tab::Compare && !st.compare.is_empty() { format!("  {}", st.compare.len()) } else { String::new() };
        let text = RichText::new(format!("      {name}{extra}")).size(14.5).color(if sel { INK } else { INK2 });
        let b = egui::Button::new(text).fill(if sel { hex(0x232a38) } else { egui::Color32::TRANSPARENT }).stroke(Stroke::NONE).min_size(vec2(170.0, 34.0)).corner_radius(CornerRadius::same(8));
        let resp = ui.add(b);
        let r = resp.rect;
        ui.painter().circle_filled(egui::pos2(r.left() + 16.0, r.center().y), 4.0, if sel { dot } else { dot.gamma_multiply(0.55) });
        if resp.clicked() {
            st.tab = tab;
            if tab == Tab::Log {
                st.log_lines = store::read_log(&st.base, 2000);
            }
        }
        ui.add_space(2.0);
    }
    ui.with_layout(Layout::bottom_up(Align::LEFT), |ui| {
        ui.label(small(format!("Aim Lens {}", env!("CARGO_PKG_VERSION"))));
        ui.label(small(format!("{} sessions", st.sessions.len())));
    });
}

fn toast(st: &mut Studio, ui: &mut Ui) {
    if let Some((text, at)) = st.toast.clone() {
        if now() - at > 3.5 {
            st.toast = None;
            return;
        }
        let ctx = ui.ctx().clone();
        egui::Area::new(egui::Id::unique("aimlens-toast")).anchor(egui::Align2::CENTER_BOTTOM, vec2(0.0, -24.0)).show(&ctx, |ui| {
            egui::Frame::new().fill(hex(0x2a3245)).stroke(Stroke::new(1.0, S1)).corner_radius(CornerRadius::same(10)).inner_margin(Margin::symmetric(16, 10)).show(ui, |ui| {
                ui.label(RichText::new(text).color(INK).size(14.0));
            });
        });
        ctx.request_repaint_after(std::time::Duration::from_millis(250));
    }
}

fn delete_dialog(st: &mut Studio, ui: &mut Ui) {
    let Some(stem) = st.confirm_delete.clone() else { return };
    let label = st.entry(&stem).map(|e| e.label()).unwrap_or(stem.clone());
    let ctx = ui.ctx().clone();
    let mut close = false;
    egui::Window::new("Delete this session?").collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, vec2(0.0, 0.0)).show(&ctx, |ui| {
        ui.label(format!("{label} will be removed: the recording, its saved results and its report. This can't be undone."));
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if ui.add(egui::Button::new(RichText::new("Delete").color(INK)).fill(hex(0x7a2326))).clicked() {
                if st.recording_now().as_ref() == Some(&stem) {
                    st.toast("This session is still being recorded. Stop the recording first.");
                } else if let Some(e) = st.entry(&stem).cloned() {
                    store::delete_session(&st.base, &e);
                    store::log(&st.base, "window", &format!("deleted session {}", e.stem));
                }
                st.compare.remove(&stem);
                st.edit = None;
                st.reload();
                close = true;
            }
            if ui.button("Keep it").clicked() {
                close = true;
            }
        });
    });
    if close {
        st.confirm_delete = None;
    }
}

fn session_title(e: &SessionEntry) -> String {
    e.label()
}

fn settings_line(d: &SessionData) -> String {
    format!("{} · DPI {:.0} · sens {} · ADS {:.2} · {:.1} cm per 360°", game_of(d), d.dpi, sens_text(d.sens), d.ads, d.cm360)
}

// ---------------------------------------------------------------- overview

fn overview(st: &mut Studio, ui: &mut Ui) {
    let Some(cur) = st.current.clone().and_then(|c| st.entry(&c).cloned()) else {
        ui.label(h1("Welcome to Aim Lens"));
        ui.add_space(6.0);
        card(ui, "No sessions yet", "", |ui| {
            ui.label("Play with the game in front and Aim Lens records by itself (or press Record). When you leave the game, your session shows up here.");
            ui.add_space(6.0);
            ui.label(small("First, set your DPI and each game's sensitivity under Settings, and run Check mouse once."));
        });
        return;
    };
    ui.horizontal(|ui| {
        ui.label(h1(session_title(&cur)));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui.button("Full report").on_hover_text("Opens the printable report in your browser").clicked() {
                open_path(&store::report_path(&st.base, &cur));
            }
            let writing = st.recording_now().as_ref() == Some(&cur.stem);
            if ui.add_enabled(!writing, egui::Button::new("Session settings")).clicked() {
                start_edit(st, &cur);
                st.tab = Tab::Sessions;
            }
            let in_cmp = st.compare.contains(&cur.stem);
            if ui.button(if in_cmp { "Remove from compare" } else { "Add to compare" }).clicked() {
                set_compare(st, &cur.stem, !in_cmp);
            }
            // quick switch between sessions
            let labels: Vec<(String, String)> = st.sessions.iter().map(|e| (e.stem.clone(), e.label())).collect();
            egui::ComboBox::from_id_salt("pick").selected_text("Other session").width(170.0).show_ui(ui, |ui| {
                for (stem, l) in labels {
                    if ui.selectable_label(Some(&stem) == st.current.as_ref(), l).clicked() {
                        st.current = Some(stem);
                    }
                }
            });
        });
    });
    let Some(d) = cur.meta.data.clone() else {
        ui.add_space(8.0);
        if let Some(why) = st.failed.get(&cur.stem) {
            ui.label(format!("This session can't be shown. {why}"));
            return;
        }
        ui.horizontal(|ui| {
            ui.add(egui::Spinner::new());
            ui.label("Analysing this session…");
        });
        return;
    };
    ui.label(small(format!("{:.0} min recorded, {:.0} min of aiming · {}", d.minutes, d.aim_minutes, settings_line(&d))));
    if !cur.meta.note.is_empty() {
        ui.label(RichText::new(&cur.meta.note).italics().color(INK2));
    }
    if d.rounds > d.shots {
        ui.label(small(format!("About {} rounds fired from {} trigger pulls (fire rate {:.0} rounds a minute); {:.0}% of the rounds went off while the crosshair was flicking.", d.rounds, d.shots, d.rpm, d.rounds_moving_pct)));
    }
    if let Some(acc) = cur.meta.accuracy {
        ui.label(small(format!("In-game accuracy you entered: {acc:.1}%. Aim Lens estimates that {:.0}% of trigger pulls missed.", d.probable_miss_pct)));
    }
    ui.add_space(10.0);

    // tiles
    ui.columns(5, |c| {
        let fl_note = format!("{:.0}% past · {:.0}% short · {:.0}% close", d.over_pct, d.under_pct, d.clean_pct);
        let tone = if d.over_pct >= 35.0 { Some(CRIT) } else if d.over_pct >= 22.0 { Some(WARN) } else { Some(GOOD) };
        let _ = kpi_r(&mut c[0], if d.flick_basis_shots { "Aimed flicks (shot or ADS)" } else { "Flicks" }, &d.flicks_judged.to_string(), &fl_note, tone)
            .on_hover_text(if d.flick_basis_shots { format!("Flicks followed within 0.6 s by a shot or by aiming down sights. {} of them had no shot, only aiming down sights.", d.ads_only_flicks) } else { "Too few aimed flicks, so these are all flicks up to 45°.".to_string() });
        let wt = if d.shake_head_pct > 60.0 { CRIT } else if d.shake_head_pct > 35.0 { WARN } else { GOOD };
        if d.shake_mm > 0.0 {
            kpi(&mut c[1], "Hand wobble (slow hip-fire aim)", &format!("{:.2} mm", d.shake_mm), &format!("crosshair {:.2}° · {:.0}% of a head at 30 m", d.shake_deg, d.shake_head_pct), Some(wt));
        } else {
            kpi(&mut c[1], "Hand wobble (slow hip-fire aim)", "—", "no slow hip-fire aiming to measure", None);
        }
        let mt = if d.moving_shot_pct > 30.0 { WARN } else { GOOD };
        kpi(&mut c[2], "Fired while still moving", &format!("{:.0}%", d.moving_shot_pct), &format!("~{} rounds · {} pulls", d.rounds.max(d.shots), d.shots), Some(mt));
        kpi(&mut c[3], "Settle after a flick", &format!("{:.0} ms", d.median_settle_ms), &format!("typical flick {:.0}°", d.median_flick_deg), None);
        let (sig, note, t) = match st.mouse_check.as_ref() {
            Some((hz, steady, _)) if d.signal_throttled => (
                format!("{:.0} Hz", hz),
                format!("mouse check · {:.0}% on time", steady),
                if *hz < 400.0 { CRIT } else if *steady < 92.0 { WARN } else { GOOD },
            ),
            None if d.signal_throttled => ("?".to_string(), "run Check mouse once".to_string(), MUTED),
            _ => (
                format!("{:.0} Hz", d.poll_hz),
                format!("{:.0}% on time", d.poll_steady_pct),
                if d.poll_steady_pct < 80.0 { CRIT } else if d.poll_steady_pct < 92.0 { WARN } else { GOOD },
            ),
        };
        kpi(&mut c[4], "Mouse signal", &sig, &note, Some(t));
    });
    ui.add_space(10.0);

    card(ui, "The short answer", "", |ui| {
        for f in &d.findings {
            finding(ui, &f.level, &f.title, &f.text);
            ui.add_space(6.0);
        }
    });
    ui.add_space(10.0);

    ui.columns(2, |c| {
        card(&mut c[0], "Where your flicks first stop", "Left: stopped short and pushed again. Right: went past and came back, which grows when sensitivity is too high.", |ui| {
            let tot: u64 = d.landing_bins.iter().sum();
            let vals: Vec<f64> = d.landing_bins.iter().map(|&n| if tot > 0 { n as f64 * 100.0 / tot as f64 } else { 0.0 }).collect();
            bars(ui, "landing", &LANDING_LABELS, &vals, &landing_colors(), 230.0, "%");
        });
        card(&mut c[1], "What the crosshair was doing when you fired", "Share of trigger pulls. A spray is judged by the moment it starts.", |ui| {
            let tot: u64 = d.click_ctx.iter().sum();
            let vals: Vec<f64> = d.click_ctx.iter().map(|&n| if tot > 0 { n as f64 * 100.0 / tot as f64 } else { 0.0 }).collect();
            bars(ui, "ctx", &CTX_LABELS, &vals, &[S1, S3, CRIT, WARN], 230.0, "%");
        });
    });
    ui.add_space(10.0);

    if d.groups.iter().any(|g| g.n >= store::GROUP_MIN) {
        breakdown(ui, "groups", "The same flicks, split up. A bar shows how many stopped short, landed close or went past.", &d.groups);
        ui.add_space(10.0);
    }

    // sensitivity trade-off with a live slider
    card(ui, "Try a different sensitivity", "Your hand wobble stays the same in millimetres; what changes is how far it moves the crosshair. Lower sensitivity = steadier crosshair, but more arm for big turns.", |ui| {
        let sens0 = d.sens.max(1e-6);
        ui.horizontal(|ui| {
            ui.label("Sensitivity");
            let mut s = sens0 * st.try_mult;
            if ui.add(egui::Slider::new(&mut s, (sens0 * 0.5)..=(sens0 * 1.5)).fixed_decimals(if sens0 < 1.0 { 3 } else { 2 })).changed() {
                st.try_mult = (s / sens0).clamp(0.5, 1.5);
            }
            if ui.small_button("back to mine").clicked() {
                st.try_mult = 1.0;
            }
        });
        let m = st.try_mult;
        let head = d.shake_head_pct * m;
        let yaw = yaw_of(&d);
        let cm180 = cm_per_360(d.dpi, sens0 * m, yaw) / 2.0;
        ui.columns(3, |c| {
            kpi(&mut c[0], "Crosshair wobble", &format!("{:.0}% of a head", head), &format!("now {:.0}%", d.shake_head_pct), Some(if head > 60.0 { CRIT } else if head > 35.0 { WARN } else { GOOD }));
            kpi(&mut c[1], "Mouse travel for a 180° turn", &format!("{:.1} cm", cm180), &format!("now {:.1} cm", cm_per_360(d.dpi, sens0, yaw) / 2.0), None);
            kpi(&mut c[2], "Full 360° turn", &format!("{:.1} cm", cm180 * 2.0), &format!("eDPI {:.0}", d.dpi * sens0 * m), None);
        });
        let xs: Vec<f64> = (0..=20).map(|i| sens0 * (0.5 + 0.05 * i as f64)).collect();
        let shake_pts: Vec<[f64; 2]> = xs.iter().map(|&x| [x, d.shake_head_pct * x / sens0]).collect();
        ui.columns(2, |c| {
            c[0].label(small("Crosshair wobble, % of a head at 30 m"));
            lines(&mut c[0], "trade1", vec![Series::new("wobble", S1, shake_pts).fill()], LineOpts {
                height: 170.0, x_fmt: Box::new(sens_text), y_unit: "%", vlines: vec![(sens0, MUTED), (sens0 * m, S2)], y_min: Some(0.0), y_max: None, legend: false, x_whole: false, hide_y: false,
            });
            let travel: Vec<[f64; 2]> = xs.iter().map(|&x| [x, cm_per_360(d.dpi, x, yaw) / 2.0]).collect();
            c[1].label(small("Mouse travel for 180°, cm"));
            lines(&mut c[1], "trade2", vec![Series::new("cm for 180°", S3, travel).fill()], LineOpts {
                height: 170.0, x_fmt: Box::new(sens_text), y_unit: " cm", vlines: vec![(sens0, MUTED), (sens0 * m, S2)], y_min: Some(0.0), y_max: None, legend: false, x_whole: false, hide_y: false,
            });
        });
        if d.ads_shake_mm > 0.0 {
            ui.label(small(format!(
                "While aiming down sights (ADS {:.2}) the same hand wobble ({:.2} mm) moves the crosshair about {:.2}°.",
                d.ads, d.ads_shake_mm, d.ads_shake_deg
            )));
        }
    });

    if d.over_by_block.iter().filter(|v| v.is_finite()).count() >= 2 {
        ui.add_space(10.0);
        card(ui, "Over the session", "Share of flicks that went past the target, per 5 minutes. A rise at the end usually means tiredness.", |ui| {
            let pts: Vec<[f64; 2]> = d.over_by_block.iter().enumerate().filter(|(_, v)| v.is_finite()).map(|(i, v)| [(i as f64 + 0.5) * 5.0, *v as f64]).collect();
            lines(ui, "blocks", vec![Series::new("past the target", S2, pts).points()], LineOpts {
                height: 170.0, x_fmt: Box::new(|x| format!("{x:.0} min")), y_unit: "%", vlines: vec![], y_min: Some(0.0), y_max: None, legend: false, x_whole: false, hide_y: false,
            });
        });
    }
}

/// The judged flicks split by size, direction and part of the session.
fn breakdown(ui: &mut Ui, id: &str, sub: &str, groups: &[store::FlickGroup]) {
    card(ui, "Which flicks go wrong", sub, |ui| {
        ui.horizontal(|ui| {
            for (t, c) in [("stopped short", S1), ("landed close", S3), ("went past", S2)] {
                legend_chip(ui, t, c);
                ui.add_space(10.0);
            }
        });
        ui.add_space(4.0);
        egui::Grid::new(id).spacing(vec2(18.0, 7.0)).show(ui, |ui| {
            for h in ["", "Flicks", "", "Short", "Past", "Settle"] {
                ui.label(RichText::new(h).color(INK2).size(12.5));
            }
            ui.end_row();
            let mut kind = "";
            for g in groups {
                if !kind.is_empty() && kind != g.kind {
                    ui.label("");
                    ui.end_row();
                }
                kind = &g.kind;
                ui.label(&g.label);
                ui.label(g.n.to_string());
                if g.n < store::GROUP_MIN {
                    ui.label(small(format!("too few to say (needs {})", store::GROUP_MIN)));
                    ui.end_row();
                    continue;
                }
                let (rect, _) = ui.allocate_exact_size(vec2(320.0, 14.0), egui::Sense::hover());
                let clean = g.n - g.over - g.under;
                let mut x = rect.left();
                for (k, c) in [(g.under, S1), (clean, S3), (g.over, S2)] {
                    let w = rect.width() * k as f32 / g.n as f32;
                    if w > 0.0 {
                        // a thin gap keeps the parts apart
                        let part = egui::Rect::from_min_size(egui::pos2(x, rect.top()), vec2((w - 2.0).max(1.0), rect.height()));
                        ui.painter().rect_filled(part, CornerRadius::same(2), c);
                    }
                    x += w;
                }
                ui.label(format!("{:.0}%", g.under_pct()));
                ui.label(format!("{:.0}%", g.over_pct()));
                ui.label(format!("{:.0} ms", g.settle_ms));
                ui.end_row();
            }
        });
        ui.add_space(6.0);
        let diffs = store::group_differences(groups);
        if diffs.is_empty() {
            ui.label(small("No difference between these groups is big enough to rule out luck."));
        }
        for t in diffs {
            ui.label(RichText::new(t).color(WARN));
        }
    });
}

// ---------------------------------------------------------------- sessions

fn start_edit(st: &mut Studio, e: &SessionEntry) {
    let d = e.meta.data.clone().unwrap_or_default();
    let game = e.meta.game.clone().unwrap_or_else(|| game_id_of(&d));
    let g = st.cfg.game(&game).cloned().unwrap_or_else(|| st.cfg.main_game().clone());
    st.edit = Some(Edit {
        stem: e.stem.clone(),
        name: e.meta.name.clone(),
        note: e.meta.note.clone(),
        game,
        dpi: if d.dpi > 0.0 { d.dpi } else { st.cfg.dpi },
        sens: if d.sens > 0.0 { d.sens } else { g.sens },
        ads: if d.ads > 0.0 { d.ads } else { g.ads },
        has_acc: e.meta.accuracy.is_some(),
        rpm: e.meta.rpm.unwrap_or(if d.rpm > 0.0 || d.version >= 6 { d.rpm } else { g.rpm }),
        accuracy: e.meta.accuracy.unwrap_or(20.0),
    });
}

fn sessions(st: &mut Studio, ui: &mut Ui) {
    ui.horizontal(|ui| {
        ui.label(h1("Sessions"));
        ui.add_space(12.0);
        ui.add(egui::TextEdit::singleline(&mut st.search).hint_text("Search name, date or note").desired_width(220.0));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui.add_enabled(st.working.is_none(), egui::Button::new("Analyse all again")).clicked() {
                let all = st.sessions.clone();
                st.failed.clear();
                st.analyse(all);
            }
            if ui.button("Export").on_hover_text("Saves all sessions and calibrations as CSV files, for a spreadsheet or Python, and opens their folder").clicked() {
                match store::export_csv(&st.base) {
                    Ok(dir) => {
                        st.toast("Saved to the exports folder.");
                        open_path(&dir);
                    }
                    Err(e) => st.toast(&format!("Couldn't save the export: {e}")),
                }
            }
            // sessions whose settings differ from their game's current settings
            let cfg = st.cfg.clone();
            let wrong: Vec<SessionEntry> = st
                .sessions
                .iter()
                .filter(|e| in_filter(st, e))
                .filter(|e| {
                    e.meta.data.as_ref().map(|d| match cfg.game(&game_id_of(d)) {
                        Some(g) => (d.sens - g.sens).abs() > 1e-6 || (d.dpi - cfg.dpi).abs() > 1e-6 || (g.right_ads && d.right_ads && (d.ads - g.ads).abs() > 1e-6) || (d.rpm - g.rpm).abs() > 1e-6,
                        None => false,
                    }).unwrap_or(false)
                })
                .cloned()
                .collect();
            if !wrong.is_empty()
                && ui
                    .add_enabled(st.working.is_none(), egui::Button::new(format!("Use my settings for all ({})", wrong.len())))
                    .on_hover_text(format!("Re-analyses these sessions with DPI {} and each game's sensitivity, ADS and fire rate from Settings. Only do this if they were played with those settings.", cfg.dpi))
                    .clicked()
            {
                for e in &wrong {
                    let Some(d) = &e.meta.data else { continue };
                    let Some(g) = cfg.game(&game_id_of(d)) else { continue };
                    let mut m = store::load_meta(&e.rec);
                    m.dpi = Some(cfg.dpi);
                    m.sens = Some(g.sens);
                    m.ads = Some(g.ads);
                    m.rpm = Some(g.rpm);
                    store::save_meta(&e.rec, &m);
                }
                store::log(&st.base, "window", &format!("applied current settings to {} sessions", wrong.len()));
                st.reload();
                st.analyse(wrong);
            }
            game_filter_box(st, ui, "sess_game");
        });
    });
    ui.label(small("Tick sessions to compare them. Click a row to open it."));
    ui.add_space(8.0);

    struct GameEditInfo {
        id: String,
        name: String,
        lo: f64,
        hi: f64,
        yaw: f64,
        right_ads: bool,
    }
    let cfg_games: Vec<GameEditInfo> = st.cfg.games.iter().map(|g| {
        let (lo, hi) = g.sens_range();
        GameEditInfo { id: g.id.clone(), name: g.name.clone(), lo, hi, yaw: g.yaw, right_ads: g.right_ads }
    }).collect();
    let mut edit_yaw = COD_YAW;
    if let Some(ed) = st.edit.as_mut() {
        let mut save = false;
        let mut cancel = false;
        let mut delete = false;
        card(ui, "Session settings", "Fix the settings this session was played with, then it's analysed again. Degrees change with sensitivity; millimetres don't.", |ui| {
            egui::Grid::new("edit").num_columns(2).spacing(vec2(14.0, 10.0)).show(ui, |ui| {
                ui.label("Name");
                ui.add(egui::TextEdit::singleline(&mut ed.name).hint_text("for example: new mouse pad").desired_width(300.0));
                ui.end_row();
                ui.label("Note");
                ui.add(egui::TextEdit::singleline(&mut ed.note).desired_width(420.0));
                ui.end_row();
                ui.label("In-game accuracy");
                ui.horizontal(|ui| {
                    ui.checkbox(&mut ed.has_acc, "");
                    ui.add_enabled(ed.has_acc, egui::DragValue::new(&mut ed.accuracy).range(0.0..=100.0).speed(0.1).max_decimals(1).suffix(" %"));
                    ui.label(small("from the game's after-match screen or stats, if it shows one"));
                });
                ui.end_row();
                ui.label("Game");
                let gname = cfg_games.iter().find(|g| g.id == ed.game).map(|g| g.name.clone()).unwrap_or_else(|| ed.game.clone());
                egui::ComboBox::from_id_salt("edit_game").selected_text(gname).width(220.0).show_ui(ui, |ui| {
                    for g in &cfg_games {
                        if ui.selectable_label(ed.game == g.id, &g.name).clicked() {
                            ed.game = g.id.clone();
                        }
                    }
                });
                ui.end_row();
                ui.label("Mouse DPI");
                ui.add(egui::Slider::new(&mut ed.dpi, 100.0..=6400.0).logarithmic(true).step_by(50.0).fixed_decimals(0));
                ui.end_row();
                let (lo, hi, yaw, right) = cfg_games.iter().find(|g| g.id == ed.game).map(|g| (g.lo, g.hi, g.yaw, g.right_ads)).unwrap_or((0.5, 20.0, COD_YAW, true));
                ui.label("Sensitivity");
                let (lo, hi) = (lo.min(ed.sens).max(1e-4), hi.max(ed.sens));
                ui.add(egui::Slider::new(&mut ed.sens, lo..=hi).logarithmic(true).step_by(0.001).max_decimals(3));
                ui.end_row();
                ui.label("Fire rate");
                ui.horizontal(|ui| {
                    ui.add(egui::DragValue::new(&mut ed.rpm).range(0.0..=1500.0).speed(5.0).max_decimals(0).suffix(" rounds/min"));
                    ui.label(small("0 = one round per click"));
                });
                ui.end_row();
                if right {
                    ui.label("ADS multiplier");
                    ui.add(egui::Slider::new(&mut ed.ads, 0.05..=2.0).step_by(0.01).fixed_decimals(2));
                    ui.end_row();
                }
                edit_yaw = yaw;
            });
            ui.label(small(format!("{:.1} cm per 360° at these settings", cm_per_360(ed.dpi, ed.sens, edit_yaw))));
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui.add(egui::Button::new(RichText::new("Save and analyse again").color(INK)).fill(hex(0x1f3f66))).clicked() {
                    save = true;
                }
                if ui.button("Cancel").clicked() {
                    cancel = true;
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.add(egui::Button::new(RichText::new("Delete session").color(CRIT))).clicked() {
                        delete = true;
                    }
                });
            });
        });
        ui.add_space(10.0);
        if save {
            let ed = st.edit.take().unwrap();
            if let Some(e) = st.entry(&ed.stem).cloned() {
                let mut m = store::load_meta(&e.rec);
                m.name = ed.name.trim().to_string();
                m.note = ed.note.trim().to_string();
                m.accuracy = if ed.has_acc { Some((ed.accuracy * 10.0).round() / 10.0) } else { None };
                // analyse again only when something that changes the numbers changed
                let reanalyse = if let Some(d) = m.data.clone() {
                    let same = m.game.clone().unwrap_or_else(|| game_id_of(&d)) == ed.game
                        && (d.dpi - ed.dpi).abs() < 1e-9
                        && (d.sens - ed.sens).abs() < 1e-9
                        && (d.ads - ed.ads).abs() < 1e-9
                        && (d.rpm - ed.rpm).abs() < 1e-9;
                    if !same {
                        m.game = Some(ed.game.clone());
                        m.dpi = Some(ed.dpi);
                        m.sens = Some(ed.sens);
                        m.ads = Some(ed.ads);
                        // left alone, it keeps following the game's setting
                        if (d.rpm - ed.rpm).abs() >= 1e-9 {
                            m.rpm = Some(ed.rpm);
                        }
                        m.data = None;
                        st.failed.remove(&ed.stem);
                    }
                    !same
                } else {
                    // unanalysed session: only override settings if they differ from what start_edit seeded
                    let init_game = m.game.clone().unwrap_or_else(|| "cod".into());
                    let g = st.cfg.game(&init_game).cloned().unwrap_or_else(|| st.cfg.main_game().clone());
                    let init_rpm = m.rpm.unwrap_or(g.rpm);
                    let touched = ed.game != init_game
                        || (ed.dpi - st.cfg.dpi).abs() >= 1e-9
                        || (ed.sens - g.sens).abs() >= 1e-9
                        || (ed.ads - g.ads).abs() >= 1e-9
                        || (ed.rpm - init_rpm).abs() >= 1e-9;
                    if touched {
                        m.game = Some(ed.game.clone());
                        m.dpi = Some(ed.dpi);
                        m.sens = Some(ed.sens);
                        m.ads = Some(ed.ads);
                        if (ed.rpm - init_rpm).abs() >= 1e-9 {
                            m.rpm = Some(ed.rpm);
                        }
                        st.failed.remove(&ed.stem);
                    }
                    touched
                };
                store::save_meta(&e.rec, &m);
                store::log(&st.base, "window", &format!("session {} saved: {}, DPI {}, sens {:.3}, ADS {:.2}, {:.0} rounds per minute, in-game accuracy {}", e.stem, ed.game, ed.dpi, ed.sens, ed.ads, ed.rpm, m.accuracy.map(|a| format!("{a}%")).unwrap_or_else(|| "not given".into())));
                st.reload();
                if reanalyse {
                    if let Some(e2) = st.entry(&ed.stem).cloned() {
                        st.analyse(vec![e2]);
                    }
                    st.toast("Saved. Analysing again…");
                } else {
                    st.toast("Saved.");
                }
            }
        } else if cancel {
            st.edit = None;
        } else if delete {
            st.confirm_delete = st.edit.as_ref().map(|e| e.stem.clone());
        }
    }

    let q = st.search.to_lowercase();
    let rows: Vec<SessionEntry> = st
        .sessions
        .iter()
        .filter(|e| in_filter(st, e))
        .filter(|e| q.is_empty() || e.label().to_lowercase().contains(&q) || e.meta.note.to_lowercase().contains(&q) || e.stem.contains(&q) || e.meta.data.as_ref().map(|d| d.game.to_lowercase().contains(&q)).unwrap_or(false))
        .cloned()
        .collect();
    if rows.is_empty() {
        card(ui, "", "", |ui| ui.label("No sessions yet."));
        return;
    }
    card(ui, "", "", |ui| {
        let recording = st.recording_now().unwrap_or_default();
        egui::Grid::new("sessions").num_columns(14).striped(true).spacing(vec2(16.0, 8.0)).min_col_width(20.0).show(ui, |ui| {
            for h in ["", "Session", "Game", "Min", "Sens", "ADS", "Past", "Short", "Close", "Wobble", "Fired moving", "Rounds", "In-game acc.", ""] {
                ui.label(RichText::new(h).size(12.5).color(INK2));
            }
            ui.end_row();
            for e in &rows {
                let mut on = st.compare.contains(&e.stem);
                if ui.checkbox(&mut on, "").on_hover_text("Compare").changed() {
                    set_compare(st, &e.stem, on);
                }
                let sel = st.current.as_deref() == Some(&e.stem);
                if ui.add(egui::Button::new(RichText::new(e.label()).color(if sel { S1 } else { INK })).frame(false)).on_hover_text(if e.meta.note.is_empty() { "Open" } else { &e.meta.note }).clicked() {
                    st.current = Some(e.stem.clone());
                    st.tab = Tab::Overview;
                }
                match &e.meta.data {
                    _ if !recording.is_empty() && recording == e.stem => {
                        ui.label(RichText::new("recording now").color(CRIT).size(12.5));
                        for _ in 0..10 {
                            ui.label("");
                        }
                    }
                    Some(d) => {
                        ui.label(RichText::new(game_of(d)).color(INK2));
                        ui.label(format!("{:.0}", d.minutes));
                        ui.label(sens_text(d.sens));
                        ui.label(format!("{:.2}", d.ads));
                        ui.label(RichText::new(format!("{:.0}%", d.over_pct)).color(if d.over_pct >= 35.0 { CRIT } else if d.over_pct >= 22.0 { WARN } else { INK }));
                        ui.label(format!("{:.0}%", d.under_pct));
                        ui.label(format!("{:.0}%", d.clean_pct));
                        ui.label(RichText::new(if d.shake_mm > 0.0 { format!("{:.2} mm", d.shake_mm) } else { "—".into() }).color(if d.shake_head_pct > 60.0 { CRIT } else if d.shake_head_pct > 35.0 { WARN } else { INK }));
                        ui.label(format!("{:.0}%", d.moving_shot_pct));
                        ui.label(d.rounds.max(d.shots).to_string()).on_hover_text(format!("{} trigger pulls; about {} rounds at {:.0} rounds a minute", d.shots, d.rounds.max(d.shots), d.rpm));
                        ui.label(e.meta.accuracy.map(|a| format!("{a:.1}%")).unwrap_or_else(|| "—".into()));
                    }
                    None => {
                        match st.failed.get(&e.stem) {
                            Some(why) => ui.label(RichText::new("can't be read").color(WARN).size(12.5)).on_hover_text(why),
                            None => ui.label(small("analysing…")),
                        };
                        for _ in 0..10 {
                            ui.label("");
                        }
                    }
                }
                let writing = !recording.is_empty() && recording == e.stem;
                if ui.add_enabled(!writing, egui::Button::new("Edit").small()).clicked() {
                    start_edit(st, e);
                }
                ui.end_row();
            }
        });
    });
}

// ---------------------------------------------------------------- compare

fn compare(st: &mut Studio, ui: &mut Ui) {
    ui.label(h1("Compare sessions"));
    let picked: Vec<SessionEntry> = st.sessions.iter().filter(|e| st.compare.contains(&e.stem) && e.meta.data.is_some()).take(6).cloned().collect();
    ui.horizontal_wrapped(|ui| {
        ui.label(small("Pick up to 6:"));
        let all: Vec<(String, String)> = st.sessions.iter().map(|e| (e.stem.clone(), e.label())).collect();
        for (stem, label) in all {
            let on = st.compare.contains(&stem);
            if ui.selectable_label(on, label).clicked() {
                set_compare(st, &stem, !on);
            }
        }
    });
    ui.add_space(8.0);
    if picked.len() < 2 {
        card(ui, "", "", |ui| ui.label("Pick two or more sessions above, or tick them on the Sessions page."));
        return;
    }
    let named: Vec<(String, egui::Color32, SessionData)> = picked.iter().enumerate().map(|(i, e)| (e.label(), SERIES[i % SERIES.len()], e.meta.data.clone().unwrap())).collect();
    let accs: Vec<Option<f64>> = picked.iter().map(|e| e.meta.accuracy).collect();
    // smoothed curves are costly: work them out once per session, not every frame
    for (e, (_, _, d)) in picked.iter().zip(named.iter()) {
        let key = format!("{}#{}", e.stem, d.version);
        if !st.kde.contains_key(&(key.clone(), 0)) {
            st.kde.insert((key.clone(), 0), density(&d.landings, -60.0, 60.0, 6.0));
            st.kde.insert((key.clone(), 1), density(&d.settles, 0.0, 450.0, 25.0));
        }
    }
    let mut kde: std::collections::HashMap<(usize, u8), Vec<[f64; 2]>> = std::collections::HashMap::new(); // by position: two sessions can have the same name
    for (i, (e, (_, _, d))) in picked.iter().zip(named.iter()).enumerate() {
        let key = format!("{}#{}", e.stem, d.version);
        for k in 0u8..2 {
            if let Some(v) = st.kde.get(&(key.clone(), k)) {
                kde.insert((i, k), v.clone());
            }
        }
    }

    ui.horizontal_wrapped(|ui| {
        for (n, c, d) in &named {
            legend_chip(ui, &format!("{n}  ({}, sens {})", game_of(d), sens_text(d.sens)), *c);
            ui.add_space(10.0);
        }
    });
    ui.add_space(6.0);

    // side-by-side numbers
    card(ui, "Side by side", "Green marks the better value in each row.", |ui| {
        type CmpRow = (&'static str, fn(&SessionData) -> f64, &'static str, bool);
        let rows: &[CmpRow] = &[
            ("Flicks past the target", |d| d.over_pct, "%", false),
            ("Flicks stopped short", |d| d.under_pct, "%", false),
            ("Flicks landed close", |d| d.clean_pct, "%", true),
            ("Time to settle after a flick", |d| d.median_settle_ms, " ms", false),
            ("Hand wobble", |d| d.shake_mm, " mm", false),
            ("Crosshair wobble (% of a head)", |d| d.shake_head_pct, "%", false),
            ("Fired while still moving", |d| d.moving_shot_pct, "%", false),
            ("Estimated misses", |d| d.probable_miss_pct, "%", false),
            ("Rounds fired while flicking", |d| d.rounds_moving_pct, "%", false),
            ("Rounds per minute (estimated)", |d| d.rounds.max(d.shots) as f64 / d.minutes.max(0.1), "", true),
            ("cm per 360°", |d| d.cm360, " cm", true),
        ];
        egui::Grid::new("cmp").striped(true).spacing(vec2(22.0, 6.0)).show(ui, |ui| {
            ui.label("");
            for (n, c, _) in &named {
                ui.label(RichText::new(n).color(*c).strong());
            }
            ui.end_row();
            for &(label, f, unit, higher_better) in rows {
                ui.label(RichText::new(label).color(INK2));
                let vals: Vec<f64> = named.iter().map(|(_, _, d)| f(d)).collect();
                // a wobble of 0 means no slow-aim stretch was found, not a perfect hand
                let missing = |v: f64| (label == "Hand wobble" || label.starts_with("Crosshair wobble")) && v <= 0.0;
                let real: Vec<f64> = vals.iter().cloned().filter(|v| !missing(*v)).collect();
                let best = if higher_better { real.iter().cloned().fold(f64::MIN, f64::max) } else { real.iter().cloned().fold(f64::MAX, f64::min) };
                let neutral = label == "cm per 360°" || label.starts_with("Rounds per minute");
                for v in &vals {
                    if missing(*v) {
                        ui.label(RichText::new("—").color(MUTED)).on_hover_text("No slow-aim stretch in this session to measure");
                        continue;
                    }
                    let txt = match unit {
                        " mm" => format!("{:.2}{}", v, unit),
                        "%" | " ms" => format!("{:.0}{}", v, unit),
                        _ => format!("{}{}", trim_num(*v), unit),
                    };
                    let c = if !neutral && (*v - best).abs() < 1e-9 { GOOD } else { INK };
                    ui.label(RichText::new(txt).color(c));
                }
                ui.end_row();
            }
            if accs.iter().any(|a| a.is_some()) {
                ui.label(RichText::new("In-game accuracy (you entered)").color(INK2));
                let best = accs.iter().flatten().cloned().fold(f64::MIN, f64::max);
                for a in &accs {
                    match a {
                        Some(v) => ui.label(RichText::new(format!("{v:.1}%")).color(if accs.iter().flatten().count() > 1 && (*v - best).abs() < 1e-9 { GOOD } else { INK })),
                        None => ui.label(RichText::new("—").color(MUTED)),
                    };
                }
                ui.end_row();
            }
        });
    });
    ui.add_space(10.0);

    ui.columns(2, |c| {
        card(&mut c[0], "Where flicks first stop", "Smoothed share of flicks. Peaks right of 0 = going past the target.", |ui| {
            let series: Vec<Series> = named.iter().enumerate().map(|(i, (n, col, d))| Series::new(n.clone(), *col, kde.get(&(i, 0)).cloned().unwrap_or_else(|| density(&d.landings, -60.0, 60.0, 6.0)))).collect();
            lines(ui, "cmp_land", series, LineOpts {
                height: 230.0, x_fmt: Box::new(|x| if x.abs() < 0.5 { "on target".into() } else if x < 0.0 { format!("{:.0}% short", -x) } else { format!("{:.0}% past", x) }), y_unit: "", vlines: vec![(0.0, MUTED)], y_min: Some(0.0), y_max: None, legend: false, x_whole: false, hide_y: true,
            });
        });
        card(&mut c[1], "Time to settle after a flick", "Smoothed share of flicks. Further left = steadier, faster stops.", |ui| {
            let series: Vec<Series> = named.iter().enumerate().map(|(i, (n, col, d))| Series::new(n.clone(), *col, kde.get(&(i, 1)).cloned().unwrap_or_else(|| density(&d.settles, 0.0, 450.0, 25.0)))).collect();
            lines(ui, "cmp_settle", series, LineOpts {
                height: 230.0, x_fmt: Box::new(|x| format!("{x:.0} ms")), y_unit: "", vlines: vec![], y_min: Some(0.0), y_max: None, legend: false, x_whole: false, hide_y: true,
            });
        });
    });
    ui.add_space(10.0);
    ui.columns(2, |c| {
        card(&mut c[0], "What the crosshair was doing when you fired", "", |ui| {
            let groups: Vec<(String, egui::Color32, Vec<f64>)> = named
                .iter()
                .map(|(n, col, d)| {
                    let t: u64 = d.click_ctx.iter().sum();
                    (n.clone(), *col, d.click_ctx.iter().map(|&x| if t > 0 { x as f64 * 100.0 / t as f64 } else { 0.0 }).collect())
                })
                .collect();
            grouped_bars(ui, "cmp_ctx", &CTX_LABELS, &groups, 230.0, "%");
        });
        card(&mut c[1], "Over the session", "Flicks past the target per 5 minutes.", |ui| {
            let series: Vec<Series> = named
                .iter()
                .map(|(n, col, d)| Series::new(n.clone(), *col, d.over_by_block.iter().enumerate().filter(|(_, v)| v.is_finite()).map(|(i, v)| [(i as f64 + 0.5) * 5.0, *v as f64]).collect()).points())
                .collect();
            lines(ui, "cmp_blocks", series, LineOpts {
                height: 230.0, x_fmt: Box::new(|x| format!("{x:.0} min")), y_unit: "%", vlines: vec![], y_min: Some(0.0), y_max: None, legend: false, x_whole: false, hide_y: false,
            });
        });
    });
    ui.add_space(10.0);
    card(ui, "Crosshair wobble at each sensitivity", "Each line is one session's hand wobble. Sensitivity is shown as cm for a full 360° turn, so sessions from different games line up. Where a line crosses 50%, the wobble is half a head at 30 m.", |ui| {
        let series: Vec<Series> = named
            .iter()
            .map(|(n, col, d)| {
                let pts = (0..=28).map(|i| {
                    let cm = 10.0 + 2.5 * i as f64;
                    let mm_per_deg = cm * 10.0 / 360.0;
                    [cm, d.shake_mm / mm_per_deg / HEAD_30M_DEG * 100.0]
                });
                Series::new(n.clone(), *col, pts.collect())
            })
            .collect();
        let marks: Vec<(f64, egui::Color32)> = named.iter().map(|(_, c, d)| (d.cm360, *c)).collect();
        lines(ui, "cmp_trade", series, LineOpts {
            height: 220.0, x_fmt: Box::new(|x| format!("{x:.0} cm/360°")), y_unit: "%", vlines: marks, y_min: Some(0.0), y_max: None, legend: false, x_whole: false, hide_y: false,
        });
    });
}

// ---------------------------------------------------------------- trends

fn trends(st: &mut Studio, ui: &mut Ui) {
    ui.horizontal(|ui| {
        ui.label(h1("Trends"));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| game_filter_box(st, ui, "tr_game"));
    });
    ui.label(small("Each point is one session, oldest on the left. Dashed lines mark a change of sensitivity or game."));
    ui.add_space(8.0);
    let mut ds: Vec<(String, SessionData)> = st.sessions.iter().filter(|e| in_filter(st, e)).filter_map(|e| e.meta.data.clone().map(|d| (e.label(), d))).filter(|(_, d)| d.flicks_judged > 0).collect();
    ds.reverse();
    let mut accs: Vec<Option<f64>> = st.sessions.iter().filter(|e| in_filter(st, e)).filter(|e| e.meta.data.as_ref().map(|d| d.flicks_judged > 0).unwrap_or(false)).map(|e| e.meta.accuracy).collect();
    accs.reverse();
    if ds.len() < 2 {
        card(ui, "", "", |ui| ui.label("Trends show up after two sessions."));
        return;
    }
    let names: Vec<String> = ds.iter().map(|(n, _)| n.clone()).collect();
    let mut changes = Vec::new();
    for i in 1..ds.len() {
        if (ds[i].1.sens - ds[i - 1].1.sens).abs() > 1e-6 || game_id_of(&ds[i].1) != game_id_of(&ds[i - 1].1) {
            changes.push((i as f64 - 0.5, S4));
        }
    }
    let xf = move |x: f64| -> String {
        let i = x.round();
        if (x - i).abs() < 1e-6 && i >= 0.0 && (i as usize) < names.len() {
            names[i as usize].chars().take(10).collect()
        } else {
            String::new()
        }
    };
    let series = |f: &dyn Fn(&SessionData) -> f64| -> Vec<[f64; 2]> { ds.iter().enumerate().map(|(i, (_, d))| [i as f64, f(d)]).collect() };
    ui.columns(2, |c| {
        card(&mut c[0], "Flicks", "Past the target vs stopped short", |ui| {
            lines(ui, "tr_fl", vec![Series::new("past", S2, series(&|d| d.over_pct)).points(), Series::new("short", S1, series(&|d| d.under_pct)).points(), Series::new("close", S3, series(&|d| d.clean_pct)).points()], LineOpts {
                height: 210.0, x_fmt: Box::new(xf.clone()), y_unit: "%", vlines: changes.clone(), y_min: Some(0.0), y_max: None, legend: true, x_whole: true, hide_y: false,
            });
        });
        card(&mut c[1], "Hand wobble", "Millimetres of hand movement in slow aim (lower is steadier)", |ui| {
            lines(ui, "tr_sh", vec![Series::new("wobble", S7, series(&|d| d.shake_mm).into_iter().filter(|p| p[1] > 0.0).collect()).points().fill()], LineOpts {
                height: 210.0, x_fmt: Box::new(xf.clone()), y_unit: " mm", vlines: changes.clone(), y_min: Some(0.0), y_max: None, legend: false, x_whole: true, hide_y: false,
            });
        });
    });
    ui.add_space(10.0);
    ui.columns(2, |c| {
        card(&mut c[0], "Shot timing", "Fired while still moving, and estimated misses", |ui| {
            lines(ui, "tr_sh2", vec![Series::new("fired moving", S4, series(&|d| d.moving_shot_pct)).points(), Series::new("est. misses", CRIT, series(&|d| d.probable_miss_pct)).points()], LineOpts {
                height: 210.0, x_fmt: Box::new(xf.clone()), y_unit: "%", vlines: changes.clone(), y_min: Some(0.0), y_max: None, legend: true, x_whole: true, hide_y: false,
            });
        });
        card(&mut c[1], "Settle time", "Typical time to stop after a flick", |ui| {
            lines(ui, "tr_set", vec![Series::new("settle", S3, series(&|d| d.median_settle_ms)).points()], LineOpts {
                height: 210.0, x_fmt: Box::new(xf.clone()), y_unit: " ms", vlines: changes.clone(), y_min: Some(0.0), y_max: None, legend: false, x_whole: true, hide_y: false,
            });
        });
    });
    ui.add_space(10.0);
    accuracy_card(ui, &ds, &accs, &xf, &changes);

    // one session often has too few flicks to split: add up the ones that
    // share the newest session's game and sensitivity
    let newest = &ds[ds.len() - 1].1;
    let same: Vec<&SessionData> = ds.iter().map(|(_, d)| d).filter(|d| game_id_of(d) == game_id_of(newest) && (d.cm360 / newest.cm360 - 1.0).abs() < 0.01).collect();
    let groups = store::pool_groups(same.iter().copied());
    if same.len() >= 2 && groups.iter().any(|g| g.n >= store::GROUP_MIN) {
        ui.add_space(10.0);
        breakdown(ui, "pooled", &format!("{} sessions of {} at sensitivity {} added together.", same.len(), game_of(newest), sens_text(newest.sens)), &groups);
    }
}

/// Pearson correlation of two equal-length lists.
fn correlation(a: &[f64], b: &[f64]) -> Option<f64> {
    let n = a.len().min(b.len());
    if n < 4 {
        return None;
    }
    let (ma, mb) = (a[..n].iter().sum::<f64>() / n as f64, b[..n].iter().sum::<f64>() / n as f64);
    let (mut sab, mut saa, mut sbb) = (0.0, 0.0, 0.0);
    for i in 0..n {
        let (x, y) = (a[i] - ma, b[i] - mb);
        sab += x * y;
        saa += x * x;
        sbb += y * y;
    }
    if saa <= 1e-12 || sbb <= 1e-12 {
        None
    } else {
        Some(sab / (saa * sbb).sqrt())
    }
}

/// In-game accuracy next to Aim Lens's numbers, and which of them moves
/// with it the most in this player's sessions.
fn accuracy_card(ui: &mut Ui, ds: &[(String, SessionData)], accs: &[Option<f64>], xf: &(impl Fn(f64) -> String + Clone + 'static), changes: &[(f64, egui::Color32)]) {
    let with: Vec<(usize, f64)> = accs.iter().enumerate().filter_map(|(i, a)| a.map(|v| (i, v))).collect();
    card(ui, "In-game accuracy and Aim Lens", "Accuracy you typed in from the game, next to Aim Lens's estimate of shots that hit (100% minus estimated misses). The game counts every bullet of a spray, so its number is usually much lower; what matters is whether the two move together. Add accuracy to a session with its Edit button.", |ui| {
        if with.is_empty() {
            ui.label(small("No session has an in-game accuracy yet. On the Sessions page, click Edit on a session and fill in In-game accuracy."));
            return;
        }
        let game_pts: Vec<[f64; 2]> = with.iter().map(|&(i, v)| [i as f64, v]).collect();
        let est_pts: Vec<[f64; 2]> = ds.iter().enumerate().map(|(i, (_, d))| [i as f64, 100.0 - if d.rounds > 0 { d.round_miss_pct } else { d.probable_miss_pct }]).collect();
        lines(ui, "tr_acc", vec![Series::new("in-game accuracy", GOOD, game_pts).points(), Series::new("Aim Lens est. hits", S1, est_pts).points()], LineOpts {
            height: 210.0, x_fmt: Box::new(xf.clone()), y_unit: "%", vlines: changes.to_vec(), y_min: Some(0.0), y_max: Some(100.0), legend: true, x_whole: true, hide_y: false,
        });
        // which Aim Lens number moves with the game's accuracy?
        let acc: Vec<f64> = with.iter().map(|&(_, v)| v).collect();
        let pick = |f: &dyn Fn(&SessionData) -> f64| -> Vec<f64> { with.iter().map(|&(i, _)| f(&ds[i].1)).collect() };
        // a wobble of 0 means there was no slow aim to measure
        let with_wobble = |f: &dyn Fn(&SessionData) -> f64| -> Option<f64> {
            let (a, b): (Vec<f64>, Vec<f64>) = with.iter().filter(|&&(i, _)| ds[i].1.shake_mm > 0.0).map(|&(i, v)| (v, f(&ds[i].1))).unzip();
            correlation(&a, &b)
        };
        let cands: Vec<(&str, Option<f64>)> = vec![
            ("flicks past the target", correlation(&acc, &pick(&|d| d.over_pct))),
            ("flicks stopped short", correlation(&acc, &pick(&|d| d.under_pct))),
            ("hand wobble", with_wobble(&|d| d.shake_mm)),
            ("crosshair wobble", with_wobble(&|d| d.shake_head_pct)),
            ("shots fired while moving", correlation(&acc, &pick(&|d| d.moving_shot_pct))),
            ("rounds fired while flicking", correlation(&acc, &pick(&|d| d.rounds_moving_pct))),
            ("settle time", correlation(&acc, &pick(&|d| d.median_settle_ms))),
            ("cm per 360° (more cm = slower sensitivity)", correlation(&acc, &pick(&|d| d.cm360))),
        ];
        let mut ok: Vec<(&str, f64)> = cands.into_iter().filter_map(|(n, r)| r.map(|r| (n, r))).collect();
        if ok.is_empty() {
            ui.label(small(format!("With {} session(s) that have an accuracy, it's too early to see what moves with it. Aim Lens starts comparing at 4.", with.len())));
            return;
        }
        ok.sort_by(|a, b| b.1.abs().total_cmp(&a.1.abs()));
        let strength = |r: f64| if r.abs() >= 0.7 { "strongly" } else if r.abs() >= 0.4 { "clearly" } else { "only weakly" };
        let (n, r) = ok[0];
        let dir = if r < 0.0 { "your accuracy was lower" } else { "your accuracy was higher" };
        ui.label(format!("Across {} sessions, when {} was higher, {} ({}, r = {:.2}).", acc.len(), n, dir, strength(r), r));
        ui.add_space(4.0);
        let rest: Vec<String> = ok.iter().skip(1).take(3).map(|(n, r)| format!("{n} r = {r:.2}")).collect();
        if !rest.is_empty() {
            ui.label(small(format!("Next: {}. With few sessions this is a hint, not proof; it firms up as you add more.", rest.join(" · "))));
        }
    });
}

// ---------------------------------------------------------------- aim tests

fn aimtests(st: &mut Studio, ui: &mut Ui) {
    ui.horizontal(|ui| {
        ui.label(h1("Aim tests"));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui.add(egui::Button::new(RichText::new("Run aim test").color(INK)).fill(hex(0x1f3f66))).clicked() {
                st.send(CMD_AIMTEST);
            }
            if ui.button("Guided calibration ->").on_hover_text("Open the 5-stage adaptive sensitivity finder").clicked() {
                st.tab = Tab::Calibrate;
            }
        });
    });
    ui.label(small(format!("Real hits and misses. Three blind rounds: your {} sensitivity, 15% lower and 15% higher. Play it outside the game, on a few different days. The main game is set under Settings.", st.cfg.main_game().name)));
    ui.add_space(8.0);
    let rows = &st.aimtest_history;
    if rows.is_empty() {
        card(ui, "", "", |ui| ui.label("No aim test yet."));
        return;
    }
    // columns: date, best sens, score low, score mine, score high, [detail x3]
    let groups: Vec<(String, egui::Color32, Vec<f64>)> = rows
        .iter()
        .rev()
        .take(6)
        .enumerate()
        .map(|(i, r)| (r.first().cloned().unwrap_or_default(), SERIES[i % SERIES.len()], (2..5).map(|k| r.get(k).and_then(|v| v.parse().ok()).unwrap_or(0.0)).collect()))
        .collect();
    card(ui, "Score per setting", "Hits per second, counting misses as lost shots (higher is better)", |ui| {
        ui.horizontal_wrapped(|ui| {
            for (n, c, _) in &groups {
                legend_chip(ui, n, *c);
                ui.add_space(8.0);
            }
        });
        grouped_bars(ui, "at", &["15% lower", "yours", "15% higher"], &groups, 240.0, "");
    });
    ui.add_space(10.0);
    card(ui, "All tests", "", |ui| {
        egui::Grid::new("atg").striped(true).spacing(vec2(22.0, 6.0)).show(ui, |ui| {
            for h in ["Date", "Game", "Best sensitivity", "15% lower", "Yours", "15% higher", "Accuracy (lower / yours / higher)"] {
                ui.label(RichText::new(h).color(INK2).size(12.5));
            }
            ui.end_row();
            for r in rows.iter().rev() {
                ui.label(r.first().cloned().unwrap_or_default());
                ui.label(r.get(8).cloned().filter(|g| !g.is_empty()).unwrap_or_else(|| "Call of Duty".into()));
                for k in 1..5 {
                    ui.label(r.get(k).cloned().unwrap_or_default());
                }
                let acc: Vec<String> = (5..8)
                    .filter_map(|k| r.get(k))
                    .map(|d| {
                        let p: Vec<f64> = d.split(':').filter_map(|x| x.parse().ok()).collect();
                        if p.len() >= 3 && p[1] + p[2] > 0.0 {
                            format!("{:.0}%", p[1] * 100.0 / (p[1] + p[2]))
                        } else {
                            "—".into()
                        }
                    })
                    .collect();
                ui.label(if acc.is_empty() { "—".to_string() } else { acc.join(" / ") });
                ui.end_row();
            }
        });
    });
}

// ---------------------------------------------------------------- calibrate

fn apply_calibration(st: &mut Studio, run: &CalibrationRun) {
    let idx = st
        .cfg
        .games
        .iter()
        .position(|g| g.id == run.game_id)
        .or_else(|| st.cfg.games.iter().position(|g| g.name.eq_ignore_ascii_case(&run.game_name)));
    let Some(i) = idx else {
        st.toast(&format!("Could not find {} in your games list.", run.game_name));
        return;
    };
    let name = st.cfg.games[i].name.clone();
    let sens = run.sens_at(st.cfg.dpi, st.cfg.games[i].sens);
    if run.ads {
        st.cfg.games[i].ads = sens;
    } else {
        st.cfg.games[i].sens = sens;
    }
    st.cfg.save(&st.base);
    st.cfg_dirty_at = None;
    calibrate::mark_applied(&st.base, &run.id);
    st.calibrations = calibrate::load_history(&st.base);
    store::log(
        &st.base,
        "window",
        &format!("applied calibrated {} {} ({:.1} cm/360°) to {}", run.what(), run.fmt(sens), run.recommended_cm360, name),
    );
    st.toast(&format!("Aim Lens now uses {} {} for {}. Set the same value in the game too.", run.what(), run.fmt(sens), name));
}

/// The average of several days, which is worth more than any single run.
fn consensus_card(st: &mut Studio, ui: &mut Ui, run: &CalibrationRun, c: &calibrate::Consensus) {
    let Some(i) = st.cfg.games.iter().position(|g| g.id == run.game_id) else { return };
    let g = &st.cfg.games[i];
    let (name, yaw) = (g.name.clone(), g.yaw);
    let (now_sens, sens) = if run.ads {
        (g.ads, calibrate::round_ads(cm_per_360(st.cfg.dpi, g.sens * run.ads_factor, yaw) / c.cm360))
    } else {
        (g.sens, calibrate::round_sens(cm_per_360(st.cfg.dpi, 1.0, yaw) / c.cm360))
    };
    let mut apply = false;
    card(ui, &format!("{} days together: {} {}", c.days, name, run.what()), "One value per day, from the last 5 days with a run. This is more reliable than any single run.", |ui| {
        ui.columns(3, |k| {
            kpi(&mut k[0], "Average", &run.fmt(sens), &format!("{:.1} cm for a full turn, at {:.0} DPI", c.cm360, st.cfg.dpi), None);
            kpi(&mut k[1], "Lowest to highest day", &format!("{:.1} to {:.1} cm", c.lo, c.hi), "for a full turn", None);
            let (word, note, col) = if c.solid() {
                ("Yes", "good enough to switch to", GOOD)
            } else if c.days < 3 {
                ("Not yet", "run it on one more day", WARN)
            } else {
                ("No", "too far apart: run it again on another day", WARN)
            };
            kpi(&mut k[2], "Do the days agree?", word, note, Some(col));
        });
        if c.solid() {
            ui.add_space(6.0);
            if (now_sens - sens).abs() < 1e-3 {
                pill(ui, "Aim Lens uses this average", GOOD);
            } else if ui.button(format!("Apply {} to {}", run.fmt(sens), name)).on_hover_text("Changes Aim Lens's settings only. Set the same value in the game yourself.").clicked() {
                apply = true;
            }
        }
    });
    if apply {
        if run.ads {
            st.cfg.games[i].ads = sens;
        } else {
            st.cfg.games[i].sens = sens;
        }
        st.cfg.save(&st.base);
        st.cfg_dirty_at = None;
        store::log(&st.base, "window", &format!("applied the average of {} calibration days, {} {} ({:.1} cm/360°), to {}", c.days, run.what(), run.fmt(sens), c.cm360, name));
        st.toast(&format!("Aim Lens now uses {} {} for {}. Set the same value in the game too.", run.what(), run.fmt(sens), name));
    }
}

fn open_calibration_report(st: &Studio, run: &CalibrationRun) {
    let dir = st.base.join("reports");
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join(format!("calibrate-{}.html", run.id));
    if !path.exists() {
        let _ = std::fs::write(&path, report::calibration_html(run));
    }
    open_path(&path);
}

fn calibrate_page(st: &mut Studio, ui: &mut Ui) {
    let main_game = st.cfg.main_game().clone();
    let busy = st
        .status
        .as_ref()
        .map(|s| matches!(s.state.as_str(), "recording" | "aimtest" | "calibrate" | "check"))
        .unwrap_or(false)
        && st.recorder_alive();

    ui.horizontal(|ui| {
        ui.label(h1("Sensitivity calibration"));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui
                .add_enabled(!busy, egui::Button::new(RichText::new("Start calibration").color(INK)).fill(hex(0x165a2d)))
                .on_hover_text("Runs 5 blind narrowing stages outside the game to find your best sensitivity")
                .clicked()
            {
                st.send(CMD_CALIBRATE);
            }
            // only Call of Duty's zoom is known well enough
            if main_game.id == "cod"
                && ui
                    .add_enabled(!busy, egui::Button::new("Calibrate aiming down sights"))
                    .on_hover_text("The same test with the right mouse button held and the view zoomed in. It finds your ADS Sensitivity Multiplier.")
                    .clicked()
            {
                st.send(CMD_CALIBRATE_ADS);
            }
        });
    });
    if main_game.id == "cod" {
        ui.label(small(format!(
            "Aiming down sights has its own test, for the ADS Sensitivity Multiplier (now {:.2}). Do it once your normal sensitivity is settled. It fits the game's default options: ADS Sensitivity Type \"Relative\" and Monitor Distance Coefficient 1.33.",
            main_game.ads
        )));
    }
    ui.label(small(format!(
        "Guided {}–stage blind finder for {} (current: {} · {:.1} cm/360° at {:.0} DPI). Starts ±35% around your sensitivity and narrows to ±5% automatically using accuracy, speed and flick control. Change the main game under Settings.",
        STAGES,
        main_game.name,
        format_sens(main_game.sens),
        main_game.cm360(st.cfg.dpi),
        st.cfg.dpi
    )));
    ui.add_space(10.0);

    if st.calibrations.is_empty() {
        card(ui, "Find your best sensitivity in ~2 minutes", "", |ui| {
            ui.label("How it works:");
            ui.add_space(4.0);
            ui.label(format!("1. {} stages, 2 short blind rounds of {} targets per stage (lower vs higher in random order).", STAGES, CAL_TARGETS_PER_ROUND));
            ui.label("2. Aim Lens scores each round objectively from hit rate, time per target and overshoot/undershoot control.");
            ui.label("3. After each stage the bracket narrows around the better setting (±35% -> ±24% -> ±16% -> ±10% -> ±5%).");
            ui.label("4. When finished, review the convergence chart and copy the recommended sensitivity to Aim Lens in one click. Set it in the game too.");
            ui.label("5. Run it on 3 different days: one run can be 10 to 15% off by luck.");
            ui.add_space(10.0);
            if ui.add_enabled(!busy, egui::Button::new(RichText::new("Start calibration").color(INK)).fill(hex(0x165a2d))).clicked() {
                st.send(CMD_CALIBRATE);
            }
        });
        return;
    }

    // Resolve selected run (defaulting to the most recent run).
    let selected_id = st
        .selected_cal
        .clone()
        .filter(|id| st.calibrations.iter().any(|r| &r.id == id))
        .unwrap_or_else(|| st.calibrations.last().unwrap().id.clone());
    let run = st.calibrations.iter().find(|r| r.id == selected_id).cloned().unwrap();

    // Check whether the game's current sensitivity already matches this recommendation.
    let current_game_sens = st
        .cfg
        .game(&run.game_id)
        .or_else(|| st.cfg.games.iter().find(|g| g.name.eq_ignore_ascii_case(&run.game_name)))
        .map(|g| (if run.ads { g.ads } else { g.sens }, run.sens_at(st.cfg.dpi, g.sens)));
    let apply_value = current_game_sens.map_or(run.recommended_sens, |s| s.1);
    let already_matches = current_game_sens.is_some_and(|(is, want)| (is - want).abs() < 1e-3);

    // Top bar for the selected run: selector + Full report + Apply button.
    let mut apply_run: Option<CalibrationRun> = None;
    let mut delete_id: Option<String> = None;
    ui.horizontal(|ui| {
        if st.calibrations.len() > 1 {
            ui.label(small("Run:"));
            let cur_label = format!("{} · {} {} -> {}", run.date, run.game_name, run.what(), run.fmt(run.recommended_sens));
            egui::ComboBox::from_id_salt("cal-select").selected_text(cur_label).width(380.0).show_ui(ui, |ui| {
                for r in st.calibrations.iter().rev() {
                    let lbl = format!("{} · {} {} ({} -> {})", r.date, r.game_name, r.what(), r.fmt(r.start_sens), r.fmt(r.recommended_sens));
                    if ui.selectable_label(r.id == selected_id, lbl).clicked() {
                        st.selected_cal = Some(r.id.clone());
                    }
                }
            });
        } else {
            ui.label(small(format!("{} · {} · {:.0} DPI", run.date, run.game_name, run.dpi)));
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if already_matches {
                pill(ui, &format!("Applied to {}", run.game_name), GOOD);
            } else if ui
                .add(egui::Button::new(RichText::new(format!("Apply {} to {}", run.fmt(apply_value), run.game_name)).color(INK)).fill(hex(0x1f3f66)))
                .on_hover_text("Changes Aim Lens's settings only. Set the same value in the game yourself.")
                .clicked()
            {
                apply_run = Some(run.clone());
            }
            if ui.button("Full report").on_hover_text("Opens the printable HTML report in your browser").clicked() {
                open_calibration_report(st, &run);
            }
        });
    });
    ui.add_space(8.0);

    if (run.dpi - st.cfg.dpi).abs() > 0.5 {
        ui.label(small(format!("This run was done at {:.0} DPI. Your DPI is {:.0} now, so the value to apply is converted to keep the same feel.", run.dpi, st.cfg.dpi)));
        ui.add_space(8.0);
    }
    if let Some(c) = calibrate::consensus(&st.calibrations, &run.game_id, run.ads) {
        consensus_card(st, ui, &run, &c);
        ui.add_space(10.0);
    }

    // 4 KPI tiles
    let pct = if run.start_sens > 0.0 {
        (run.recommended_sens - run.start_sens) / run.start_sens * 100.0
    } else {
        0.0
    };
    let delta_note = if pct.abs() < 0.5 {
        format!("matches starting {}", run.fmt(run.start_sens))
    } else {
        format!("{:+.0}% vs starting {}", pct, run.fmt(run.start_sens))
    };
    let conf_col = match run.confidence {
        Confidence::High => GOOD,
        Confidence::Medium => WARN,
        Confidence::Low => CRIT,
    };
    let (final_acc, final_ms) = run
        .stages
        .last()
        .map(|s| ((s.low.accuracy_pct + s.high.accuracy_pct) / 2.0, (s.low.avg_ms + s.high.avg_ms) / 2.0))
        .unwrap_or((0.0, 0.0));

    ui.columns(4, |cols| {
        kpi(&mut cols[0], &format!("Recommended {}", run.what()), &run.fmt(run.recommended_sens), &delta_note, Some(S1));
        kpi(&mut cols[1], "Turn distance", &format!("{:.1} cm", run.recommended_cm360), &format!("per 360°{} (was {:.1} cm)", if run.ads { " in ADS" } else { "" }, run.start_cm360), None);
        kpi(&mut cols[2], "Confidence", run.confidence.label(), "High needs 3 runs that agree", Some(conf_col));
        kpi(&mut cols[3], "Final stage accuracy", &format!("{:.0}%", final_acc), &format!("avg {:.0} ms per target", final_ms), None);
    });
    ui.add_space(10.0);

    finding(ui, run.confidence.level_str(), "Calibration result", &run.verdict);
    ui.add_space(10.0);

    // Convergence chart
    if !run.stages.is_empty() {
        card(ui, &format!("How the {} narrowed", run.what()), "Solid blue = running center after each stage; dashed lines = lower and higher setting tested in each stage", |ui| {
            let mut center_pts = vec![[0.0, run.start_sens]];
            let mut hi_pts = Vec::new();
            let mut lo_pts = Vec::new();
            for s in &run.stages {
                let x = s.stage as f64;
                center_pts.push([x, s.next_center_sens]);
                hi_pts.push([x, s.high.sens]);
                lo_pts.push([x, s.low.sens]);
            }
            let n_stages = run.stages.len();
            lines(
                ui,
                "cal-conv",
                vec![
                    Series::new("Center", S1, center_pts).points(),
                    Series::new("Higher tested", WARN, hi_pts).dashed().points(),
                    Series::new("Lower tested", GOOD, lo_pts).dashed().points(),
                ],
                LineOpts {
                    height: 230.0,
                    x_fmt: Box::new(move |x| {
                        let i = x.round() as i64;
                        if (x - i as f64).abs() > 1e-6 || i < 0 || i as usize > n_stages {
                            String::new()
                        } else if i == 0 {
                            "Start".into()
                        } else {
                            format!("Stage {i}")
                        }
                    }),
                    y_unit: "",
                    vlines: Vec::new(),
                    y_min: None,
                    y_max: None,
                    legend: true,
                    x_whole: true,
                    hide_y: false,
                },
            );
        });
        ui.add_space(10.0);

        // Stage-by-stage breakdown table
        card(ui, "Stage-by-stage breakdown", "Score combines accuracy, speed and flick control (overshoot/undershoot). Winning setting in green.", |ui| {
            egui::Grid::new("cal-stages").striped(true).spacing(vec2(18.0, 6.0)).show(ui, |ui| {
                for h in ["Stage", "Spread", "Lower tested", "Higher tested", "Winner", "New center"] {
                    ui.label(RichText::new(h).color(INK2).size(12.5));
                }
                ui.end_row();
                for s in &run.stages {
                    ui.label(format!("Stage {}", s.stage));
                    ui.label(format!("±{:.0}%", s.spread_pct));
                    let lo_txt = format!(
                        "{}  ·  {:.0}%  ·  {:.0} ms  ·  {:.0}% past  ·  score {:.2}",
                        run.fmt(s.low.sens),
                        s.low.accuracy_pct,
                        s.low.avg_ms,
                        s.low.over_pct,
                        s.low.score
                    );
                    let hi_txt = format!(
                        "{}  ·  {:.0}%  ·  {:.0} ms  ·  {:.0}% past  ·  score {:.2}",
                        run.fmt(s.high.sens),
                        s.high.accuracy_pct,
                        s.high.avg_ms,
                        s.high.over_pct,
                        s.high.score
                    );
                    ui.label(RichText::new(lo_txt).color(if s.winner == StageWinner::Low { GOOD } else { INK }));
                    ui.label(RichText::new(hi_txt).color(if s.winner == StageWinner::High { GOOD } else { INK }));
                    ui.label(s.winner.label());
                    ui.label(RichText::new(run.fmt(s.next_center_sens)).font(bold(13.5)).color(S1));
                    ui.end_row();
                }
            });
        });
        ui.add_space(10.0);
    }

    // History table
    card(ui, "Calibration history", "All completed runs. Click View to inspect a run or Apply to copy its value into Settings.", |ui| {
        egui::Grid::new("cal-hist").striped(true).spacing(vec2(18.0, 6.0)).show(ui, |ui| {
            for h in ["Date", "Game", "For", "Started", "Recommended", "Turn distance", "Confidence", "Status", ""] {
                ui.label(RichText::new(h).color(INK2).size(12.5));
            }
            ui.end_row();
            for r in st.calibrations.iter().rev() {
                let is_sel = r.id == selected_id;
                ui.label(RichText::new(&r.date).color(if is_sel { S1 } else { INK }));
                ui.label(&r.game_name);
                ui.label(if r.ads { "ADS multiplier" } else { "Sensitivity" });
                ui.label(r.fmt(r.start_sens));
                ui.label(RichText::new(r.fmt(r.recommended_sens)).font(bold(13.5)));
                ui.label(format!("{:.1} cm/360°", r.recommended_cm360));
                let cc = match r.confidence {
                    Confidence::High => GOOD,
                    Confidence::Medium => WARN,
                    Confidence::Low => CRIT,
                };
                ui.label(RichText::new(r.confidence.label()).color(cc));
                ui.label(if r.applied { RichText::new("Applied").color(GOOD) } else { RichText::new("—").color(MUTED) });
                ui.horizontal(|ui| {
                    if ui.small_button(if is_sel { "Viewing" } else { "View" }).clicked() {
                        st.selected_cal = Some(r.id.clone());
                    }
                    if ui.small_button("Apply").clicked() {
                        apply_run = Some(r.clone());
                    }
                    if ui.small_button("Delete").clicked() {
                        delete_id = Some(r.id.clone());
                    }
                });
                ui.end_row();
            }
        });
    });

    if let Some(r) = apply_run {
        apply_calibration(st, &r);
    }
    if let Some(id) = delete_id {
        calibrate::delete_run(&st.base, &id);
        st.calibrations = calibrate::load_history(&st.base);
        if st.selected_cal.as_deref() == Some(id.as_str()) {
            st.selected_cal = st.calibrations.last().map(|r| r.id.clone());
        }
        st.toast("Calibration removed.");
    }
}

// ---------------------------------------------------------------- mouse

fn mouse(st: &mut Studio, ui: &mut Ui) {
    ui.horizontal(|ui| {
        ui.label(h1("Mouse"));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui.add(egui::Button::new(RichText::new("Check mouse").color(INK)).fill(hex(0x1f3f66))).clicked() {
                st.send(CMD_CHECK);
            }
        });
    });
    ui.label(small("While a game is in front, Windows hands background programs the mouse in bundles of about 125 a second to keep the game smooth. Nothing is lost and the game gets every report, but a recording can't show your mouse's real rate. Check mouse measures it with Aim Lens in front, in about 4 seconds."));
    ui.add_space(8.0);
    match st.mouse_check.as_ref() {
        Some((hz, steady, date)) => {
            ui.columns(3, |c| {
                kpi(&mut c[0], "Reports per second", &format!("{:.0} Hz", hz), date, Some(if *hz < 400.0 { CRIT } else { GOOD }));
                kpi(&mut c[1], "On time", &format!("{:.0}%", steady), "share of reports at the normal gap", Some(if *steady >= 92.0 { GOOD } else { WARN }));
                let (verdict, note) = if *hz < 400.0 {
                    ("Too slow", "set 1000 Hz in your mouse software")
                } else if *steady < 85.0 {
                    ("Uneven", "try another USB port, keep a dongle close")
                } else {
                    ("Steady", "not a cause of judder")
                };
                kpi(&mut c[2], "Verdict", verdict, note, None);
            });
        }
        None => {
            card(ui, "", "", |ui| ui.label("No mouse check yet. Click Check mouse and move the mouse in big, fast circles until the bar fills."));
        }
    }
    if let Some(on) = st.pointer_precision {
        ui.add_space(8.0);
        ui.horizontal(|ui| pill(ui, if on { "Enhance pointer precision: on" } else { "Enhance pointer precision: off" }, if on { WARN } else { GOOD }));
        ui.label(small(if on {
            "Windows speeds the pointer up when you move fast. Most shooters ignore this, but a game that doesn't will feel uneven. Turn it off in Windows' mouse settings, under pointer options."
        } else {
            "Windows doesn't change your mouse speed."
        }));
    }
    let rows = &st.mousecheck_history;
    if !rows.is_empty() {
        ui.add_space(10.0);
        card(ui, "All checks", "", |ui| {
            egui::Grid::new("mc").striped(true).spacing(vec2(22.0, 6.0)).show(ui, |ui| {
                for h in ["Date", "Hz", "On time", "After a long gap", "Sensor jumps"] {
                    ui.label(RichText::new(h).color(INK2).size(12.5));
                }
                ui.end_row();
                for r in rows.iter().rev() {
                    ui.label(r.first().cloned().unwrap_or_default());
                    ui.label(r.get(1).cloned().unwrap_or_default());
                    ui.label(format!("{}%", r.get(2).cloned().unwrap_or_default()));
                    ui.label(format!("{}%", r.get(3).cloned().unwrap_or_default()));
                    ui.label(r.get(4).cloned().unwrap_or_default());
                    ui.end_row();
                }
            });
        });
    }
}

// ---------------------------------------------------------------- settings

fn settings(st: &mut Studio, ui: &mut Ui) {
    ui.label(h1("Settings"));
    ui.label(small("Saved by themselves. Each recording uses the settings of the game it was played in, so use the same values as in each game."));
    ui.add_space(8.0);
    let mut changed = false;
    ui.columns(2, |c| {
        card(&mut c[0], "Mouse", "", |ui| {
            ui.spacing_mut().slider_width = 260.0;
            egui::Grid::new("set").num_columns(2).spacing(vec2(16.0, 14.0)).show(ui, |ui| {
                ui.label("Mouse DPI");
                ui.vertical(|ui| {
                    changed |= ui.add(egui::Slider::new(&mut st.cfg.dpi, 100.0..=6400.0).logarithmic(true).step_by(50.0).fixed_decimals(0)).changed();
                    ui.horizontal(|ui| {
                        for v in [400.0, 800.0, 1200.0, 1600.0, 3200.0] {
                            if ui.selectable_label((st.cfg.dpi - v).abs() < 0.5, format!("{v:.0}")).clicked() {
                                st.cfg.dpi = v;
                                changed = true;
                            }
                        }
                    });
                });
                ui.end_row();
                ui.label("Main game");
                ui.vertical(|ui| {
                    let cur = st.cfg.main_game().name.clone();
                    let list: Vec<(String, String)> = st.cfg.games.iter().map(|g| (g.id.clone(), g.name.clone())).collect();
                    egui::ComboBox::from_id_salt("main_game").selected_text(cur).width(240.0).show_ui(ui, |ui| {
                        for (id, n) in list {
                            if ui.selectable_label(st.cfg.main == id, n).clicked() {
                                st.cfg.main = id;
                                changed = true;
                            }
                        }
                    });
                    ui.label(small("Used by the aim test, and when you press Record with no known game in front."));
                });
                ui.end_row();
            });
        });
        card(&mut c[1], "Recording", "", |ui| {
            changed |= switch(ui, &mut st.cfg.auto, "Record automatically whenever a game below is in front");
            ui.add_space(4.0);
            let mut sw = st.start_with_windows;
            if switch(ui, &mut sw, "Start Aim Lens with Windows (in the tray, nothing opens)") {
                if set_start_with_windows(&st.base, sw) {
                    st.start_with_windows = sw;
                    store::log(&st.base, "window", if sw { "start with Windows turned on" } else { "start with Windows turned off" });
                } else {
                    st.toast("Couldn't change the startup setting on this system.");
                }
            }
            ui.add_space(6.0);
            ui.label(small("A game is recognised by its program name or window title. Browsers, Discord and File Explorer are ignored, so a video or a store page about a game doesn't start a recording."));
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui.button("Open the Aim Lens folder").clicked() {
                    open_path(&st.base);
                }
                ui.label(small(format!("{}", st.base.display())));
            });
        });
    });
    ui.add_space(10.0);
    recent_windows(st, ui, &mut changed);
    ui.add_space(10.0);

    let dpi = st.cfg.dpi;
    let mut delete: Option<String> = None;
    card(ui, "Games", "Switch on the games you play. Open one to set its sensitivity. Sensitivity scales differ between games; Aim Lens converts each one to degrees.", |ui| {
        ui.spacing_mut().slider_width = 300.0;
        let n = st.cfg.games.len();
        for i in 0..n {
            let open = st.open_game.as_deref() == Some(st.cfg.games[i].id.as_str());
            let is_main = st.cfg.main == st.cfg.games[i].id;
            egui::Frame::new().fill(if open { hex(0x1b2030) } else { egui::Color32::TRANSPARENT }).corner_radius(CornerRadius::same(8)).inner_margin(Margin::symmetric(10, 6)).show(ui, |ui| {
                let g = &mut st.cfg.games[i];
                ui.horizontal(|ui| {
                    let name = g.name.clone();
                    changed |= switch(ui, &mut g.enabled, &name);
                    if is_main {
                        pill(ui, "main game", S1);
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button(if open { "Close" } else { "Set up" }).clicked() {
                            st.open_game = if open { None } else { Some(g.id.clone()) };
                        }
                        ui.label(small(format!("sens {}  ·  {:.1} cm / 360°  ·  {}", (g.sens * 1000.0).round() / 1000.0, g.cm360(dpi), if g.rpm > 0.0 { format!("{:.0} rounds/min", g.rpm) } else { "one round per click".into() })));
                    });
                });
                if !open {
                    return;
                }
                ui.add_space(6.0);
                let b = g.builtin();
                egui::Grid::new(("game", i)).num_columns(2).spacing(vec2(16.0, 12.0)).show(ui, |ui| {
                    if b.is_none() {
                        ui.label("Name");
                        changed |= ui.add(egui::TextEdit::singleline(&mut g.name).desired_width(260.0)).changed();
                        ui.end_row();
                    }
                    ui.label("Window title or program");
                    ui.vertical(|ui| {
                        changed |= ui.add(egui::TextEdit::singleline(&mut g.titles).hint_text("for example: Rainbow Six, or RainbowSix.exe").desired_width(300.0)).changed();
                        ui.label(small("Text from the window title, or the program's .exe name. Separate several with commas."));
                    });
                    ui.end_row();
                    let (lo, hi) = g.sens_range();
                    let (lo, hi) = (lo.min(g.sens).max(1e-4), hi.max(g.sens));
                    ui.label(b.map(|b| b.sens_label).unwrap_or("Sensitivity"));
                    changed |= ui.add(egui::Slider::new(&mut g.sens, lo..=hi).logarithmic(true).step_by(0.001).max_decimals(3)).changed();
                    ui.end_row();
                    if b.is_none() {
                        ui.label("cm for a full 360° turn");
                        ui.vertical(|ui| {
                            let mut cm = g.cm360(dpi);
                            if ui.add(egui::DragValue::new(&mut cm).range(1.0..=300.0).speed(0.1).max_decimals(1).suffix(" cm")).changed() {
                                g.yaw = games::yaw_from_cm(cm, dpi, g.sens);
                                changed = true;
                            }
                            ui.label(small("Measure it in the game: mark a spot on the desk, move the mouse until the view turns exactly once, and measure the distance. Aim Lens works out the game's scale from it."));
                        });
                        ui.end_row();
                    }
                    ui.label("Fire rate of your main weapon");
                    ui.vertical(|ui| {
                        changed |= ui.add(egui::Slider::new(&mut g.rpm, 0.0..=1500.0).step_by(5.0).fixed_decimals(0).suffix(" rounds/min")).changed();
                        ui.label(small("Holding the trigger counts as this many rounds a minute. 0 = one round per click, for semi-automatic weapons. Look it up for the gun you use most."));
                    });
                    ui.end_row();
                    ui.label("Right button aims down sights");
                    changed |= ui.checkbox(&mut g.right_ads, "").changed();
                    ui.end_row();
                    if g.right_ads {
                        ui.label(b.map(|b| b.ads_label).unwrap_or("ADS multiplier"));
                        changed |= ui.add(egui::Slider::new(&mut g.ads, 0.05..=2.0).step_by(0.01).fixed_decimals(2)).changed();
                        ui.end_row();
                    }
                    ui.label("Field of view");
                    changed |= ui.add(egui::Slider::new(&mut g.fov, 60.0..=130.0).step_by(1.0).fixed_decimals(0)).on_hover_text("Only used by the aim test, to draw the scene like the game").changed();
                    ui.end_row();
                });
                ui.add_space(6.0);
                let cm = g.cm360(dpi);
                ui.columns(4, |c4| {
                    kpi(&mut c4[0], "Full 360° turn", &format!("{:.1} cm", cm), "mouse travel", None);
                    kpi(&mut c4[1], "180° turn", &format!("{:.1} cm", cm / 2.0), "mouse travel", None);
                    kpi(&mut c4[2], "eDPI", &format!("{:.0}", dpi * g.sens), "DPI × sensitivity", None);
                    if g.right_ads {
                        kpi(&mut c4[3], "ADS 360° turn", &format!("{:.1} cm", cm / g.ads.max(0.05)), "before scope zoom effects", None);
                    } else {
                        kpi(&mut c4[3], "One count", &format!("{:.4}°", g.sens * g.yaw), "view turn per mouse count", None);
                    }
                });
                if let Some(b) = b {
                    if !b.note.is_empty() {
                        ui.label(small(b.note));
                    }
                } else if ui.add(egui::Button::new(RichText::new("Remove this game").color(CRIT))).clicked() {
                    delete = Some(g.id.clone());
                }
            });
            ui.add_space(2.0);
        }
        ui.add_space(6.0);
        if ui.button("Add another game").on_hover_text("For a game not in the list, such as Rainbow Six Siege, PUBG or Battlefield").clicked() {
            let id = st.cfg.add_custom();
            st.open_game = Some(id);
            changed = true;
        }
    });
    ui.add_space(10.0);
    match_feel(st, ui);
    if let Some(id) = delete {
        st.cfg.games.retain(|g| g.id != id);
        if st.cfg.main == id {
            st.cfg.main = "cod".into();
        }
        st.open_game = None;
        changed = true;
    }
    if changed {
        st.cfg_dirty_at = Some(now());
    }
}

/// The sensitivity in every other game that turns the view as far as the main
/// game does for the same mouse movement.
fn match_feel(st: &mut Studio, ui: &mut Ui) {
    let main = st.cfg.main_game().clone();
    let dpi = st.cfg.dpi;
    let cm = main.cm360(dpi);
    if !cm.is_finite() || cm <= 0.0 {
        return;
    }
    // name, sensitivity set now, matching sensitivity, is it in the game's range
    let rows: Vec<(String, f64, f64, bool)> = st
        .cfg
        .games
        .iter()
        .filter(|g| g.enabled && g.id != main.id && g.yaw > 0.0)
        .map(|g| {
            let s = calibrate::round_sens(cm_per_360(dpi, 1.0, g.yaw) / cm);
            let (lo, hi) = g.sens_range();
            (g.name.clone(), g.sens, s, s >= lo && s <= hi)
        })
        .collect();
    if rows.is_empty() {
        return;
    }
    card(ui, &format!("Same feel as {}", main.name), &format!("What to type in each game so a full turn takes the same {cm:.1} cm of mouse movement. Nothing is changed here."), |ui| {
        egui::Grid::new("feel").striped(true).spacing(vec2(26.0, 6.0)).show(ui, |ui| {
            for h in ["Game", "To match", "Set in Aim Lens now"] {
                ui.label(RichText::new(h).color(INK2).size(12.5));
            }
            ui.end_row();
            for (name, now_s, s, fits) in &rows {
                ui.label(name);
                if *fits {
                    ui.label(RichText::new(format_sens(*s)).strong());
                } else {
                    ui.label(RichText::new(format!("{} (outside the game's range)", format_sens(*s))).color(WARN));
                }
                ui.label(RichText::new(format_sens(*now_s)).color(INK2));
                ui.end_row();
            }
        });
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            if ui.button("Copy the list").clicked() {
                let text: Vec<String> = std::iter::once(format!("{}: {}", main.name, format_sens(main.sens))).chain(rows.iter().map(|r| format!("{}: {}", r.0, format_sens(r.2)))).collect();
                ui.ctx().copy_text(text.join("\n"));
            }
            ui.label(small("This is for normal aim. Aiming down sights and each game's field of view can still feel different."));
        });
    });
}

/// The windows the recorder saw in front lately, with whether each was
/// recognised, and a way to link one to a game.
fn recent_windows(st: &mut Studio, ui: &mut Ui, changed: &mut bool) {
    let recent = st.status.as_ref().map(|s| s.recent.clone()).unwrap_or_default();
    let open = st.show_recent;
    card(ui, "Windows seen in front", "Is your game running but Aim Lens says it's waiting? Bring the game to the front for a few seconds, come back here, and link its window to the game.", |ui| {
        if !open {
            if ui.button(format!("Show the last {} windows", recent.len())).clicked() {
                st.show_recent = true;
            }
            return;
        }
        if recent.is_empty() {
            ui.label(small("Nothing seen yet. Is the recorder running? It's the Aim Lens icon in the tray."));
            return;
        }
        let games: Vec<(String, String)> = st.cfg.games.iter().map(|g| (g.id.clone(), g.name.clone())).collect();
        egui::Grid::new("recent").striped(true).spacing(vec2(16.0, 6.0)).show(ui, |ui| {
            for h in ["Window title", "Program", "Aim Lens saw", ""] {
                ui.label(RichText::new(h).size(12.5).color(INK2));
            }
            ui.end_row();
            for (i, w) in recent.iter().enumerate() {
                ui.add_sized([380.0, 18.0], egui::Label::new(RichText::new(&w.title).color(INK)).truncate()).on_hover_text(&w.title);
                ui.label(RichText::new(if w.exe.is_empty() { &w.class } else { &w.exe }).color(INK2).size(12.5)).on_hover_text(format!("Window class: {}", w.class));
                if !w.game.is_empty() {
                    ui.label(RichText::new(&w.game).color(GOOD));
                } else if w.ignored {
                    ui.label(RichText::new("ignored (browser or app)").color(MUTED));
                } else {
                    ui.label(RichText::new("not a known game").color(WARN));
                }
                if w.game.is_empty() && !w.ignored {
                    egui::ComboBox::from_id_salt(("link", i)).selected_text("This is…").width(150.0).show_ui(ui, |ui| {
                        for (id, n) in &games {
                            if ui.selectable_label(false, n).clicked() {
                                if let Some(g) = st.cfg.games.iter_mut().find(|g| &g.id == id) {
                                    g.learn_window(if w.title.starts_with("(no title)") { "" } else { &w.title }, &w.exe);
                                    g.enabled = true;
                                    *changed = true;
                                    st.open_game = Some(id.clone());
                                    store::log(&st.base, "window", &format!("linked a window to {}", g.name));
                                }
                            }
                        }
                    });
                } else {
                    ui.label("");
                }
                ui.end_row();
            }
        });
        ui.label(small("Linking adds the window's title and program name to that game. You can shorten it afterwards under the game's Set up, for example to just the game's name."));
    });
}

// ---------------------------------------------------------------- log

fn log(st: &mut Studio, ui: &mut Ui) {
    ui.horizontal(|ui| {
        ui.label(h1("Log"));
        ui.add_space(12.0);
        ui.add(egui::TextEdit::singleline(&mut st.log_filter).hint_text("Filter").desired_width(220.0));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui.button("Open log file").clicked() {
                open_path(&st.base.join("aimlens.log"));
            }
            if ui.button("Refresh").clicked() {
                st.log_lines = store::read_log(&st.base, 2000);
            }
        });
    });
    ui.label(small("What the recorder and this window did: recordings, analyses, mouse checks, aim tests and settings changes."));
    ui.add_space(8.0);
    let f = st.log_filter.to_lowercase();
    card(ui, "", "", |ui| {
        let lines: Vec<&String> = st.log_lines.iter().rev().filter(|l| f.is_empty() || l.to_lowercase().contains(&f)).take(800).collect();
        if lines.is_empty() {
            ui.label(small("Nothing logged yet."));
        }
        for l in lines {
            let cut = if l.is_char_boundary(19.min(l.len())) { 19.min(l.len()) } else { 0 };
            let (time, rest) = l.split_at(cut);
            ui.horizontal(|ui| {
                ui.label(RichText::new(time).monospace().size(12.5).color(INK2));
                let col = if rest.contains("failed") || rest.contains("could not") || rest.contains("refused") { CRIT } else { INK };
                ui.add(egui::Label::new(RichText::new(rest.trim()).monospace().size(12.5).color(col)).wrap());
            });
        }
    });
}
