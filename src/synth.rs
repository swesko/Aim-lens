//! Simulated players, used to test the analysis without a real mouse.
//! `AimLens.exe --demo` also uses it to show what a report looks like.

use crate::analysis::Settings;
use crate::rec::{self, Ev};

pub struct Rng(u64);
impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng(seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407) | 1)
    }
    pub fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    pub fn f(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
    pub fn range(&mut self, a: f64, b: f64) -> f64 {
        a + (b - a) * self.f()
    }
    pub fn normal(&mut self) -> f64 {
        let u1 = self.f().max(1e-12);
        let u2 = self.f();
        (-2.0 * u1.ln()).sqrt() * (std::f64::consts::TAU * u2).cos()
    }
}

#[derive(Clone, Debug)]
pub struct Profile {
    pub name: &'static str,
    pub poll_hz: f64,
    pub drop_p: f64,
    pub jitter: f64,
    pub over_bias: f64,
    pub over_sd: f64,
    pub tremor_deg: f64,
    pub noise_p: f64,
    pub glitch_p: f64,
    pub early_shot_p: f64,
    pub reaim_p: f64,
}

impl Profile {
    pub fn good() -> Profile {
        Profile { name: "good", poll_hz: 1000.0, drop_p: 0.0, jitter: 0.05, over_bias: -0.05, over_sd: 0.05, tremor_deg: 0.03, noise_p: 0.0, glitch_p: 0.0, early_shot_p: 0.08, reaim_p: 0.08 }
    }
    pub fn high_sens() -> Profile {
        Profile { name: "high_sens", over_bias: 0.2, over_sd: 0.08, tremor_deg: 0.06, ..Profile::good() }
    }
    pub fn low_sens() -> Profile {
        Profile { name: "low_sens", over_bias: -0.3, over_sd: 0.06, ..Profile::good() }
    }
    pub fn bad_signal() -> Profile {
        Profile { name: "bad_signal", drop_p: 0.06, jitter: 0.15, ..Profile::good() }
    }
    pub fn shaky() -> Profile {
        Profile { name: "shaky", tremor_deg: 0.18, ..Profile::good() }
    }
    pub fn noisy_sensor() -> Profile {
        Profile { name: "noisy_sensor", noise_p: 0.03, glitch_p: 0.0004, ..Profile::good() }
    }
    pub fn trigger_happy() -> Profile {
        Profile { name: "trigger_happy", early_shot_p: 0.55, reaim_p: 0.35, ..Profile::good() }
    }
}

struct Move {
    t0: f64,
    t1: f64,
    from: (f64, f64),
    to: (f64, f64),
}

fn minjerk(tau: f64) -> f64 {
    let t = tau.clamp(0.0, 1.0);
    t * t * t * (10.0 - 15.0 * t + 6.0 * t * t)
}

/// A simulated session of `secs` seconds. Positions are aim angles in degrees.
pub fn session(p: &Profile, set: &Settings, secs: f64, seed: u64) -> Vec<Ev> {
    let mut r = Rng::new(seed);
    let mut moves: Vec<Move> = Vec::new();
    let mut buttons: Vec<(f64, u8)> = Vec::new(); // (ms, flag)
    let mut t = 100.0f64;
    let mut pos = (0.0f64, 0.0f64);
    let end = secs * 1000.0;
    while t < end - 3000.0 {
        // slow aim / tracking
        let dur = r.range(300.0, 1200.0);
        let d = r.range(0.3, 2.5);
        let a = r.range(0.0, std::f64::consts::TAU);
        let to = (pos.0 + d * a.cos(), pos.1 + d * a.sin());
        moves.push(Move { t0: t, t1: t + dur, from: pos, to });
        pos = to;
        t += dur + r.range(0.0, 100.0);
        // flick to a target
        let dist = r.range(5.0, 45.0);
        let ang = r.range(0.0, std::f64::consts::TAU);
        let (ux, uy) = (ang.cos(), ang.sin());
        let target = (pos.0 + dist * ux, pos.1 + dist * uy);
        let gain = 1.0 + p.over_bias + p.over_sd * r.normal();
        let perp = 0.03 * dist * r.normal();
        let first = (pos.0 + gain * dist * ux - perp * uy, pos.1 + gain * dist * uy + perp * ux);
        let tp = 90.0 + 2.5 * dist;
        moves.push(Move { t0: t, t1: t + tp, from: pos, to: first });
        let primary_end = t + tp;
        let gap = r.range(25.0, 50.0);
        let tc = r.range(110.0, 170.0);
        moves.push(Move { t0: primary_end + gap, t1: primary_end + gap + tc, from: first, to: target });
        pos = target;
        let corr_end = primary_end + gap + tc;
        // the shot
        let shot_t = if r.f() < p.early_shot_p { primary_end - r.range(10.0, 60.0) } else { corr_end + r.range(50.0, 160.0) };
        let spray = r.f() < 0.25;
        if spray {
            let hold = r.range(600.0, 1400.0);
            buttons.push((shot_t, rec::L_DOWN));
            buttons.push((shot_t + hold, rec::L_UP));
            // recoil pull-down
            let to = (pos.0 + r.range(-0.3, 0.3), pos.1 - r.range(1.0, 3.0));
            let s0 = shot_t.max(corr_end) + 20.0;
            moves.push(Move { t0: s0, t1: shot_t + hold, from: pos, to });
            pos = to;
            t = shot_t + hold + r.range(100.0, 300.0);
        } else {
            let tap = r.range(60.0, 120.0);
            buttons.push((shot_t, rec::L_DOWN));
            buttons.push((shot_t + tap, rec::L_UP));
            t = shot_t.max(corr_end) + tap + 40.0;
            if r.f() < p.reaim_p {
                let d = r.range(0.6, 2.5);
                let a = r.range(0.0, std::f64::consts::TAU);
                let to = (pos.0 + d * a.cos(), pos.1 + d * a.sin());
                moves.push(Move { t0: t, t1: t + 120.0, from: pos, to });
                pos = to;
                let t2 = t + 120.0 + r.range(40.0, 120.0);
                buttons.push((t2, rec::L_DOWN));
                buttons.push((t2 + r.range(60.0, 110.0), rec::L_UP));
                t = t2 + 200.0;
            }
            t += r.range(100.0, 400.0);
        }
    }
    moves.sort_by(|a, b| a.t0.partial_cmp(&b.t0).unwrap());
    if std::env::var("SYNTH_DEBUG").is_ok() {
        for m in moves.iter().take(14) {
            let d = ((m.to.0 - m.from.0).powi(2) + (m.to.1 - m.from.1).powi(2)).sqrt();
            eprintln!("move t0 {:.0} t1 {:.0} dist {:.1}", m.t0, m.t1, d);
        }
    }

    // sample positions at the mouse's report times
    let dpc = set.deg_per_count();
    let period = 1000.0 / p.poll_hz;
    let (f1, f2) = (r.range(7.0, 11.0), r.range(7.0, 11.0));
    let (ph1, ph2) = (r.range(0.0, std::f64::consts::TAU), r.range(0.0, std::f64::consts::TAU));
    let mut evs: Vec<Ev> = Vec::new();
    let mut mi = 0usize;
    let mut base = (0.0f64, 0.0f64);
    let mut sent = (0i64, 0i64); // counts already reported
    let mut k = 0u64;
    let mut pending_alt: i16 = 0;
    loop {
        let mut tk = k as f64 * period + p.jitter * period * (r.f() - 0.5) * 2.0;
        k += 1;
        if tk > end {
            break;
        }
        if tk < 0.0 {
            tk = 0.0;
        }
        while mi < moves.len() && moves[mi].t1 <= tk {
            base = moves[mi].to;
            mi += 1;
        }
        let mut cur = base;
        // moves may overlap a little (recoil starts while correcting): blend the active ones
        let mut j = mi;
        while j < moves.len() && moves[j].t0 <= tk {
            let m = &moves[j];
            let s = minjerk((tk - m.t0) / (m.t1 - m.t0));
            cur = (m.from.0 + (m.to.0 - m.from.0) * s, m.from.1 + (m.to.1 - m.from.1) * s);
            j += 1;
        }
        let tr = (p.tremor_deg * (std::f64::consts::TAU * f1 * tk / 1000.0 + ph1).sin(), p.tremor_deg * (std::f64::consts::TAU * f2 * tk / 1000.0 + ph2).cos());
        let x = cur.0 + tr.0;
        let y = cur.1 + tr.1;
        let cx = (x / dpc).floor() as i64;
        let cy = (y / dpc).floor() as i64;
        if p.drop_p > 0.0 && r.f() < p.drop_p {
            continue; // report lost: its counts arrive with the next one
        }
        let mut dx = (cx - sent.0) as i16;
        let dy_aim = (cy - sent.1) as i16;
        let mut dy = -dy_aim; // screen y grows downward
        sent = (cx, cy);
        let t_us = (tk * 1000.0) as u64;
        if dx == 0 && dy == 0 {
            if pending_alt != 0 {
                evs.push(Ev { t_us, dx: pending_alt, dy: 0, flags: rec::FOCUS, dev: 0 });
                pending_alt = 0;
            } else if p.noise_p > 0.0 && r.f() < p.noise_p {
                evs.push(Ev { t_us, dx: 1, dy: 0, flags: rec::FOCUS, dev: 0 });
                pending_alt = -1;
            }
            continue;
        }
        if p.glitch_p > 0.0 && r.f() < p.glitch_p {
            dx += 120;
            dy -= 60;
            // the jump is undone a moment later
            evs.push(Ev { t_us, dx, dy, flags: rec::FOCUS, dev: 0 });
            evs.push(Ev { t_us: t_us + (period * 1000.0) as u64, dx: -120, dy: 60, flags: rec::FOCUS, dev: 0 });
            continue;
        }
        evs.push(Ev { t_us, dx, dy, flags: rec::FOCUS, dev: 0 });
    }
    for (ms, fl) in buttons {
        evs.push(Ev { t_us: (ms * 1000.0) as u64, dx: 0, dy: 0, flags: fl | rec::FOCUS, dev: 0 });
    }
    evs.sort_by_key(|e| e.t_us);
    // a second, idle device (keyboard-mouse combos, touchpads) to test device choice
    evs.push(Ev { t_us: evs.last().map(|e| e.t_us + 1).unwrap_or(0), dx: 1, dy: 0, flags: 0, dev: 3 });
    evs
}
