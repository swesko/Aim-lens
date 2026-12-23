//! Drawing pieces shared by the pages: cards, number tiles, switches,
//! finding rows and charts.

use egui::{vec2, Color32, CornerRadius, FontId, Margin, RichText, Sense, Stroke, Ui};
use egui_plot::{Bar, BarChart, Corner, Legend, Line, LineStyle, MarkerShape, Plot, PlotPoints, Points, VLine};

use super::theme::*;

pub const SERIES: [Color32; 6] = [S1, S2, S3, S4, S5, S7];

pub fn small(text: impl Into<String>) -> RichText {
    RichText::new(text).size(12.5).color(INK2)
}

pub fn h1(text: impl Into<String>) -> RichText {
    RichText::new(text).font(bold(22.0)).color(INK)
}

pub fn h2(text: impl Into<String>) -> RichText {
    RichText::new(text).font(bold(15.5)).color(INK)
}

pub fn card<R>(ui: &mut Ui, title: &str, sub: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    egui::Frame::new()
        .fill(CARD)
        .stroke(Stroke::new(1.0, GRID))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::same(14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            if !title.is_empty() {
                ui.label(h2(title));
                if !sub.is_empty() {
                    ui.add(egui::Label::new(small(sub)).wrap());
                }
                ui.add_space(6.0);
            }
            add(ui)
        })
        .inner
}

/// A number tile: label, big value, a note under it.
pub fn kpi(ui: &mut Ui, label: &str, value: &str, note: &str, tone: Option<Color32>) {
    let _ = kpi_r(ui, label, value, note, tone);
}

/// A number tile that returns its response (for a hover text).
pub fn kpi_r(ui: &mut Ui, label: &str, value: &str, note: &str, tone: Option<Color32>) -> egui::Response {
    egui::Frame::new()
        .fill(CARD)
        .stroke(Stroke::new(1.0, GRID))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::symmetric(14, 12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.add(egui::Label::new(small(label)).truncate());
            ui.horizontal(|ui| {
                if let Some(c) = tone {
                    let (r, _) = ui.allocate_exact_size(vec2(12.0, 28.0), Sense::hover());
                    ui.painter().circle_filled(r.center(), 5.0, c);
                }
                ui.add(egui::Label::new(RichText::new(value).font(bold(26.0)).color(INK)).truncate());
            });
            ui.add(egui::Label::new(small(if note.is_empty() { " " } else { note })).truncate());
        })
        .response
}

/// An on/off switch. Returns true when it was flipped.
pub fn switch(ui: &mut Ui, on: &mut bool, label: &str) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        let (rect, resp) = ui.allocate_exact_size(vec2(40.0, 22.0), Sense::click());
        if resp.clicked() {
            *on = !*on;
            changed = true;
        }
        let t = ui.ctx().animate_bool_responsive(resp.id, *on);
        let bg = if *on { S1 } else { hex(0x3a4050) };
        ui.painter().rect_filled(rect, CornerRadius::same(11), bg);
        let x = egui::lerp((rect.left() + 11.0)..=(rect.right() - 11.0), t);
        ui.painter().circle_filled(egui::pos2(x, rect.center().y), 8.0, INK);
        if ui.add(egui::Label::new(RichText::new(label).color(INK)).sense(Sense::click())).clicked() {
            *on = !*on;
            changed = true;
        }
    });
    changed
}

pub fn level_color(level: &str) -> Color32 {
    match level {
        "good" => GOOD,
        "watch" => WARN,
        "problem" => CRIT,
        _ => S1,
    }
}

pub fn level_word(level: &str) -> &'static str {
    match level {
        "good" => "Good",
        "watch" => "Worth a look",
        "problem" => "Likely cause",
        _ => "Note",
    }
}

/// One finding: coloured bar on the left, badge, title and text.
pub fn finding(ui: &mut Ui, level: &str, title: &str, text: &str) {
    let col = level_color(level);
    egui::Frame::new()
        .fill(hex(0x1b1f29))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin { left: 14, right: 12, top: 10, bottom: 10 })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let top = ui.min_rect().left_top();
            ui.horizontal(|ui| {
                egui::Frame::new().fill(col.gamma_multiply(0.22)).corner_radius(CornerRadius::same(9)).inner_margin(Margin::symmetric(8, 2)).show(ui, |ui| {
                    ui.label(RichText::new(level_word(level)).size(12.0).color(col));
                });
                ui.label(RichText::new(title).font(bold(14.5)).color(INK));
            });
            ui.add(egui::Label::new(RichText::new(text).size(13.0).color(INK2)).wrap());
            let r = ui.min_rect();
            ui.painter().rect_filled(egui::Rect::from_min_max(egui::pos2(top.x - 14.0, r.top() - 10.0), egui::pos2(top.x - 10.0, r.bottom() + 10.0)), CornerRadius::same(2), col);
        });
}

/// A rounded pill with a dot, used for the recorder state.
pub fn pill(ui: &mut Ui, text: &str, color: Color32) {
    egui::Frame::new()
        .fill(color.gamma_multiply(0.18))
        .stroke(Stroke::new(1.0, color.gamma_multiply(0.6)))
        .corner_radius(CornerRadius::same(14))
        .inner_margin(Margin::symmetric(12, 5))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(10.0, 16.0), Sense::hover());
                ui.painter().circle_filled(r.center(), 4.5, color);
                ui.label(RichText::new(text).size(13.0).color(INK));
            });
        });
}

pub fn legend_chip(ui: &mut Ui, text: &str, color: Color32) {
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
        ui.painter().rect_filled(r.shrink(1.0), CornerRadius::same(3), color);
        ui.label(RichText::new(text).size(12.5).color(INK));
    });
}

pub fn no_data(ui: &mut Ui, height: f32, text: &str) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, text, FontId::proportional(13.0), MUTED);
}

fn base_plot(id: &str, height: f32) -> Plot<'static> {
    Plot::new(id.to_string())
        .height(height)
        .allow_zoom(false)
        .allow_scroll(false)
        .allow_drag(false)
        .allow_boxed_zoom(false)
        .show_background(false)
        .grid_color(GRID)
        .y_axis_min_width(36.0)
        .y_grid_spacer(egui_plot::log_grid_spacer(5))
}

/// Vertical bars with category labels under them. Values in %.
pub fn bars(ui: &mut Ui, id: &str, labels: &[&str], values: &[f64], colors: &[Color32], height: f32, unit: &str) {
    if values.iter().all(|v| *v == 0.0) {
        no_data(ui, height, "No data in this session");
        return;
    }
    let labels: Vec<String> = labels.iter().map(|s| s.to_string()).collect();
    let n = labels.len();
    let unit_s = unit.to_string();
    let bars: Vec<Bar> = values
        .iter()
        .enumerate()
        .map(|(i, v)| Bar::new(i as f64, *v).width(0.62).fill(colors[i.min(colors.len() - 1)]).name(format!("{}: {:.0}{}", labels[i].replace('\n', " "), v, unit)))
        .collect();
    let l2 = labels.clone();
    base_plot(id, height)
        .custom_x_axes(vec![egui_plot::AxisHints::new_x().label_spacing(24.0..=30.0).formatter(move |m, _| {
            let i = m.value.round();
            if (m.value - i).abs() < 1e-6 && i >= 0.0 && (i as usize) < n {
                l2[i as usize].clone()
            } else {
                String::new()
            }
        })])
        .y_axis_formatter(move |m, _| format!("{:.0}{}", m.value, unit_s))
        .include_y(0.0)
        .include_x(-0.6)
        .include_x(n as f64 - 0.4)
        .x_grid_spacer(egui_plot::uniform_grid_spacer(|_| [1.0, 5.0, 10.0]))
        .show_axes([true, true])
        .show(ui, |pu| {
            pu.bar_chart(BarChart::new("", bars).element_formatter(Box::new(|b, _| b.name.clone())));
        });
}

/// Several sessions side by side per category.
pub fn grouped_bars(ui: &mut Ui, id: &str, labels: &[&str], groups: &[(String, Color32, Vec<f64>)], height: f32, unit: &str) {
    let labels: Vec<String> = labels.iter().map(|s| s.to_string()).collect();
    let n = labels.len();
    let k = groups.len().max(1);
    let w = 0.8 / k as f64;
    let l2 = labels.clone();
    let unit_s = unit.to_string();
    let unit2 = unit.to_string();
    base_plot(id, height)
        .custom_x_axes(vec![egui_plot::AxisHints::new_x().label_spacing(24.0..=30.0).formatter(move |m, _| {
            let i = m.value.round();
            if (m.value - i).abs() < 1e-6 && i >= 0.0 && (i as usize) < n {
                l2[i as usize].clone()
            } else {
                String::new()
            }
        })])
        .y_axis_formatter(move |m, _| format!("{:.0}{}", m.value, unit_s))
        .include_y(0.0)
        .include_x(-0.6)
        .include_x(n as f64 - 0.4)
        .x_grid_spacer(egui_plot::uniform_grid_spacer(|_| [1.0, 5.0, 10.0]))
        .show(ui, |pu| {
            for (gi, (name, col, vals)) in groups.iter().enumerate() {
                let off = -0.4 + w * (gi as f64 + 0.5);
                let bars: Vec<Bar> = vals
                    .iter()
                    .enumerate()
                    .map(|(i, v)| Bar::new(i as f64 + off, *v).width(w * 0.9).fill(*col).name(format!("{}\n{}: {:.0}{}", name, labels[i].replace('\n', " "), v, unit2)))
                    .collect();
                pu.bar_chart(BarChart::new(name.clone(), bars).color(*col).element_formatter(Box::new(|b, _| b.name.clone())));
            }
        });
}

pub struct Series {
    pub name: String,
    pub color: Color32,
    pub pts: Vec<[f64; 2]>,
    pub dashed: bool,
    pub fill: bool,
    pub points: bool,
}

impl Series {
    pub fn new(name: impl Into<String>, color: Color32, pts: Vec<[f64; 2]>) -> Series {
        Series { name: name.into(), color, pts, dashed: false, fill: false, points: false }
    }
    pub fn points(mut self) -> Series {
        self.points = true;
        self
    }
    pub fn fill(mut self) -> Series {
        self.fill = true;
        self
    }
    pub fn dashed(mut self) -> Series {
        self.dashed = true;
        self
    }
}

pub struct LineOpts<'a> {
    pub height: f32,
    pub x_fmt: Box<dyn Fn(f64) -> String + 'a>,
    pub y_unit: &'a str,
    pub vlines: Vec<(f64, Color32)>,
    pub y_min: Option<f64>,
    pub y_max: Option<f64>,
    pub legend: bool,
    /// one grid line per whole number on x (for session numbers)
    pub x_whole: bool,
    /// hide the y numbers (smoothed shares, where only the shape matters)
    pub hide_y: bool,
}

pub fn lines(ui: &mut Ui, id: &str, series: Vec<Series>, o: LineOpts) {
    if series.iter().all(|s| s.pts.is_empty()) {
        no_data(ui, o.height, "No data yet");
        return;
    }
    let unit = o.y_unit.to_string();
    let unit2 = o.y_unit.to_string();
    let xf = std::rc::Rc::new(o.x_fmt);
    let xf2 = xf.clone();
    let mut plot = base_plot(id, o.height)
        .x_axis_formatter(move |m, _| xf(m.value))
        .y_axis_formatter(move |m, _| format!("{}{}", trim_num(m.value), unit))
        .label_formatter(move |pos| match pos {
            egui_plot::HoverPosition::NearDataPoint { plot_name, position, .. } if !plot_name.is_empty() => {
                Some(format!("{}\n{}: {}{}", plot_name, xf2(position.x), trim_num(position.y), unit2))
            }
            _ => None,
        });
    if o.legend && series.len() > 1 {
        plot = plot.legend(Legend::default().position(Corner::RightTop).background_alpha(0.7).follow_insertion_order(true));
    }
    if let Some(v) = o.y_min {
        plot = plot.include_y(v);
    }
    if let Some(v) = o.y_max {
        plot = plot.include_y(v);
    }
    if o.hide_y {
        plot = plot.show_axes([true, false]);
    }
    if o.x_whole {
        plot = plot.x_grid_spacer(egui_plot::uniform_grid_spacer(|_| [1.0, 5.0, 10.0]));
    }
    let vlines = o.vlines;
    plot.show(ui, |pu| {
        for (x, c) in &vlines {
            pu.vline(VLine::new("", *x).color(*c).width(1.5).style(LineStyle::Dashed { length: 5.0 }));
        }
        for s in series {
            let mut l = Line::new(s.name.clone(), PlotPoints::new(s.pts.clone())).color(s.color).width(2.0);
            if s.dashed {
                l = l.style(LineStyle::Dashed { length: 6.0 });
            }
            if s.fill {
                l = l.fill(0.0).fill_alpha(0.10);
            }
            pu.line(l);
            if s.points {
                pu.points(Points::new(s.name, s.pts).color(s.color).radius(4.0).shape(MarkerShape::Circle).filled(true));
            }
        }
    });
}

pub fn trim_num(v: f64) -> String {
    if v.abs() >= 100.0 || v == 0.0 {
        format!("{:.0}", v)
    } else if v.abs() >= 10.0 {
        format!("{:.0}", v)
    } else if v.abs() >= 1.0 {
        format!("{:.1}", v)
    } else {
        format!("{:.2}", v)
    }
}

/// Smoothed share (%) of values around each x: a kernel density, so that
/// sessions of different length can be overlaid.
pub fn density(vals: &[f32], lo: f64, hi: f64, bw: f64) -> Vec<[f64; 2]> {
    if vals.len() < 5 {
        return Vec::new();
    }
    let steps = 90;
    let n = vals.len() as f64;
    (0..=steps)
        .map(|i| {
            let x = lo + (hi - lo) * i as f64 / steps as f64;
            let mut s = 0.0;
            for &v in vals {
                let z = (x - v as f64) / bw;
                if z.abs() < 4.0 {
                    s += (-0.5 * z * z).exp();
                }
            }
            // % of flicks per unit of x
            [x, s / (n * bw * (2.0 * std::f64::consts::PI).sqrt()) * 100.0]
        })
        .collect()
}

/// The Aim Lens mark: a ring with a crosshair.
pub fn logo(ui: &mut Ui, size: f32) {
    let (r, _) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
    let c = r.center();
    let p = ui.painter();
    p.circle_stroke(c, size * 0.36, Stroke::new(2.0, S1));
    let a = size * 0.46;
    let g = size * 0.14;
    for (dx, dy) in [(1.0f32, 0.0f32), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)] {
        p.line_segment([c + vec2(dx * g, dy * g), c + vec2(dx * a, dy * a)], Stroke::new(2.0, S3));
    }
    p.circle_filled(c, 2.5, S2);
}
