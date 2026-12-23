//! The pages of the window.

use super::theme::*;
use super::widgets::*;
use super::{now, open_path, set_start_with_windows, Edit, Studio, Tab};
use aimlens::analysis::{COD_YAW, HEAD_30M_DEG};
use aimlens::store::{self, cm_per_360, SessionData, SessionEntry};
use egui::{vec2, Align, CornerRadius, Layout, Margin, RichText, Stroke, Ui};

const CMD_START: usize = 110;
const CMD_STOP: usize = 111;
const CMD_AIMTEST: usize = 102;
const CMD_CHECK: usize = 107;

const LANDING_LABELS: [&str; 7] = ["far\nshort", "short", "a bit\nshort", "on\ntarget", "a bit\npast", "past", "far\npast"];
const CTX_LABELS: [&str; 4] = ["stopped", "following", "still\nflicking", "correcting"];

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
        } else if !alive {
            ("Recorder isn't running".to_string(), MUTED)
        } else {
            match s.state.as_str() {
                "recording" => (
                    format!(
                        "Recording  {:02}:{:02}  ·  {}  ·  {} shots",
                        s.secs / 60,
                        s.secs % 60,
                        if s.game_in_front { "game in front" } else { "game not in front" },
                        s.shots
                    ),
                    CRIT,
                ),
                "waiting" => ("Waiting for the game".to_string(), GOOD),
                "aimtest" => ("Aim test running".to_string(), S4),
                "check" => ("Mouse check running".to_string(), S4),
                _ => ("Not recording".to_string(), S1),
            }
        };
        pill(ui, &text, col);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let busy = matches!(s.state.as_str(), "aimtest" | "check");
            if ui.add_enabled(!busy && s.state != "recording", egui::Button::new("Aim test")).on_hover_text("Three blind rounds at your sensitivity, 15% lower and 15% higher. Not while a game is open.").clicked() {
                st.send(CMD_AIMTEST);
            }
            if ui.add_enabled(!busy && s.state != "recording", egui::Button::new("Check mouse")).on_hover_text("Measures how often your mouse really reports, in about 4 seconds").clicked() {
                st.send(CMD_CHECK);
            }
            if s.state == "recording" {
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

fn nav(st: &mut Studio, ui: &mut Ui) {
    let items = [
        (Tab::Overview, S1, "Overview"),
        (Tab::Sessions, S3, "Sessions"),
        (Tab::Compare, S2, "Compare"),
        (Tab::Trends, S7, "Trends"),
        (Tab::AimTests, S4, "Aim tests"),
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
                if let Some(e) = st.entry(&stem).cloned() {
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
    format!("DPI {:.0} · sens {:.2} · ADS {:.2} · {:.1} cm per 360°", d.dpi, d.sens, d.ads, d.cm360)
}

// ---------------------------------------------------------------- overview

fn overview(st: &mut Studio, ui: &mut Ui) {
    let Some(cur) = st.current.clone().and_then(|c| st.entry(&c).cloned()) else {
        ui.label(h1("Welcome to Aim Lens"));
        ui.add_space(6.0);
        card(ui, "No sessions yet", "", |ui| {
            ui.label("Play with the game in front and Aim Lens records by itself (or press Record). When you leave the game, your session shows up here.");
            ui.add_space(6.0);
            ui.label(small("First, set your DPI, sensitivity and ADS multiplier under Settings, and run Check mouse once."));
        });
        return;
    };
    ui.horizontal(|ui| {
        ui.label(h1(session_title(&cur)));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui.button("Full report").on_hover_text("Opens the printable report in your browser").clicked() {
                open_path(&store::report_path(&st.base, &cur));
            }
            if ui.button("Session settings").clicked() {
                start_edit(st, &cur);
                st.tab = Tab::Sessions;
            }
            let in_cmp = st.compare.contains(&cur.stem);
            if ui.button(if in_cmp { "Remove from compare" } else { "Add to compare" }).clicked() {
                if in_cmp {
                    st.compare.remove(&cur.stem);
                } else {
                    st.compare.insert(cur.stem.clone());
                }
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
    ui.add_space(10.0);

    // tiles
    ui.columns(5, |c| {
        let fl_note = format!("{:.0}% past · {:.0}% short · {:.0}% close", d.over_pct, d.under_pct, d.clean_pct);
        let tone = if d.over_pct >= 35.0 { Some(CRIT) } else if d.over_pct >= 22.0 { Some(WARN) } else { Some(GOOD) };
        kpi(&mut c[0], if d.flick_basis_shots { "Flicks onto a target you shot" } else { "Flicks" }, &d.flicks_judged.to_string(), &fl_note, tone);
        let wt = if d.shake_head_pct > 60.0 { CRIT } else if d.shake_head_pct > 35.0 { WARN } else { GOOD };
        kpi(&mut c[1], "Hand wobble (slow hip-fire aim)", &format!("{:.2} mm", d.shake_mm), &format!("crosshair {:.2}° · {:.0}% of a head at 30 m", d.shake_deg, d.shake_head_pct), Some(wt));
        let mt = if d.moving_shot_pct > 30.0 { WARN } else { GOOD };
        kpi(&mut c[2], "Fired while still moving", &format!("{:.0}%", d.moving_shot_pct), &format!("{} shots · {} sprays", d.shots, d.holds), Some(mt));
        kpi(&mut c[3], "Settle after a flick", &format!("{:.0} ms", d.median_settle_ms), &format!("typical flick {:.0}°", d.median_flick_deg), None);
        let (sig, note, t) = match store::read_mouse_check(&st.base) {
            Some((hz, steady, _)) if d.signal_throttled => (format!("{:.0} Hz", hz), format!("mouse check · {:.0}% on time", steady), if hz <= 125.0 { CRIT } else { GOOD }),
            None if d.signal_throttled => ("?".to_string(), "run Check mouse once".to_string(), MUTED),
            _ => (format!("{:.0} Hz", d.poll_hz), format!("{:.0}% on time", d.poll_steady_pct), GOOD),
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
        card(&mut c[1], "What the crosshair was doing when you fired", "Held (spray) shots only count as moving when they start mid-flick.", |ui| {
            let tot: u64 = d.click_ctx.iter().sum();
            let vals: Vec<f64> = d.click_ctx.iter().map(|&n| if tot > 0 { n as f64 * 100.0 / tot as f64 } else { 0.0 }).collect();
            bars(ui, "ctx", &CTX_LABELS, &vals, &[S1, S3, CRIT, WARN], 230.0, "%");
        });
    });
    ui.add_space(10.0);

    // sensitivity trade-off with a live slider
    card(ui, "Try a different sensitivity", "Your hand wobble stays the same in millimetres; what changes is how far it moves the crosshair. Lower sensitivity = steadier crosshair, but more arm for big turns.", |ui| {
        ui.horizontal(|ui| {
            ui.label("Sensitivity");
            let mut s = d.sens * st.try_mult;
            if ui.add(egui::Slider::new(&mut s, (d.sens * 0.5)..=(d.sens * 1.5)).step_by(0.05).fixed_decimals(2)).changed() {
                st.try_mult = (s / d.sens).clamp(0.5, 1.5);
            }
            if ui.small_button("back to mine").clicked() {
                st.try_mult = 1.0;
            }
        });
        let m = st.try_mult;
        let head = d.shake_head_pct * m;
        let cm180 = cm_per_360(d.dpi, d.sens * m) / 2.0;
        ui.columns(3, |c| {
            kpi(&mut c[0], "Crosshair wobble", &format!("{:.0}% of a head", head), &format!("now {:.0}%", d.shake_head_pct), Some(if head > 60.0 { CRIT } else if head > 35.0 { WARN } else { GOOD }));
            kpi(&mut c[1], "Mouse travel for a 180° turn", &format!("{:.1} cm", cm180), &format!("now {:.1} cm", cm_per_360(d.dpi, d.sens) / 2.0), None);
            kpi(&mut c[2], "Full 360° turn", &format!("{:.1} cm", cm180 * 2.0), &format!("eDPI {:.0}", d.dpi * d.sens * m), None);
        });
        let xs: Vec<f64> = (0..=20).map(|i| d.sens * (0.5 + 0.05 * i as f64)).collect();
        let sens0 = d.sens;
        let shake_pts: Vec<[f64; 2]> = xs.iter().map(|&x| [x, d.shake_head_pct * x / sens0]).collect();
        ui.columns(2, |c| {
            c[0].label(small("Crosshair wobble, % of a head at 30 m"));
            lines(&mut c[0], "trade1", vec![Series::new("wobble", S1, shake_pts).fill()], LineOpts {
                height: 170.0, x_fmt: Box::new(|x| format!("{x:.2}")), y_unit: "%", vlines: vec![(sens0, MUTED), (sens0 * m, S2)], y_min: Some(0.0), y_max: None, legend: false, x_whole: false, hide_y: false,
            });
            let travel: Vec<[f64; 2]> = xs.iter().map(|&x| [x, cm_per_360(d.dpi, x) / 2.0]).collect();
            c[1].label(small("Mouse travel for 180°, cm"));
            lines(&mut c[1], "trade2", vec![Series::new("cm for 180°", S3, travel).fill()], LineOpts {
                height: 170.0, x_fmt: Box::new(|x| format!("{x:.2}")), y_unit: " cm", vlines: vec![(sens0, MUTED), (sens0 * m, S2)], y_min: Some(0.0), y_max: None, legend: false, x_whole: false, hide_y: false,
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

// ---------------------------------------------------------------- sessions

fn start_edit(st: &mut Studio, e: &SessionEntry) {
    let d = e.meta.data.clone().unwrap_or_default();
    st.edit = Some(Edit {
        stem: e.stem.clone(),
        name: e.meta.name.clone(),
        note: e.meta.note.clone(),
        dpi: if d.dpi > 0.0 { d.dpi } else { st.cfg.dpi },
        sens: if d.sens > 0.0 { d.sens } else { st.cfg.sens },
        ads: if d.ads > 0.0 { d.ads } else { st.cfg.ads },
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
                st.analyse(all);
            }
            let wrong: Vec<SessionEntry> = st
                .sessions
                .iter()
                .filter(|e| e.meta.data.as_ref().map(|d| (d.sens - st.cfg.sens).abs() > 1e-6 || (d.dpi - st.cfg.dpi).abs() > 1e-6 || (d.ads - st.cfg.ads).abs() > 1e-6).unwrap_or(false))
                .cloned()
                .collect();
            if !wrong.is_empty()
                && ui
                    .add_enabled(st.working.is_none(), egui::Button::new(format!("Use my settings for all ({})", wrong.len())))
                    .on_hover_text(format!("Re-analyses these sessions with DPI {}, sens {}, ADS {}. Only do this if they were all played with these settings.", st.cfg.dpi, st.cfg.sens, st.cfg.ads))
                    .clicked()
            {
                for e in &wrong {
                    let mut m = store::load_meta(&e.rec);
                    m.dpi = Some(st.cfg.dpi);
                    m.sens = Some(st.cfg.sens);
                    m.ads = Some(st.cfg.ads);
                    store::save_meta(&e.rec, &m);
                }
                store::log(&st.base, "window", &format!("applied current settings to {} sessions", wrong.len()));
                st.reload();
                st.analyse(wrong);
            }
        });
    });
    ui.label(small("Tick sessions to compare them. Click a row to open it."));
    ui.add_space(8.0);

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
                ui.label("Mouse DPI");
                ui.add(egui::Slider::new(&mut ed.dpi, 100.0..=6400.0).logarithmic(true).step_by(50.0).fixed_decimals(0));
                ui.end_row();
                ui.label("Sensitivity");
                ui.add(egui::Slider::new(&mut ed.sens, 0.5..=20.0).logarithmic(true).step_by(0.01).fixed_decimals(2));
                ui.end_row();
                ui.label("ADS multiplier");
                ui.add(egui::Slider::new(&mut ed.ads, 0.1..=2.0).step_by(0.01).fixed_decimals(2));
                ui.end_row();
            });
            ui.label(small(format!("{:.1} cm per 360° at these settings", cm_per_360(ed.dpi, ed.sens))));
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
                m.dpi = Some(ed.dpi);
                m.sens = Some(ed.sens);
                m.ads = Some(ed.ads);
                m.data = None;
                store::save_meta(&e.rec, &m);
                store::log(&st.base, "window", &format!("session {} set to DPI {}, sens {:.2}, ADS {:.2}", e.stem, ed.dpi, ed.sens, ed.ads));
                st.reload();
                if let Some(e2) = st.entry(&ed.stem).cloned() {
                    st.analyse(vec![e2]);
                }
                st.toast("Saved. Analysing again…");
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
        .filter(|e| q.is_empty() || e.label().to_lowercase().contains(&q) || e.meta.note.to_lowercase().contains(&q) || e.stem.contains(&q))
        .cloned()
        .collect();
    if rows.is_empty() {
        card(ui, "", "", |ui| ui.label("No sessions yet."));
        return;
    }
    card(ui, "", "", |ui| {
        egui::Grid::new("sessions").num_columns(12).striped(true).spacing(vec2(16.0, 8.0)).min_col_width(20.0).show(ui, |ui| {
            for h in ["", "Session", "Min", "Sens", "ADS", "Past", "Short", "Close", "Wobble", "Fired moving", "Shots", ""] {
                ui.label(RichText::new(h).size(12.5).color(INK2));
            }
            ui.end_row();
            for e in &rows {
                let mut on = st.compare.contains(&e.stem);
                if ui.checkbox(&mut on, "").on_hover_text("Compare").changed() {
                    if on {
                        st.compare.insert(e.stem.clone());
                    } else {
                        st.compare.remove(&e.stem);
                    }
                }
                let sel = st.current.as_deref() == Some(&e.stem);
                if ui.add(egui::Button::new(RichText::new(e.label()).color(if sel { S1 } else { INK })).frame(false)).on_hover_text(if e.meta.note.is_empty() { "Open" } else { &e.meta.note }).clicked() {
                    st.current = Some(e.stem.clone());
                    st.tab = Tab::Overview;
                }
                match &e.meta.data {
                    Some(d) => {
                        ui.label(format!("{:.0}", d.minutes));
                        ui.label(format!("{:.2}", d.sens));
                        ui.label(format!("{:.2}", d.ads));
                        ui.label(RichText::new(format!("{:.0}%", d.over_pct)).color(if d.over_pct >= 35.0 { CRIT } else if d.over_pct >= 22.0 { WARN } else { INK }));
                        ui.label(format!("{:.0}%", d.under_pct));
                        ui.label(format!("{:.0}%", d.clean_pct));
                        ui.label(RichText::new(format!("{:.2} mm", d.shake_mm)).color(if d.shake_head_pct > 60.0 { CRIT } else if d.shake_head_pct > 35.0 { WARN } else { INK }));
                        ui.label(format!("{:.0}%", d.moving_shot_pct));
                        ui.label(d.shots.to_string());
                    }
                    None => {
                        ui.label(small("analysing…"));
                        for _ in 0..8 {
                            ui.label("");
                        }
                    }
                }
                if ui.small_button("Edit").clicked() {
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
                if on {
                    st.compare.remove(&stem);
                } else if st.compare.len() < 6 {
                    st.compare.insert(stem);
                }
            }
        }
    });
    ui.add_space(8.0);
    if picked.len() < 2 {
        card(ui, "", "", |ui| ui.label("Pick two or more sessions above, or tick them on the Sessions page."));
        return;
    }
    let named: Vec<(String, egui::Color32, SessionData)> = picked.iter().enumerate().map(|(i, e)| (e.label(), SERIES[i % SERIES.len()], e.meta.data.clone().unwrap())).collect();

    ui.horizontal_wrapped(|ui| {
        for (n, c, d) in &named {
            legend_chip(ui, &format!("{n}  (sens {:.2})", d.sens), *c);
            ui.add_space(10.0);
        }
    });
    ui.add_space(6.0);

    // side-by-side numbers
    card(ui, "Side by side", "Green marks the better value in each row.", |ui| {
        let rows: Vec<(&str, Box<dyn Fn(&SessionData) -> f64>, &str, bool)> = vec![
            ("Flicks past the target", Box::new(|d| d.over_pct), "%", false),
            ("Flicks stopped short", Box::new(|d| d.under_pct), "%", false),
            ("Flicks landed close", Box::new(|d| d.clean_pct), "%", true),
            ("Time to settle after a flick", Box::new(|d| d.median_settle_ms), " ms", false),
            ("Hand wobble", Box::new(|d| d.shake_mm), " mm", false),
            ("Crosshair wobble (% of a head)", Box::new(|d| d.shake_head_pct), "%", false),
            ("Fired while still moving", Box::new(|d| d.moving_shot_pct), "%", false),
            ("Estimated misses", Box::new(|d| d.probable_miss_pct), "%", false),
            ("Shots per minute", Box::new(|d| if d.aim_minutes > 0.0 { d.shots as f64 / d.minutes.max(0.1) } else { 0.0 }), "", true),
            ("cm per 360°", Box::new(|d| d.cm360), " cm", true),
        ];
        egui::Grid::new("cmp").striped(true).spacing(vec2(22.0, 6.0)).show(ui, |ui| {
            ui.label("");
            for (n, c, _) in &named {
                ui.label(RichText::new(n).color(*c).strong());
            }
            ui.end_row();
            for (label, f, unit, higher_better) in &rows {
                ui.label(RichText::new(*label).color(INK2));
                let vals: Vec<f64> = named.iter().map(|(_, _, d)| f(d)).collect();
                let best = if *higher_better { vals.iter().cloned().fold(f64::MIN, f64::max) } else { vals.iter().cloned().fold(f64::MAX, f64::min) };
                let neutral = *label == "cm per 360°";
                for v in &vals {
                    let txt = match *unit {
                        " mm" => format!("{:.2}{}", v, unit),
                        "%" | " ms" => format!("{:.0}{}", v, unit),
                        _ => format!("{}{}", trim_num(*v), unit),
                    };
                    let c = if !neutral && (*v - best).abs() < 1e-9 { GOOD } else { INK };
                    ui.label(RichText::new(txt).color(c));
                }
                ui.end_row();
            }
        });
    });
    ui.add_space(10.0);

    ui.columns(2, |c| {
        card(&mut c[0], "Where flicks first stop", "Smoothed share of flicks. Peaks right of 0 = going past the target.", |ui| {
            let series: Vec<Series> = named.iter().map(|(n, col, d)| Series::new(n.clone(), *col, density(&d.landings, -60.0, 60.0, 6.0))).collect();
            lines(ui, "cmp_land", series, LineOpts {
                height: 230.0, x_fmt: Box::new(|x| if x.abs() < 0.5 { "on target".into() } else if x < 0.0 { format!("{:.0}% short", -x) } else { format!("{:.0}% past", x) }), y_unit: "", vlines: vec![(0.0, MUTED)], y_min: Some(0.0), y_max: None, legend: false, x_whole: false, hide_y: true,
            });
        });
        card(&mut c[1], "Time to settle after a flick", "Smoothed share of flicks. Further left = steadier, faster stops.", |ui| {
            let series: Vec<Series> = named.iter().map(|(n, col, d)| Series::new(n.clone(), *col, density(&d.settles, 0.0, 450.0, 25.0))).collect();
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
    card(ui, "Crosshair wobble at each sensitivity", "Each line is one session's hand wobble. Where a line crosses 50%, the wobble is half a head at 30 m.", |ui| {
        let series: Vec<Series> = named
            .iter()
            .map(|(n, col, d)| {
                let mm_deg = 25.4 / (COD_YAW * d.dpi.max(1.0)); // mm per degree at sensitivity 1
                let pts = (0..=24).map(|i| {
                    let s = 1.0 + 0.25 * i as f64;
                    [s, d.shake_mm / (mm_deg / s) / HEAD_30M_DEG * 100.0]
                });
                Series::new(n.clone(), *col, pts.collect())
            })
            .collect();
        lines(ui, "cmp_trade", series, LineOpts {
            height: 220.0, x_fmt: Box::new(|x| format!("sens {x:.2}")), y_unit: "%", vlines: vec![], y_min: Some(0.0), y_max: None, legend: false, x_whole: false, hide_y: false,
        });
    });
}

// ---------------------------------------------------------------- trends

fn trends(st: &mut Studio, ui: &mut Ui) {
    ui.label(h1("Trends"));
    ui.label(small("Each point is one session, oldest on the left. Dashed lines mark a sensitivity change."));
    ui.add_space(8.0);
    let mut ds: Vec<(String, SessionData)> = st.sessions.iter().filter_map(|e| e.meta.data.clone().map(|d| (e.label(), d))).filter(|(_, d)| d.flicks_judged > 0).collect();
    ds.reverse();
    if ds.len() < 2 {
        card(ui, "", "", |ui| ui.label("Trends show up after two sessions."));
        return;
    }
    let names: Vec<String> = ds.iter().map(|(n, _)| n.clone()).collect();
    let mut changes = Vec::new();
    for i in 1..ds.len() {
        if (ds[i].1.sens - ds[i - 1].1.sens).abs() > 1e-6 {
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
            let xf = xf.clone();
            lines(ui, "tr_fl", vec![Series::new("past", S2, series(&|d| d.over_pct)).points(), Series::new("short", S1, series(&|d| d.under_pct)).points(), Series::new("close", S3, series(&|d| d.clean_pct)).points()], LineOpts {
                height: 210.0, x_fmt: Box::new(move |x| xf(x)), y_unit: "%", vlines: changes.clone(), y_min: Some(0.0), y_max: None, legend: true, x_whole: true, hide_y: false,
            });
        });
        card(&mut c[1], "Hand wobble", "Millimetres of hand movement in slow aim (lower is steadier)", |ui| {
            let xf = xf.clone();
            lines(ui, "tr_sh", vec![Series::new("wobble", S7, series(&|d| d.shake_mm)).points().fill()], LineOpts {
                height: 210.0, x_fmt: Box::new(move |x| xf(x)), y_unit: " mm", vlines: changes.clone(), y_min: Some(0.0), y_max: None, legend: false, x_whole: true, hide_y: false,
            });
        });
    });
    ui.add_space(10.0);
    ui.columns(2, |c| {
        card(&mut c[0], "Shot timing", "Fired while still moving, and estimated misses", |ui| {
            let xf = xf.clone();
            lines(ui, "tr_sh2", vec![Series::new("fired moving", S4, series(&|d| d.moving_shot_pct)).points(), Series::new("est. misses", CRIT, series(&|d| d.probable_miss_pct)).points()], LineOpts {
                height: 210.0, x_fmt: Box::new(move |x| xf(x)), y_unit: "%", vlines: changes.clone(), y_min: Some(0.0), y_max: None, legend: true, x_whole: true, hide_y: false,
            });
        });
        card(&mut c[1], "Settle time", "Typical time to stop after a flick", |ui| {
            let xf = xf.clone();
            lines(ui, "tr_set", vec![Series::new("settle", S3, series(&|d| d.median_settle_ms)).points()], LineOpts {
                height: 210.0, x_fmt: Box::new(move |x| xf(x)), y_unit: " ms", vlines: changes.clone(), y_min: Some(0.0), y_max: None, legend: false, x_whole: true, hide_y: false,
            });
        });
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
        });
    });
    ui.label(small("Real hits and misses. Three blind rounds: your sensitivity, 15% lower and 15% higher. Play it outside the game, on a few different days."));
    ui.add_space(8.0);
    let rows = store::read_csv(&st.base.join("aimtest_history.csv"));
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
            for h in ["Date", "Best sensitivity", "15% lower", "Yours", "15% higher", "Accuracy (lower / yours / higher)"] {
                ui.label(RichText::new(h).color(INK2).size(12.5));
            }
            ui.end_row();
            for r in rows.iter().rev() {
                for k in 0..5 {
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
    match store::read_mouse_check(&st.base) {
        Some((hz, steady, date)) => {
            ui.columns(3, |c| {
                kpi(&mut c[0], "Reports per second", &format!("{:.0} Hz", hz), &date, Some(if hz <= 125.0 { CRIT } else { GOOD }));
                kpi(&mut c[1], "On time", &format!("{:.0}%", steady), "share of reports at the normal gap", Some(if steady >= 92.0 { GOOD } else { WARN }));
                let (verdict, note) = if hz <= 125.0 {
                    ("Too slow", "set 1000 Hz in your mouse software")
                } else if steady < 85.0 {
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
    let rows = store::read_csv(&st.base.join("mousecheck_history.csv"));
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
    ui.label(small("Use the same values as in Black Ops 7. They're saved by themselves and used for every new recording."));
    ui.add_space(8.0);
    let mut changed = false;
    ui.columns(2, |c| {
        card(&mut c[0], "Mouse and game", "", |ui| {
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
                ui.label("Sensitivity (hip-fire)");
                changed |= ui.add(egui::Slider::new(&mut st.cfg.sens, 0.5..=20.0).logarithmic(true).step_by(0.01).fixed_decimals(2)).changed();
                ui.end_row();
                ui.label("ADS multiplier");
                changed |= ui.add(egui::Slider::new(&mut st.cfg.ads, 0.1..=2.0).step_by(0.01).fixed_decimals(2)).changed();
                ui.end_row();
                ui.label("Field of view");
                changed |= ui.add(egui::Slider::new(&mut st.cfg.fov, 60.0..=120.0).step_by(1.0).fixed_decimals(0)).changed();
                ui.end_row();
                ui.label("Game window title contains");
                changed |= ui.add(egui::TextEdit::singleline(&mut st.cfg.title).desired_width(260.0)).changed();
                ui.end_row();
            });
        });
        card(&mut c[1], "What these settings mean", "", |ui| {
            let cm = cm_per_360(st.cfg.dpi, st.cfg.sens);
            ui.columns(2, |c2| {
                kpi(&mut c2[0], "Full 360° turn", &format!("{:.1} cm", cm), "mouse travel", None);
                kpi(&mut c2[1], "180° turn", &format!("{:.1} cm", cm / 2.0), "mouse travel", None);
            });
            ui.add_space(6.0);
            ui.columns(2, |c2| {
                kpi(&mut c2[0], "eDPI", &format!("{:.0}", st.cfg.dpi * st.cfg.sens), "DPI × sensitivity", None);
                kpi(&mut c2[1], "ADS 360° turn", &format!("{:.1} cm", cm / st.cfg.ads.max(0.05)), "before scope zoom effects", None);
            });
            ui.add_space(6.0);
            ui.label(small(format!("One mouse count turns the view {:.4}° in hip fire.", st.cfg.sens * COD_YAW)));
        });
    });
    ui.add_space(10.0);
    card(ui, "Recording", "", |ui| {
        changed |= switch(ui, &mut st.cfg.auto, "Record automatically whenever the game is in front");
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
        ui.horizontal(|ui| {
            if ui.button("Open the Aim Lens folder").clicked() {
                open_path(&st.base);
            }
            ui.label(small(format!("{}", st.base.display())));
        });
    });
    if changed {
        st.cfg_dirty_at = Some(now());
    }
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
            let (time, rest) = l.split_at(l.len().min(19));
            ui.horizontal(|ui| {
                ui.label(RichText::new(time).monospace().size(12.5).color(INK2));
                let col = if rest.contains("failed") || rest.contains("could not") || rest.contains("refused") { CRIT } else { INK };
                ui.add(egui::Label::new(RichText::new(rest.trim()).monospace().size(12.5).color(col)).wrap());
            });
        }
    });
}

#[allow(dead_code)]
fn unused(_: Margin) {}
