//! Turns a recording into plain findings. Platform independent, so it is
//! tested on any machine with simulated mouse data.

use crate::games::sens_text;
use crate::rec::{self, Ev};

/// Degrees the camera turns per mouse count at sensitivity 1.0 in recent
/// Call of Duty games (same value as most sensitivity converters use).
/// Other games are in games.rs; recordings carry their own value.
pub const COD_YAW: f64 = 0.0066;
/// Angle of a head (about 20 cm wide) seen from 30 m, in degrees.
pub const HEAD_30M_DEG: f64 = 0.38;

#[derive(Clone, Copy, Debug)]
pub struct Settings {
    pub dpi: f64,
    pub sens: f64,
    pub fov: f64,
    pub yaw: f64,
    /// Recorded while another window (the game) was in front. Windows then
    /// slows and bundles the mouse messages Aim Lens gets (about 125 a second).
    pub background: bool,
    /// Result of the last foreground mouse check (0 = never run).
    pub checked_hz: f64,
    pub checked_steady: f64,
    /// ADS sensitivity multiplier (Black Ops: "ADS Sensitivity Multiplier").
    pub ads: f64,
    /// Holding the right button aims down sights in this game. When it
    /// doesn't (CS2, Overwatch), right-button time is treated as normal aim.
    pub right_ads: bool,
    /// Fire rate of the main weapon in rounds per minute, so a held trigger
    /// counts as the rounds it fires. 0 = one round per click (semi-auto).
    pub rpm: f64,
}

/// Rounds fired by holding the trigger this long: one at the press, then one
/// every 60000/rpm ms.
pub fn rounds_in_hold(held_ms: f64, rpm: f64) -> usize {
    if rpm.is_finite() && rpm >= 30.0 {
        (1 + (held_ms * rpm.min(2000.0) / 60000.0).floor() as usize).min(400)
    } else {
        1
    }
}

impl Settings {
    pub fn new(dpi: f64, sens: f64, fov: f64) -> Settings {
        Settings { dpi, sens, fov, yaw: COD_YAW, background: false, checked_hz: 0.0, checked_steady: 0.0, ads: 1.0, right_ads: true, rpm: 0.0 }
    }
    pub fn mm_per_deg(&self) -> f64 {
        25.4 / (self.deg_per_count() * self.dpi.max(1.0))
    }
    pub fn deg_per_count(&self) -> f64 {
        (self.sens * self.yaw).max(1e-6)
    }
    pub fn cm_per_360(&self) -> f64 {
        360.0 / (self.deg_per_count() * self.dpi.max(1.0)) * 2.54
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FlickKind {
    Clean,
    Over,
    Under,
    Unclear,
}

#[derive(Clone, Debug)]
pub struct Flick {
    pub t_start_ms: f64,
    pub t_pend_ms: f64,
    pub t_cend_ms: f64,
    pub size_deg: f64,
    /// which way it went, in degrees: right and up are positive
    pub dx_deg: f64,
    pub dy_deg: f64,
    pub peak_dps: f64,
    /// Where the first stop landed, as % of the flick. Positive = went past
    /// (overshoot), negative = stopped short (undershoot).
    pub landing_pct: f64,
    pub settle_ms: f64,
    pub settled: bool,
    pub wobbles: u32,
    pub kind: FlickKind,
    /// A shot followed soon after: a flick onto an enemy, not just a turn.
    pub shot: bool,
    pub ads: bool,
    /// Aimed at something: a shot followed, or you aimed down sights during
    /// the flick or within 0.6 s after it (games where the right button is ADS).
    pub aimed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ClickCtx {
    Settled,
    Tracking,
    Flicking,
    Correcting,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Level {
    Good,
    Watch,
    Problem,
    Info,
}

#[derive(Clone, Debug)]
pub struct Finding {
    pub level: Level,
    pub title: String,
    pub text: String,
}

#[derive(Clone, Debug, Default)]
pub struct Summary {
    pub duration_s: f64,
    pub aim_time_s: f64,
    pub used_focus_filter: bool,
    pub used_cursor_filter: bool,
    pub devices: usize,
    pub main_device: u8,
    pub motion_events: usize,

    // signal
    pub poll_hz: f64,
    pub poll_hz_nominal: f64,
    pub poll_steady_pct: f64,
    pub hiccups_per_min: f64,
    /// Report gaps as multiples of the normal gap, bins: <0.5,0.5-0.9,0.9-1.1,1.1-1.5,1.5-2.5,>2.5
    pub interval_bins: [u64; 6],
    pub glitches: usize,
    pub sensor_noise_pct: f64,
    pub sensor_noise_samples: usize,

    // flicks
    pub flicks: Vec<Flick>,
    pub n_clean: usize,
    pub n_over: usize,
    pub n_under: usize,
    pub n_unclear: usize,
    pub over_pct: f64,
    pub under_pct: f64,
    pub clean_pct: f64,
    pub median_landing_pct: f64,
    pub median_settle_ms: f64,
    pub median_flick_deg: f64,
    pub wobble_avg: f64,
    /// landing bins: <-40,-40..-25,-25..-8,-8..8,8..25,25..40,>40
    pub landing_bins: [u64; 7],
    /// Which flicks the flick numbers come from: aimed flicks (a shot or
    /// aiming down sights followed) when there are enough, or all turns.
    pub flick_basis_shots: bool,
    pub n_shot_flicks: usize,
    /// aimed flicks: shot or aimed down sights
    pub n_aimed_flicks: usize,
    /// of those, aimed down sights without a shot
    pub n_ads_only_flicks: usize,
    pub n_big_turns: usize,

    // shots
    pub clicks: usize,
    pub taps: usize,
    pub holds: usize,
    /// rounds fired, estimated from how long the trigger was held and the fire rate
    pub rounds: usize,
    /// rounds that went off while the crosshair was flicking fast
    pub rounds_moving: usize,
    pub rounds_moving_pct: f64,
    /// estimated share of rounds that missed (an estimate, not game data)
    pub round_miss_pct: f64,
    pub click_ctx: [u64; 4],
    pub moving_shot_pct: f64,
    pub reaims: usize,
    pub reaim_pct: f64,
    pub probable_miss_pct: f64,
    pub spray_side_dps: f64,

    // steadiness
    pub shake_deg: f64,
    pub shake_hz: f64,
    pub shake_samples_ms: f64,
    /// hand movement behind the shake, in mm (independent of sensitivity)
    pub shake_mm: f64,
    pub ads_shake_mm: f64,
    pub ads_shake_deg: f64,
    pub ads_samples_ms: f64,
    pub signal_throttled: bool,
    pub correcting_taps: u64,
    pub rclicks: usize,

    pub findings: Vec<Finding>,
}

fn median(v: &mut [f64]) -> f64 {
    if v.is_empty() {
        return 0.0;
    }
    v.sort_by(f64::total_cmp);
    let n = v.len();
    if n % 2 == 1 {
        v[n / 2]
    } else {
        (v[n / 2 - 1] + v[n / 2]) / 2.0
    }
}

fn snap_rate(hz: f64) -> f64 {
    let std = [125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0];
    let mut best = std[0];
    for s in std {
        if (hz / s).ln().abs() < (hz / best).ln().abs() {
            best = s;
        }
    }
    best
}

/// One continuous stretch of movement, resampled to 1 ms bins.
struct Burst {
    t0_ms: i64,
    /// cumulative position in degrees, len n+1
    px: Vec<f64>,
    py: Vec<f64>,
    /// smoothed speed deg/s, len n
    speed: Vec<f64>,
}

impl Burst {
    fn n(&self) -> usize {
        self.speed.len()
    }
}

const ON_DPS: f64 = 20.0;
const STILL_DPS: f64 = 12.0;
const FLICK_PEAK_DPS: f64 = 120.0;
const FLICK_MIN_DEG: f64 = 4.0;
const SETTLE_RUN_MS: usize = 100;
const CORR_MAX_MS: usize = 450;
/// The fix-up after a flick is judged over at most this long, even when the
/// hand keeps moving (tracking, strafing) and never fully stops.
const CORR_JUDGE_MS: usize = 300;
const CLEAN_BAND: f64 = 8.0;
/// Turns bigger than this are moving around the map, not aiming at someone.
const FLICK_MAX_DEG: f64 = 45.0;

fn build_bursts(evs: &[Ev], dpc: f64, win_ms: usize, scale_at: &dyn Fn(i64) -> f64) -> Vec<Burst> {
    let mut out = Vec::new();
    let motion: Vec<&Ev> = evs.iter().filter(|e| e.moved()).collect();
    let mut i = 0;
    while i < motion.len() {
        let mut j = i + 1;
        while j < motion.len() && motion[j].t_us.saturating_sub(motion[j - 1].t_us) <= 100_000 {
            j += 1;
        }
        let t0 = (motion[i].t_us / 1000) as i64 - 20;
        let t1 = (motion[j - 1].t_us / 1000) as i64 + 80;
        let n = (t1 - t0) as usize;
        let mut bx = vec![0.0f64; n];
        let mut by = vec![0.0f64; n];
        for e in &motion[i..j] {
            let k = ((e.t_us / 1000) as i64 - t0) as usize;
            let sc = dpc * scale_at((e.t_us / 1000) as i64);
            bx[k] += e.dx as f64 * sc;
            by[k] -= e.dy as f64 * sc; // screen y down -> aim up positive
        }
        let mut px = vec![0.0; n + 1];
        let mut py = vec![0.0; n + 1];
        for k in 0..n {
            px[k + 1] = px[k] + bx[k];
            py[k + 1] = py[k] + by[k];
        }
        let h = (win_ms / 2).max(1);
        let mut speed = vec![0.0; n];
        for (k, sp) in speed.iter_mut().enumerate() {
            let a = k.saturating_sub(h);
            let b = (k + h).min(n);
            let dt = (b - a) as f64 / 1000.0;
            let vx = (px[b] - px[a]) / dt;
            let vy = (py[b] - py[a]) / dt;
            *sp = (vx * vx + vy * vy).sqrt();
        }
        out.push(Burst { t0_ms: t0, px, py, speed });
        i = j;
    }
    out
}

fn find_flicks(b: &Burst) -> Vec<Flick> {
    let n = b.n();
    let s = &b.speed;
    let mut flicks = Vec::new();
    let mut i = 0usize;
    let mut last_end = 0usize;
    while i < n {
        if s[i] < FLICK_PEAK_DPS {
            i += 1;
            continue;
        }
        // the speed hump: stays above 30 % of its running peak
        let mut peak = i;
        let mut j = i;
        while j < n && s[j] >= 0.3 * s[peak] {
            if s[j] > s[peak] {
                peak = j;
            }
            j += 1;
        }
        // run on to the speed minimum
        while j + 1 < n && s[j + 1] < s[j] && s[j] > STILL_DPS {
            j += 1;
        }
        let pend = j.min(n - 1);
        let mut st = peak;
        while st > last_end && s[st - 1] >= (0.1 * s[peak]).max(STILL_DPS) {
            st -= 1;
        }
        let pxv = b.px[pend] - b.px[st];
        let pyv = b.py[pend] - b.py[st];
        let size = (pxv * pxv + pyv * pyv).sqrt();
        if size < FLICK_MIN_DEG {
            i = pend + 1;
            continue;
        }
        // settle: speed stays under STILL for SETTLE_RUN_MS, within CORR_MAX_MS
        let limit = (pend + CORR_MAX_MS).min(n);
        let mut run = 0;
        let mut cend = limit;
        let mut settled = false;
        let mut k = pend;
        while k < limit {
            if s[k] < STILL_DPS {
                run += 1;
                if run >= SETTLE_RUN_MS {
                    cend = k + 1 - SETTLE_RUN_MS;
                    settled = true;
                    break;
                }
            } else {
                run = 0;
            }
            k += 1;
        }
        let jend = cend.min(pend + CORR_JUDGE_MS).min(n);
        let cxv = b.px[jend] - b.px[pend];
        let cyv = b.py[jend] - b.py[pend];
        let ux = pxv / size;
        let uy = pyv / size;
        let along = cxv * ux + cyv * uy;
        let csize = (cxv * cxv + cyv * cyv).sqrt();
        // relative to where the target was (first stop + correction)
        let target_dist = (size + along).max(0.5 * size);
        let landing_pct = -along / target_dist * 100.0;
        // wobbles: direction changes along the flick axis during correction
        let mut wobbles = 0u32;
        let mut last_sign = 0i32;
        let mut kk = pend;
        while kk + 3 <= jend {
            let v = ((b.px[kk + 3] - b.px[kk]) * ux + (b.py[kk + 3] - b.py[kk]) * uy) / 0.003;
            if v.abs() > 20.0 {
                let sg = if v > 0.0 { 1 } else { -1 };
                if last_sign != 0 && sg != last_sign {
                    wobbles += 1;
                }
                last_sign = sg;
            }
            kk += 3;
        }
        let kind = if csize > 0.6 * size {
            FlickKind::Unclear
        } else if landing_pct > CLEAN_BAND {
            FlickKind::Over
        } else if landing_pct < -CLEAN_BAND {
            FlickKind::Under
        } else {
            FlickKind::Clean
        };
        flicks.push(Flick {
            t_start_ms: (b.t0_ms + st as i64) as f64,
            t_pend_ms: (b.t0_ms + pend as i64) as f64,
            t_cend_ms: (b.t0_ms + cend as i64) as f64,
            size_deg: size,
            dx_deg: pxv,
            dy_deg: pyv,
            peak_dps: s[peak],
            landing_pct,
            settle_ms: (cend - pend) as f64,
            settled,
            wobbles,
            kind,
            shot: false,
            aimed: false,
            ads: false,
        });
        last_end = if kind == FlickKind::Unclear { pend } else { cend };
        i = last_end.max(pend + 1);
    }
    flicks
}

/// Hand shake during slow, careful aim: the small back-and-forth left after
/// removing the intended movement (a 50 ms moving average).
fn shake(b: &Burst, acc: &mut (f64, f64, f64), mask: &dyn Fn(i64) -> bool) {
    let n = b.n();
    let w = 50usize; // +-50 ms trend window (one 10 Hz cycle): removes the intended movement, keeps 6-12 Hz shake
    if n < 2 * w + 300 {
        return;
    }
    // prefix sums of position for fast moving averages
    let mut cx = vec![0.0; n + 2];
    let mut cy = vec![0.0; n + 2];
    for k in 0..=n {
        cx[k + 1] = cx[k] + b.px[k];
        cy[k + 1] = cy[k] + b.py[k];
    }
    let mut k = w;
    while k + w < n {
        if b.speed[k] < 60.0 && b.speed[k] > 0.5 {
            let st = k;
            while k + w < n && b.speed[k] < 60.0 {
                k += 1;
            }
            let en = k;
            if en - st >= 2 * w + 100 {
                let mut prev_rv = 0.0f64;
                for t in st + w..en - w {
                    if !mask(b.t0_ms + t as i64) {
                        continue;
                    }
                    let ax = (cx[t + w + 1] - cx[t - w]) / (2 * w + 1) as f64;
                    let ay = (cy[t + w + 1] - cy[t - w]) / (2 * w + 1) as f64;
                    let rx = b.px[t] - ax;
                    let ry = b.py[t] - ay;
                    acc.0 += rx * rx + ry * ry;
                    acc.1 += 1.0;
                    if rx.abs() > 0.01 {
                        if (rx > 0.0) != (prev_rv > 0.0) && prev_rv != 0.0 {
                            acc.2 += 0.5;
                        }
                        prev_rv = rx;
                    }
                }
            }
        } else {
            k += 1;
        }
    }
}

pub fn analyze(evs_all: &[Ev], set: &Settings) -> Summary {
    let mut sm = Summary::default();
    if evs_all.is_empty() {
        sm.findings.push(Finding {
            level: Level::Info,
            title: "Nothing recorded".into(),
            text: "No mouse movement was recorded in this session.".into(),
        });
        return sm;
    }
    sm.duration_s = evs_all.last().unwrap().t_us.saturating_sub(evs_all[0].t_us) as f64 / 1e6;

    // main mouse = the one that moved most
    let mut counts = [0usize; 256];
    for e in evs_all {
        if e.moved() {
            counts[e.dev as usize] += 1;
        }
    }
    sm.devices = counts.iter().filter(|&&c| c > 0).count();
    sm.main_device = (0..256).max_by_key(|&i| counts[i]).unwrap_or(0) as u8;
    let dev_evs: Vec<Ev> = evs_all.iter().copied().filter(|e| e.dev == sm.main_device).collect();

    // ---------- signal quality (all movement of the main mouse) ----------
    let motion: Vec<&Ev> = dev_evs.iter().filter(|e| e.moved()).collect();
    sm.motion_events = motion.len();
    // the report rate shows when the mouse moves fast enough to report every poll
    let fast = |e: &Ev| (e.dx.unsigned_abs() as u32 + e.dy.unsigned_abs() as u32) >= 3;
    let mut ivals: Vec<f64> = Vec::new();
    for w in motion.windows(2) {
        let dt = w[1].t_us.saturating_sub(w[0].t_us) as f64;
        if dt < 50_000.0 && fast(w[0]) && fast(w[1]) {
            ivals.push(dt);
        }
    }
    let mut iv_sorted = ivals.clone();
    let med_iv = median(&mut iv_sorted).max(50.0);
    // a mouse reporting at N Hz usually shows the median interval at 1/N
    sm.poll_hz = 1e6 / med_iv;
    sm.poll_hz_nominal = snap_rate(sm.poll_hz);
    let nominal = 1e6 / sm.poll_hz_nominal;
    let mut steady = 0usize;
    let mut fast_pairs = 0usize;
    let mut hiccups = 0usize;
    for (idx, w) in motion.windows(2).enumerate() {
        let dt = w[1].t_us.saturating_sub(w[0].t_us) as f64;
        if dt >= 50_000.0 {
            continue;
        }
        let r = dt / nominal;
        let bin = if r < 0.5 { 0 } else if r < 0.9 { 1 } else if r < 1.1 { 2 } else if r < 1.5 { 3 } else if r < 2.5 { 4 } else { 5 };
        // only judge gaps while the mouse moves fast enough to report every poll
        let next_ok = motion.get(idx + 2).map(|e| fast(e)).unwrap_or(false);
        if fast(w[0]) && fast(w[1]) && next_ok {
            fast_pairs += 1;
            sm.interval_bins[bin] += 1;
            if (0.5..1.5).contains(&r) {
                steady += 1;
            }
            if r >= 2.5 {
                hiccups += 1;
            }
        }
    }
    if fast_pairs > 0 {
        sm.poll_steady_pct = steady as f64 * 100.0 / fast_pairs as f64;
        let fast_minutes = (fast_pairs as f64 * nominal / 6e7).max(1e-6);
        sm.hiccups_per_min = hiccups as f64 / fast_minutes;
    }
    // glitches: one report far bigger than its neighbours that the hand does
    // not follow through on (a real flick keeps going, a sensor spin-out doesn't)
    for i in 1..motion.len().saturating_sub(1) {
        let m = |e: &Ev| ((e.dx as f64).powi(2) + (e.dy as f64).powi(2)).sqrt();
        let (a, b, c) = (m(motion[i - 1]), m(motion[i]), m(motion[i + 1]));
        if b > 40.0 && b > 8.0 * a.max(1.0) && b > 8.0 * c.max(1.0) && motion[i + 1].t_us.saturating_sub(motion[i - 1].t_us) < 20_000 {
            let (ux, uy) = (motion[i].dx as f64 / b, motion[i].dy as f64 / b);
            let follow: f64 = motion[i + 1..(i + 6).min(motion.len())]
                .iter()
                .filter(|e| e.t_us.saturating_sub(motion[i].t_us) < 30_000)
                .map(|e| e.dx as f64 * ux + e.dy as f64 * uy)
                .sum();
            if follow < 0.2 * b {
                sm.glitches += 1;
            }
        }
    }
    // sensor noise: tiny +1/-1 alternations
    let mut small = 0usize;
    let mut alt = 0usize;
    let mut prev: Option<&Ev> = None;
    for e in &motion {
        let tiny = e.dx.unsigned_abs() <= 1 && e.dy.unsigned_abs() <= 1;
        if tiny {
            small += 1;
            if let Some(p) = prev {
                if p.dx.unsigned_abs() <= 1
                    && p.dy.unsigned_abs() <= 1
                    && (e.t_us.saturating_sub(p.t_us) as f64) < (3.0 * nominal).max(3000.0)
                    && ((e.dx != 0 && e.dx == -p.dx) || (e.dy != 0 && e.dy == -p.dy))
                {
                    alt += 1;
                }
            }
        }
        prev = Some(e);
    }
    sm.sensor_noise_samples = small;
    if small > 0 {
        sm.sensor_noise_pct = alt as f64 * 100.0 / small as f64;
    }

    // ---------- choose the aiming events ----------
    let any_focus = dev_evs.iter().any(|e| e.flags & rec::FOCUS != 0);
    let mut aim: Vec<Ev> = if any_focus {
        sm.used_focus_filter = true;
        dev_evs.iter().copied().filter(|e| e.flags & rec::FOCUS != 0).collect()
    } else {
        dev_evs.clone()
    };
    let hidden = aim.iter().filter(|e| e.moved() && e.flags & rec::CURSOR_VISIBLE == 0).count();
    let visible = aim.iter().filter(|e| e.moved() && e.flags & rec::CURSOR_VISIBLE != 0).count();
    if hidden > 1000 && visible > 0 {
        // pointer hidden = in a match; pointer shown = menus. Keep matches only.
        sm.used_cursor_filter = true;
        aim.retain(|e| e.flags & rec::CURSOR_VISIBLE == 0);
    }
    // A press belongs to the aiming when it started there. Its release is
    // looked up among all events: when a menu opens or the game loses the
    // front mid-press, the release is not an aiming event, and pairing the
    // press with a later one would make it look held for minutes.
    let kept = |e: &Ev| (!sm.used_focus_filter || e.flags & rec::FOCUS != 0) && (!sm.used_cursor_filter || e.flags & rec::CURSOR_VISIBLE == 0);
    let held = |down_flag: u8, up_flag: u8| -> Vec<(u64, u64)> {
        let mut v = Vec::new();
        let mut down: Option<(u64, bool)> = None;
        for e in &dev_evs {
            if e.flags & down_flag != 0 {
                down = Some((e.t_us, kept(e)));
            }
            if e.flags & up_flag != 0 {
                if let Some((d, true)) = down.take() {
                    v.push((d, e.t_us));
                }
            }
        }
        v
    };
    let shots = held(rec::L_DOWN, rec::L_UP); // (down_us, up_us)
    let ads_holds = held(rec::R_DOWN, rec::R_UP);

    sm.signal_throttled = set.background && sm.poll_hz_nominal <= 250.0;
    let dpc = set.deg_per_count();
    let win = ((2.0 * nominal / 1000.0).ceil() as usize).max(8);
    // ---------- buttons over time ----------
    // left held = firing (recoil control), right held = aiming down sights
    let to_ms = |v: &[(u64, u64)]| -> Vec<(i64, i64)> { v.iter().map(|&(d, u)| ((d / 1000) as i64, (u / 1000) as i64)).collect() };
    let l_iv = to_ms(&shots);
    let mut r_iv = to_ms(&ads_holds);
    let mut presses: Vec<i64> = Vec::new();
    let mut r_presses: Vec<i64> = Vec::new();
    for e in &aim {
        let t = (e.t_us / 1000) as i64;
        if e.flags & rec::L_DOWN != 0 {
            presses.push(t);
        }
        if e.flags & rec::R_DOWN != 0 {
            r_presses.push(t);
            sm.rclicks += 1;
        }
    }
    let inside = |iv: &Vec<(i64, i64)>, t: i64| -> bool {
        // intervals are in time order; binary search the last start <= t
        let k = iv.partition_point(|&(s, _)| s <= t);
        k > 0 && t <= iv[k - 1].1
    };

    // while aiming down sights the game turns slower by the ADS multiplier
    let ads_mult = set.ads.clamp(0.05, 5.0);
    if !set.right_ads {
        r_iv.clear();
        r_presses.clear();
    }
    let bursts = build_bursts(&aim, dpc, win, &|t| if inside(&r_iv, t) { ads_mult } else { 1.0 });
    sm.aim_time_s = bursts.iter().map(|b| b.n() as f64).sum::<f64>() / 1000.0;

    // ---------- flicks ----------
    let mut all_flicks: Vec<Flick> = Vec::new();
    let mut shake_hip = (0.0, 0.0, 0.0);
    let mut shake_ads = (0.0, 0.0, 0.0);
    for b in &bursts {
        all_flicks.extend(find_flicks(b));
        shake(b, &mut shake_hip, &|t| !inside(&l_iv, t) && !inside(&r_iv, t));
        shake(b, &mut shake_ads, &|t| !inside(&l_iv, t) && inside(&r_iv, t));
    }
    for f in all_flicks.iter_mut() {
        let pend = f.t_pend_ms as i64;
        let k = presses.partition_point(|&p| p < f.t_start_ms as i64);
        f.shot = presses.get(k).map(|&p| p <= pend + 600).unwrap_or(false);
        f.ads = inside(&r_iv, pend);
        let kr = r_presses.partition_point(|&p| p < f.t_start_ms as i64);
        let ads_after = r_presses.get(kr).map(|&p| p <= pend + 600).unwrap_or(false);
        f.aimed = f.shot || f.ads || ads_after;
    }
    let in_range = |f: &&Flick| f.kind != FlickKind::Unclear && f.size_deg <= FLICK_MAX_DEG;
    sm.n_big_turns = all_flicks.iter().filter(|f| f.kind != FlickKind::Unclear && f.size_deg > FLICK_MAX_DEG).count();
    sm.n_unclear = all_flicks.iter().filter(|f| f.kind == FlickKind::Unclear).count();
    sm.n_shot_flicks = all_flicks.iter().filter(in_range).filter(|f| f.shot).count();
    sm.n_aimed_flicks = all_flicks.iter().filter(in_range).filter(|f| f.aimed).count();
    sm.n_ads_only_flicks = all_flicks.iter().filter(in_range).filter(|f| f.aimed && !f.shot).count();
    sm.flick_basis_shots = sm.n_aimed_flicks >= 30;
    let basis: Vec<&Flick> = all_flicks.iter().filter(in_range).filter(|f| !sm.flick_basis_shots || f.aimed).collect();
    for f in &basis {
        match f.kind {
            FlickKind::Clean => sm.n_clean += 1,
            FlickKind::Over => sm.n_over += 1,
            FlickKind::Under => sm.n_under += 1,
            FlickKind::Unclear => {}
        }
        let l = f.landing_pct;
        let bin = if l < -40.0 { 0 } else if l < -25.0 { 1 } else if l < -CLEAN_BAND { 2 } else if l <= CLEAN_BAND { 3 } else if l <= 25.0 { 4 } else if l <= 40.0 { 5 } else { 6 };
        sm.landing_bins[bin] += 1;
    }
    let judged = basis.len() as f64;
    if judged > 0.0 {
        sm.over_pct = sm.n_over as f64 * 100.0 / judged;
        sm.under_pct = sm.n_under as f64 * 100.0 / judged;
        sm.clean_pct = sm.n_clean as f64 * 100.0 / judged;
        let mut l: Vec<f64> = basis.iter().map(|f| f.landing_pct).collect();
        sm.median_landing_pct = median(&mut l);
        let mut st: Vec<f64> = basis.iter().map(|f| f.settle_ms).collect();
        sm.median_settle_ms = median(&mut st);
        let mut sz: Vec<f64> = basis.iter().map(|f| f.size_deg).collect();
        sm.median_flick_deg = median(&mut sz);
        sm.wobble_avg = basis.iter().map(|f| f.wobbles as f64).sum::<f64>() / judged;
    }
    if shake_hip.1 > 0.0 {
        sm.shake_deg = 2.0 * (shake_hip.0 / shake_hip.1).sqrt();
        sm.shake_hz = shake_hip.2 / (shake_hip.1 / 1000.0);
        sm.shake_samples_ms = shake_hip.1;
        sm.shake_mm = sm.shake_deg * set.mm_per_deg();
    }
    if shake_ads.1 > 0.0 {
        sm.ads_shake_deg = 2.0 * (shake_ads.0 / shake_ads.1).sqrt();
        sm.ads_shake_mm = sm.ads_shake_deg * set.mm_per_deg() / ads_mult;
        sm.ads_samples_ms = shake_ads.1;
    }

    // ---------- shots ----------
    let speed_at = |t_ms: f64| -> f64 {
        let tm = t_ms as i64;
        let k = bursts.partition_point(|b| b.t0_ms <= tm);
        if k > 0 {
            let b = &bursts[k - 1];
            let idx = (tm - b.t0_ms) as usize;
            if idx < b.n() {
                return b.speed[idx];
            }
        }
        0.0
    };
    // displacement between two times (degrees), from raw events
    let disp = |t0_us: u64, t1_us: u64| -> f64 {
        let mut x = 0.0;
        let mut y = 0.0;
        let start = aim.partition_point(|e| e.t_us <= t0_us);
        for e in &aim[start..] {
            if e.t_us > t1_us {
                break;
            }
            let sc = if inside(&r_iv, (e.t_us / 1000) as i64) { dpc * ads_mult } else { dpc };
            x += e.dx as f64 * sc;
            y += e.dy as f64 * sc;
        }
        (x * x + y * y).sqrt()
    };
    sm.clicks = shots.len();
    let mut side_rates = Vec::new();
    // rounds: a held trigger fires one round every 60000/rpm ms
    let rpm = if set.rpm.is_finite() && set.rpm >= 30.0 { set.rpm.min(2000.0) } else { 0.0 };
    let fix_end = |f: &Flick| f.t_cend_ms.min(f.t_pend_ms + CORR_JUDGE_MS as f64);
    let max_flick_ms = all_flicks.iter().map(|f| (fix_end(f) - f.t_start_ms).max(0.0)).fold(0.0f64, f64::max);
    let flick_window = |tm: f64| -> &[Flick] {
        let lo = all_flicks.partition_point(|f| f.t_start_ms < tm - max_flick_ms);
        let hi = all_flicks.partition_point(|f| f.t_start_ms <= tm);
        &all_flicks[lo..hi]
    };
    let in_flick = |t: f64| flick_window(t).iter().any(|f| t >= f.t_start_ms && t < f.t_pend_ms);
    for &(d, u) in &shots {
        let held = u.saturating_sub(d) as f64 / 1000.0;
        let n = rounds_in_hold(held, rpm);
        let gap = if rpm > 0.0 { 60000.0 / rpm } else { 0.0 };
        for k in 0..n {
            let t = d as f64 / 1000.0 + k as f64 * gap;
            sm.rounds += 1;
            if in_flick(t) || speed_at(t) > FLICK_PEAK_DPS {
                sm.rounds_moving += 1;
            }
        }
    }
    for (idx, &(d, u)) in shots.iter().enumerate() {
        let tm = d as f64 / 1000.0;
        let held = u.saturating_sub(d) as f64 / 1000.0;
        if held < 200.0 {
            sm.taps += 1;
        } else {
            sm.holds += 1;
            // side-to-side wobble while spraying
            let mut path = 0.0;
            let mut net = 0.0;
            let start = aim.partition_point(|e| e.t_us <= d);
            for e in &aim[start..] {
                if e.t_us > u {
                    break;
                }
                let sc = if inside(&r_iv, (e.t_us / 1000) as i64) { dpc * ads_mult } else { dpc };
                path += (e.dx as f64 * sc).abs();
                net += e.dx as f64 * sc;
            }
            side_rates.push((path - net.abs()) / (held / 1000.0));
        }
        let ctx = if let Some(f) = flick_window(tm).iter().find(|f| tm >= f.t_start_ms && tm < fix_end(f)) {
            if tm < f.t_pend_ms {
                ClickCtx::Flicking
            } else if speed_at(tm) < ON_DPS {
                ClickCtx::Settled
            } else {
                ClickCtx::Correcting
            }
        } else {
            let sp = speed_at(tm);
            if sp < ON_DPS {
                ClickCtx::Settled
            } else if sp > FLICK_PEAK_DPS {
                ClickCtx::Flicking
            } else {
                ClickCtx::Tracking
            }
        };
        sm.click_ctx[ctx as usize] += 1;
        if ctx == ClickCtx::Correcting && held < 200.0 {
            sm.correcting_taps += 1;
        }
        // re-aim after a tap: small correction, then another shot soon after
        if held < 200.0 {
            if let Some(&(d2, _)) = shots.get(idx + 1) {
                let gap = d2.saturating_sub(d) as f64 / 1000.0;
                if (80.0..=700.0).contains(&gap) {
                    let mv = disp(u, d2);
                    if (0.25..=6.0).contains(&mv) {
                        sm.reaims += 1;
                    }
                }
            }
        }
    }
    if sm.clicks > 0 {
        // a held trigger starts while you are still pulling onto the target and
        // controlling recoil, so only taps count when "still correcting"
        sm.moving_shot_pct = (sm.click_ctx[ClickCtx::Flicking as usize] + sm.correcting_taps) as f64 * 100.0 / sm.clicks as f64;
    }
    if sm.taps > 0 {
        sm.reaim_pct = sm.reaims as f64 * 100.0 / sm.taps as f64;
    }
    if sm.clicks > 0 {
        let flick_shots = sm.click_ctx[ClickCtx::Flicking as usize] as f64;
        let est = sm.reaims as f64 + 0.6 * flick_shots + 0.3 * sm.correcting_taps as f64;
        sm.probable_miss_pct = (est * 100.0 / sm.clicks as f64).min(100.0);
    }
    if sm.rounds > 0 {
        sm.rounds_moving_pct = sm.rounds_moving as f64 * 100.0 / sm.rounds as f64;
        // re-aims and correcting taps are single shots; moving rounds miss often
        let est = sm.reaims as f64 + 0.3 * sm.correcting_taps as f64 + 0.6 * sm.rounds_moving as f64;
        sm.round_miss_pct = (est * 100.0 / sm.rounds as f64).min(100.0);
    }
    sm.spray_side_dps = median(&mut side_rates);

    sm.flicks = all_flicks;
    sm.findings = verdicts(&sm, set);
    sm
}

fn f0(x: f64) -> String {
    format!("{:.0}", x)
}

pub fn verdicts(sm: &Summary, set: &Settings) -> Vec<Finding> {
    let mut v = Vec::new();
    let judged = sm.n_clean + sm.n_over + sm.n_under;
    let enough_flicks = judged >= 40;

    if sm.motion_events < 2000 {
        v.push(Finding {
            level: Level::Info,
            title: "Short session".into(),
            text: "There is not much movement in this recording yet. Play at least 10 to 15 minutes for findings you can trust.".into(),
        });
    }

    // signal
    if sm.motion_events >= 2000 && sm.signal_throttled {
        if set.checked_hz >= 400.0 {
            v.push(Finding {
                level: if set.checked_steady >= 92.0 { Level::Good } else { Level::Watch },
                title: format!("Your mouse reports {} times a second", f0(snap_rate(set.checked_hz))),
                text: format!(
                    "The mouse check measured about {} Hz with {}% of reports on time. During play Windows hands Aim Lens the mouse in bundles of about 125 a second (it does that to every program in the background, to keep games smooth), so the signal numbers below come from Windows, not your mouse. The game itself gets every report.",
                    f0(snap_rate(set.checked_hz)), f0(set.checked_steady)
                ),
            });
        } else if set.checked_hz > 0.0 {
            v.push(Finding {
                level: Level::Problem,
                title: format!("Your mouse only reports {} times a second", f0(snap_rate(set.checked_hz))),
                text: format!(
                    "The mouse check measured about {} Hz. On a fast screen (240 Hz) the crosshair then can't move smoothly on every frame, which can look and feel juddery. Set the polling rate (sometimes called report rate) to 1000 Hz in your mouse software, then run the mouse check again.",
                    f0(set.checked_hz)
                ),
            });
        } else {
            v.push(Finding {
                level: Level::Info,
                title: "Run the mouse check once".into(),
                text: "During play Windows hands Aim Lens the mouse in bundles of about 125 a second (it does that to every program in the background, to keep games smooth), so this recording can't tell how often your mouse really reports. The game gets every report. Click Check mouse in Aim Lens and move the mouse for 5 seconds: if it says 125 Hz, that alone can make aim feel juddery on a 240 Hz screen.".into(),
            });
        }
    } else if sm.motion_events >= 2000 {
        if sm.hiccups_per_min > 30.0 || sm.poll_steady_pct < 80.0 {
            v.push(Finding {
                level: Level::Problem,
                title: "The mouse signal is uneven".into(),
                text: format!(
                    "Your mouse should send a report about every {:.2} ms ({} Hz). Only {}% of reports arrived on time, with {} longer gaps per minute of fast movement. Gaps like these make aim feel jumpy whatever your sensitivity. Try another USB port on the back of the PC (not a hub or the front panel), keep a wireless dongle close to the mouse, and if you use 4000 or 8000 Hz, test 1000 or 2000 Hz.",
                    1000.0 / sm.poll_hz_nominal, f0(sm.poll_hz_nominal), f0(sm.poll_steady_pct), f0(sm.hiccups_per_min)
                ),
            });
        } else if sm.hiccups_per_min > 8.0 || sm.poll_steady_pct < 92.0 {
            v.push(Finding {
                level: Level::Watch,
                title: "The mouse signal has some small gaps".into(),
                text: format!(
                    "{}% of reports arrived on time at about {} Hz, with {} longer gaps per minute of fast movement. That is usually fine, but if aim feels jumpy, try another USB port and keep a wireless dongle close.",
                    f0(sm.poll_steady_pct), f0(sm.poll_hz_nominal), f0(sm.hiccups_per_min)
                ),
            });
        } else {
            v.push(Finding {
                level: Level::Good,
                title: "The mouse signal is steady".into(),
                text: format!("About {} Hz, and {}% of reports arrived on time. The judder isn't coming from the mouse connection.", f0(sm.poll_hz_nominal), f0(sm.poll_steady_pct)),
            });
        }
        if sm.glitches >= 3 {
            v.push(Finding {
                level: Level::Problem,
                title: "The sensor jumped on its own".into(),
                text: format!("{} times the mouse reported a sudden big jump between two small moves. That usually comes from dust on the sensor, a worn or shiny mouse pad, or lifting the mouse. Clean the sensor and check the pad.", sm.glitches),
            });
        }
        if sm.sensor_noise_samples >= 300 && sm.sensor_noise_pct > 30.0 {
            v.push(Finding {
                level: Level::Watch,
                title: "The sensor flickers back and forth".into(),
                text: format!("{}% of the tiny moves were one-count back-and-forth steps. That is sensor noise, not your hand. Clean the sensor, try another pad, or lower the lift-off distance in the mouse software.", f0(sm.sensor_noise_pct)),
            });
        }
    }

    // flicks
    let what = if sm.flick_basis_shots { "aimed flicks (followed by a shot or by aiming down sights)" } else { "flicks" };
    if enough_flicks {
        let lower = |pct: f64| sens_text(set.sens * (1.0 - pct / 100.0));
        let higher = |pct: f64| sens_text(set.sens * (1.0 + pct / 100.0));
        if sm.over_pct >= 35.0 && sm.over_pct > sm.under_pct {
            v.push(Finding {
                level: Level::Problem,
                title: "You often flick past the target".into(),
                text: format!(
                    "In {}% of your {} the first stop went past the target and you had to come back (typical miss: {:.0}% past). That is the classic sign of a sensitivity a bit too high. Try {} instead of {} (10% lower) for a few sessions and compare.",
                    f0(sm.over_pct), what, sm.median_landing_pct.max(CLEAN_BAND), lower(10.0), sens_text(set.sens)
                ),
            });
        } else if sm.under_pct >= 60.0 && sm.median_landing_pct < -15.0 {
            v.push(Finding {
                level: Level::Problem,
                title: "You often stop short of the target".into(),
                text: format!(
                    "In {}% of your {} the first stop fell short and you needed a second push (typical: {:.0}% short). That usually means the sensitivity is a bit low, or the arm runs out of room. Try {} instead of {} (10% higher) and compare.",
                    f0(sm.under_pct), what, -sm.median_landing_pct, higher(10.0), sens_text(set.sens)
                ),
            });
        } else if sm.over_pct >= 22.0 && sm.over_pct > sm.under_pct {
            v.push(Finding {
                level: Level::Watch,
                title: "Some flicks go past the target".into(),
                text: format!("{}% of your {} went past the target first. Not alarming, but if it feels floaty, a 5% lower sensitivity ({}) is worth a test.", f0(sm.over_pct), what, lower(5.0)),
            });
        } else {
            v.push(Finding {
                level: Level::Good,
                title: "Your flicks land well".into(),
                text: format!("Of your {}, {}% landed close on the first try, {}% went past and {}% stopped short. Stopping a little short is normal for people. Nothing here points to a wrong sensitivity.", what, f0(sm.clean_pct), f0(sm.over_pct), f0(sm.under_pct)),
            });
        }
        if sm.wobble_avg > 1.5 {
            v.push(Finding {
                level: Level::Watch,
                title: "You correct back and forth after flicks".into(),
                text: format!("After a flick you change direction {:.1} times on average before settling (median {} ms). Zig-zag corrections usually mean the crosshair moves too much for small hand moves, so a slightly lower sensitivity often helps.", sm.wobble_avg, f0(sm.median_settle_ms)),
            });
        }
    } else if sm.motion_events >= 2000 {
        v.push(Finding {
            level: Level::Info,
            title: "Not enough flicks yet".into(),
            text: format!("Only {} clear flicks were found, and the flick findings need at least 40. Record a longer session.", judged),
        });
    }

    // steadiness
    if sm.shake_samples_ms > 3000.0 {
        let head_pct = sm.shake_deg / HEAD_30M_DEG * 100.0;
        if head_pct > 60.0 {
            v.push(Finding {
                level: Level::Problem,
                title: "The crosshair wobbles during slow hip-fire aim".into(),
                text: format!("When you aim slowly without aiming down sights or firing, your hand wobbles about {:.2} mm, and at your sensitivity that moves the crosshair about {:.2}°, which is {}% of a head at 30 m. The wobble comes from the hand, so the crosshair part shrinks with sensitivity: 10% lower sensitivity makes it 10% smaller. Resting the forearm on the desk also helps.", sm.shake_mm, sm.shake_deg, f0(head_pct)),
            });
        } else if head_pct > 35.0 {
            v.push(Finding {
                level: Level::Watch,
                title: "A little crosshair wobble".into(),
                text: format!("In slow hip-fire aim your hand wobbles about {:.2} mm, which moves the crosshair about {:.2}° ({}% of a head at 30 m). Fine up close, noticeable at long range.", sm.shake_mm, sm.shake_deg, f0(head_pct)),
            });
        } else {
            v.push(Finding {
                level: Level::Good,
                title: "Your slow aim is steady".into(),
                text: format!("In slow hip-fire aim your hand wobbles about {:.2} mm, which moves the crosshair only about {:.2}° ({}% of a head at 30 m).", sm.shake_mm, sm.shake_deg, f0(head_pct)),
            });
        }
    }

    // shots
    if sm.clicks >= 30 {
        if sm.moving_shot_pct > 30.0 {
            v.push(Finding {
                level: Level::Watch,
                title: "Many shots fired before the crosshair stopped".into(),
                text: format!("{}% of the times you pressed fire, the crosshair was still flicking fast, or (for single shots) still correcting. That is a timing habit, not your settings: those shots often miss. Practising a short pause on target helps more than changing sensitivity.", f0(sm.moving_shot_pct)),
            });
        }
        if sm.taps >= 20 && sm.reaim_pct > 25.0 {
            v.push(Finding {
                level: Level::Watch,
                title: "Often a quick fix-up after a shot".into(),
                text: format!("After {}% of single shots you nudged the aim slightly and fired again. That pattern usually means the first shot missed.", f0(sm.reaim_pct)),
            });
        }
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::synth;

    fn run(p: synth::Profile) -> Summary {
        let set = Settings::new(800.0, 6.0, 100.0);
        let evs = synth::session(&p, &set, 600.0, 7);
        analyze(&evs, &set)
    }
    fn titles(s: &Summary) -> String {
        s.findings.iter().map(|f| format!("{:?}: {}", f.level, f.title)).collect::<Vec<_>>().join(" | ")
    }

    fn ev(ms: u64, dx: i16, flags: u8) -> Ev {
        Ev { t_us: ms * 1000, dx, dy: 0, flags: flags | rec::FOCUS, dev: 0 }
    }
    #[test]
    fn a_lost_release_is_not_a_long_spray() {
        assert_eq!(rounds_in_hold(1000.0, 0.0), 1);
        assert_eq!(rounds_in_hold(50.0, 600.0), 1);
        assert_eq!(rounds_in_hold(1000.0, 600.0), 11);
        // the game loses the front mid-spray, then a click minutes later is
        // released in the game: that isn't a spray lasting minutes
        let evs = [
            ev(100, 1, 0),
            ev(4000, 0, rec::L_DOWN),
            Ev { flags: rec::L_UP, ..ev(4500, 0, 0) },
            Ev { flags: rec::L_DOWN, ..ev(200_000, 0, 0) },
            ev(200_080, 0, rec::L_UP),
        ];
        let mut set = Settings::new(800.0, 6.0, 100.0);
        set.rpm = 600.0;
        let s = analyze(&evs, &set);
        assert_eq!((s.clicks, s.rounds), (1, 6));
    }
    #[test]
    fn spray_wobble_uses_the_ads_multiplier() {
        let mut evs = vec![ev(0, 1, 0)];
        for (r_down, t0) in [(true, 1000u64), (false, 5000)] {
            if r_down {
                evs.push(ev(t0 - 100, 0, rec::R_DOWN));
            }
            evs.push(ev(t0, 0, rec::L_DOWN));
            for k in 1..100u64 {
                evs.push(ev(t0 + k * 10, if k % 2 == 0 { 5 } else { -5 }, 0));
            }
            evs.push(ev(t0 + 1000, 0, rec::L_UP));
            if r_down {
                evs.push(ev(t0 + 1100, 0, rec::R_UP));
            }
        }
        let mut set = Settings::new(800.0, 6.0, 100.0);
        let whole = analyze(&evs, &set).spray_side_dps;
        set.ads = 0.5;
        // one of the two sprays is aimed down sights: their middle is 75 %
        let half = analyze(&evs, &set).spray_side_dps;
        assert!((half / whole - 0.75).abs() < 1e-6, "{half} {whole}");
    }
    #[test]
    fn debug_all() {
        for p in [synth::Profile::good(), synth::Profile::high_sens(), synth::Profile::low_sens(), synth::Profile::shaky()] {
            let s = run(p.clone());
            for f in s.flicks.iter().take(0) { eprintln!("  t {:.0}-{:.0} size {:.1} land {:.1} settle {:.0} {:?}", f.t_start_ms, f.t_pend_ms, f.size_deg, f.landing_pct, f.settle_ms, f.kind); }
            eprintln!("{}: flicks {} clean {} over {} under {} unclear {} med_land {:.1} settle {:.0} bins {:?} ivbins {:?} hic {:.1} shake {:.3} hz {:.1}", p.name, s.flicks.len(), s.n_clean, s.n_over, s.n_under, s.n_unclear, s.median_landing_pct, s.median_settle_ms, s.landing_bins, s.interval_bins, s.hiccups_per_min, s.shake_deg, s.shake_hz);
        }
    }
    #[test]
    fn background_125hz() {
        let mut p = synth::Profile::high_sens();
        p.poll_hz = 125.0;
        let mut set = Settings::new(800.0, 6.0, 100.0);
        set.background = true;
        let evs = synth::session(&p, &set, 600.0, 7);
        let s = analyze(&evs, &set);
        eprintln!("bg125 none: {}", titles(&s));
        assert!(s.findings.iter().any(|f| f.title.contains("mouse check")));
        assert!(s.findings.iter().any(|f| f.title.contains("flick past")), "{}", titles(&s));
        set.checked_hz = 1000.0;
        set.checked_steady = 99.0;
        let s = analyze(&evs, &set);
        assert!(s.findings.iter().any(|f| f.title.contains("1000 times")), "{}", titles(&s));
        set.checked_hz = 125.0;
        let s = analyze(&evs, &set);
        assert!(s.findings.iter().any(|f| f.title.contains("only reports 125")), "{}", titles(&s));
    }
    #[test]
    fn good_player() {
        let s = run(synth::Profile::good());
        eprintln!("good: over {:.0} under {:.0} clean {:.0} hz {:.0} steady {:.0} shake {:.3} => {}", s.over_pct, s.under_pct, s.clean_pct, s.poll_hz_nominal, s.poll_steady_pct, s.shake_deg, titles(&s));
        assert_eq!(s.poll_hz_nominal, 1000.0);
        assert!(s.over_pct < 22.0, "over {}", s.over_pct);
        assert!(!s.findings.iter().any(|f| f.level == Level::Problem), "{}", titles(&s));
    }
    #[test]
    fn ads_flicks_count_as_aimed() {
        // the same player, but every click is an aim-down-sights press instead of a shot
        let set = Settings::new(800.0, 6.0, 100.0);
        let mut evs = synth::session(&synth::Profile::high_sens(), &set, 900.0, 11);
        for e in evs.iter_mut() {
            let l = e.flags & (rec::L_DOWN | rec::L_UP);
            e.flags &= !(rec::L_DOWN | rec::L_UP);
            if l & rec::L_DOWN != 0 {
                e.flags |= rec::R_DOWN;
            }
            if l & rec::L_UP != 0 {
                e.flags |= rec::R_UP;
            }
        }
        let s = analyze(&evs, &set);
        assert_eq!(s.n_shot_flicks, 0);
        assert!(s.n_aimed_flicks >= 30 && s.flick_basis_shots, "{}", s.n_aimed_flicks);
        assert_eq!(s.n_ads_only_flicks, s.n_aimed_flicks);
        assert!(s.findings.iter().any(|f| f.title.contains("flick past")), "{}", titles(&s));
        // a game where the right button isn't ADS: those flicks aren't aimed
        let set2 = Settings { right_ads: false, ..set };
        let s2 = analyze(&evs, &set2);
        assert_eq!(s2.n_aimed_flicks, 0);
        assert!(!s2.flick_basis_shots);
    }
    #[test]
    fn held_trigger_counts_rounds() {
        // a 1-second hold at 600 rounds per minute is 11 rounds (one at the press, then every 100 ms)
        let mut set = Settings::new(800.0, 6.0, 100.0);
        let mut evs = Vec::new();
        let mut t = 0u64;
        for i in 0..4000u64 {
            t += 1000;
            evs.push(Ev { t_us: t, dx: if i % 2 == 0 { 1 } else { -1 }, dy: 0, flags: rec::FOCUS, dev: 0 });
        }
        evs.push(Ev { t_us: 1_000_000, dx: 0, dy: 0, flags: rec::FOCUS | rec::L_DOWN, dev: 0 });
        evs.push(Ev { t_us: 2_000_000, dx: 0, dy: 0, flags: rec::FOCUS | rec::L_UP, dev: 0 });
        evs.push(Ev { t_us: 3_000_000, dx: 0, dy: 0, flags: rec::FOCUS | rec::L_DOWN, dev: 0 });
        evs.push(Ev { t_us: 3_050_000, dx: 0, dy: 0, flags: rec::FOCUS | rec::L_UP, dev: 0 });
        evs.sort_by_key(|e| e.t_us);
        set.rpm = 600.0;
        let s = analyze(&evs, &set);
        assert_eq!(s.clicks, 2);
        assert_eq!(s.rounds, 12, "{}", s.rounds);
        set.rpm = 0.0;
        let s = analyze(&evs, &set);
        assert_eq!(s.rounds, 2);
    }
    #[test]
    fn high_sens_overshoots() {
        let s = run(synth::Profile::high_sens());
        eprintln!("high: over {:.0} => {}", s.over_pct, titles(&s));
        assert!(s.findings.iter().any(|f| f.title.contains("flick past")), "{}", titles(&s));
    }
    #[test]
    fn low_sens_undershoots() {
        let s = run(synth::Profile::low_sens());
        eprintln!("low: under {:.0} med {:.0} => {}", s.under_pct, s.median_landing_pct, titles(&s));
        assert!(s.findings.iter().any(|f| f.title.contains("stop short")), "{}", titles(&s));
    }
    #[test]
    fn bad_signal() {
        let s = run(synth::Profile::bad_signal());
        eprintln!("signal: steady {:.0} hiccups {:.0} => {}", s.poll_steady_pct, s.hiccups_per_min, titles(&s));
        assert!(s.findings.iter().any(|f| f.title.contains("signal is uneven")), "{}", titles(&s));
    }
    #[test]
    fn shaky() {
        let s = run(synth::Profile::shaky());
        eprintln!("shaky: shake {:.3} => {}", s.shake_deg, titles(&s));
        assert!(s.findings.iter().any(|f| f.title.contains("wobbles")), "{}", titles(&s));
    }
    #[test]
    fn noisy_sensor() {
        let s = run(synth::Profile::noisy_sensor());
        eprintln!("sensor: noise {:.0} glitches {} => {}", s.sensor_noise_pct, s.glitches, titles(&s));
        assert!(s.findings.iter().any(|f| f.title.contains("jumped") || f.title.contains("flickers")), "{}", titles(&s));
    }
    #[test]
    fn trigger_happy() {
        let s = run(synth::Profile::trigger_happy());
        eprintln!("trigger: moving {:.0} reaim {:.0} => {}", s.moving_shot_pct, s.reaim_pct, titles(&s));
        assert!(s.findings.iter().any(|f| f.title.contains("before the crosshair")), "{}", titles(&s));
    }
    #[test]
    fn i16_min_delta_is_safe() {
        // i16::MIN (-32768) must not panic in .abs() or be counted as a tiny 1-count move
        let evs = [
            Ev { t_us: 1000, dx: i16::MIN, dy: 0, flags: rec::FOCUS, dev: 0 },
            Ev { t_us: 2000, dx: 0, dy: i16::MIN, flags: rec::FOCUS, dev: 0 },
            Ev { t_us: 3000, dx: 1, dy: 0, flags: rec::FOCUS, dev: 0 },
            Ev { t_us: 4000, dx: -1, dy: 0, flags: rec::FOCUS, dev: 0 },
        ];
        let set = Settings::new(800.0, 6.0, 100.0);
        let s = analyze(&evs, &set);
        assert_eq!(s.sensor_noise_samples, 2);
        assert!((s.sensor_noise_pct - 50.0).abs() < 1e-6);
    }
}
