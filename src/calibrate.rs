//! Guided sensitivity calibration: 5-stage blind adaptive narrowing (PSA-style).
//! Each stage tests one lower and one higher sensitivity around the current
//! center in randomised order, scores both objectively from accuracy, speed and
//! flick control (overshoot/undershoot), and narrows the bracket toward the
//! better setting.

use crate::analysis::{self, Settings};
use crate::games;
use crate::rec::Ev;
use crate::synth::Rng;
use serde::{Deserialize, Serialize};
use std::path::Path;

pub const STAGES: usize = 5;
pub const TARGETS_PER_ROUND: u32 = 16;
pub const TARGET_RADIUS_DEG: f64 = 1.2;
/// Relative bracket half-width per stage (±35% down to ±5%).
pub const SPREADS: [f64; STAGES] = [0.35, 0.24, 0.16, 0.10, 0.05];
/// Score difference smaller than 2.5% counts as a tie so noise does not pull
/// the center away when the player is already on their ideal sensitivity.
pub const TIE_MARGIN: f64 = 0.025;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StageWinner {
    Low,
    High,
    Tie,
}

impl StageWinner {
    pub fn label(self) -> &'static str {
        match self {
            StageWinner::Low => "Lower",
            StageWinner::High => "Higher",
            StageWinner::Tie => "Tie (kept center)",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Confidence {
    High,
    Medium,
    Low,
}

impl Confidence {
    pub fn label(self) -> &'static str {
        match self {
            Confidence::High => "High",
            Confidence::Medium => "Medium",
            Confidence::Low => "Low",
        }
    }
    pub fn level_str(self) -> &'static str {
        match self {
            Confidence::High => "good",
            Confidence::Medium => "watch",
            Confidence::Low => "problem",
        }
    }
}

/// Aiming down sights in the calibration: how much closer the view is. About
/// what iron sights and red dots do in Call of Duty.
pub const ADS_ZOOM: f64 = 1.35;
/// Smaller and closer targets than from the hip, in degrees.
pub const ADS_TARGET_RADIUS_DEG: f64 = 0.7;

/// Calibrating the aim-down-sights multiplier instead of the sensitivity. The
/// tested value is then the multiplier, and the sensitivity stays as it is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AdsView {
    pub hip_sens: f64,
    /// How much slower the game turns while zoomed in, at multiplier 1.
    pub factor: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RoundMetrics {
    /// The tested value: a sensitivity, or the multiplier when aiming down sights.
    pub sens: f64,
    pub cm360: f64,
    pub hits: u32,
    pub misses: u32,
    pub accuracy_pct: f64,
    pub avg_ms: f64,
    pub over_pct: f64,
    pub under_pct: f64,
    pub settle_ms: f64,
    pub flicks_judged: usize,
    pub score: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CalibrationStage {
    /// 1-indexed stage number (1..=5).
    pub stage: usize,
    pub center_sens: f64,
    /// Half-width in percent (35, 24, 16, 10, 5).
    pub spread_pct: f64,
    pub low: RoundMetrics,
    pub high: RoundMetrics,
    pub winner: StageWinner,
    pub next_center_sens: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CalibrationRun {
    pub id: String,
    pub date: String,
    pub game_id: String,
    pub game_name: String,
    pub dpi: f64,
    pub fov: f64,
    pub yaw: f64,
    pub start_sens: f64,
    pub start_cm360: f64,
    pub recommended_sens: f64,
    pub recommended_cm360: f64,
    pub confidence: Confidence,
    pub verdict: String,
    #[serde(default)]
    pub applied: bool,
    /// The values are aim-down-sights multipliers, and the cm are for a full
    /// turn while aiming down sights.
    #[serde(default)]
    pub ads: bool,
    /// For those: the sensitivity it was done at, and the game's zoom slowdown.
    #[serde(default)]
    pub hip_sens: f64,
    #[serde(default)]
    pub ads_factor: f64,
    pub stages: Vec<CalibrationStage>,
}

/// Composite calibration score for one round.
/// Combines effective hits per second (accuracy / time) with a flick-control
/// factor derived from overshoot and undershoot rates when enough flicks were
/// detected.
pub fn compute_score(hits: u32, misses: u32, avg_ms: f64, over_pct: f64, under_pct: f64, flicks_judged: usize) -> f64 {
    if hits == 0 || avg_ms <= 0.0 || !avg_ms.is_finite() {
        return 0.0;
    }
    let shots = (hits + misses).max(1) as f64;
    let acc = hits as f64 / shots;
    let hps = acc * 1000.0 / avg_ms;
    let control = if flicks_judged >= 3 {
        (1.0 - (over_pct / 100.0) * 0.22 - (under_pct / 100.0) * 0.12).clamp(0.70, 1.0)
    } else {
        1.0
    };
    hps * control
}

/// Evaluates one completed blind round from its hit/miss counts, target times
/// and raw mouse events.
pub fn evaluate_round(sens: f64, base_set: &Settings, hits: u32, misses: u32, times_ms: &[f64], evs: &[Ev]) -> RoundMetrics {
    let set = Settings { sens, ..*base_set };
    let sm = analysis::analyze(evs, &set);
    let avg_ms = if times_ms.is_empty() {
        0.0
    } else {
        times_ms.iter().sum::<f64>() / times_ms.len() as f64
    };
    let shots = (hits + misses).max(1) as f64;
    let accuracy_pct = hits as f64 * 100.0 / shots;
    let flicks_judged = sm.n_clean + sm.n_over + sm.n_under;
    let score = compute_score(hits, misses, avg_ms, sm.over_pct, sm.under_pct, flicks_judged);
    RoundMetrics {
        sens,
        cm360: games::cm_per_360(base_set.dpi, sens, base_set.yaw),
        hits,
        misses,
        accuracy_pct,
        avg_ms,
        over_pct: sm.over_pct,
        under_pct: sm.under_pct,
        settle_ms: sm.median_settle_ms,
        flicks_judged,
        score,
    }
}

/// Rounds a sensitivity cleanly to a precision matching its game scale
/// (e.g. Valorant 0.365, CS2/CoD 3.65, Overwatch 14.5).
pub fn round_sens(sens: f64) -> f64 {
    let factor = if sens < 1.0 {
        1000.0
    } else if sens < 10.0 {
        100.0
    } else {
        10.0
    };
    (sens * factor).round() / factor
}

/// Formats a sensitivity with appropriate decimals for display.
pub fn format_sens(sens: f64) -> String {
    if sens < 1.0 {
        format!("{:.3}", sens)
    } else if sens < 10.0 {
        format!("{:.2}", sens)
    } else {
        format!("{:.1}", sens)
    }
}

/// Games show the aim-down-sights multiplier with two decimals.
pub fn round_ads(mult: f64) -> f64 {
    (mult * 100.0).round() / 100.0
}

/// Result of recording a finished round in `CalibrationSession`.
#[derive(Clone, Debug)]
pub enum RoundAdvance {
    /// Round A done; proceed to Round B of the same stage.
    NextRoundInStage,
    /// Stage finished; proceed to the next stage with a narrower bracket.
    NextStage {
        completed: CalibrationStage,
        next_spread_pct: f64,
    },
    /// All 5 stages finished; final recommendation ready.
    Finished(CalibrationRun),
}

/// Platform-independent state machine for an interactive 5-stage calibration.
pub struct CalibrationSession {
    pub game_id: String,
    pub game_name: String,
    pub base_set: Settings,
    pub ads: Option<AdsView>,
    pub sens_min: f64,
    pub sens_max: f64,
    pub start_sens: f64,
    pub center_sens: f64,
    pub stage_idx: usize,
    pub round_in_stage: usize, // 0 = A, 1 = B
    high_first: bool,
    first_round: Option<RoundMetrics>,
    pub stages: Vec<CalibrationStage>,
    rng: Rng,
}

impl CalibrationSession {
    pub fn new(game_id: String, game_name: String, base_set: Settings, sens_min: f64, sens_max: f64, seed: u64) -> Self {
        let min = sens_min.max(1e-4);
        let max = sens_max.max(min * 2.0);
        let start = base_set.sens.clamp(min, max);
        let mut rng = Rng::new(seed);
        let high_first = (rng.next_u64() & 1) == 1;
        CalibrationSession {
            game_id,
            game_name,
            base_set,
            ads: None,
            sens_min: min,
            sens_max: max,
            start_sens: start,
            center_sens: start,
            stage_idx: 0,
            round_in_stage: 0,
            high_first,
            first_round: None,
            stages: Vec::with_capacity(STAGES),
            rng,
        }
    }

    /// Calibrates the aim-down-sights multiplier, starting from `base_set.ads`.
    pub fn new_ads(game_id: String, game_name: String, base_set: Settings, seed: u64) -> Self {
        let start = Settings { sens: base_set.ads, ..base_set };
        let mut s = CalibrationSession::new(game_id, game_name, start, 0.1, 3.0, seed);
        s.ads = Some(AdsView { hip_sens: base_set.sens, factor: games::cod_ads_factor(base_set.fov, ADS_ZOOM) });
        s
    }

    /// The sensitivity that turns the view as a tested value does.
    pub fn turn_sens(&self, value: f64) -> f64 {
        self.ads.map_or(value, |a| value * a.hip_sens * a.factor)
    }

    /// Centimetres of mouse movement for a full turn at a tested value.
    pub fn cm360(&self, value: f64) -> f64 {
        games::cm_per_360(self.base_set.dpi, self.turn_sens(value), self.base_set.yaw)
    }

    pub fn fmt(&self, value: f64) -> String {
        if self.ads.is_some() { format!("{value:.2}") } else { format_sens(value) }
    }

    /// The sensitivity from the hip, which stays as it is.
    pub fn base_hip_sens(&self) -> f64 {
        self.ads.map_or(self.start_sens, |a| a.hip_sens)
    }

    pub fn target_radius_deg(&self) -> f64 {
        if self.ads.is_some() { ADS_TARGET_RADIUS_DEG } else { TARGET_RADIUS_DEG }
    }

    /// Nearest and farthest a target appears, in degrees.
    pub fn target_distance_deg(&self) -> (f64, f64) {
        if self.ads.is_some() { (5.0, 18.0) } else { (8.0, 35.0) }
    }

    pub fn zoom(&self) -> f64 {
        if self.ads.is_some() { ADS_ZOOM } else { 1.0 }
    }

    pub fn stage_number(&self) -> usize {
        (self.stage_idx + 1).min(STAGES)
    }

    pub fn round_letter(&self) -> char {
        if self.round_in_stage == 0 { 'A' } else { 'B' }
    }

    pub fn current_spread_pct(&self) -> f64 {
        SPREADS[self.stage_idx.min(STAGES - 1)] * 100.0
    }

    /// (low_sens, high_sens) for the current stage, clamped to the game's range.
    pub fn current_pair(&self) -> (f64, f64) {
        let sp = SPREADS[self.stage_idx.min(STAGES - 1)];
        let lo = (self.center_sens * (1.0 - sp)).clamp(self.sens_min, self.sens_max);
        let hi = (self.center_sens * (1.0 + sp)).clamp(self.sens_min, self.sens_max);
        (lo, hi)
    }

    /// The blind sensitivity to use for the currently active round (A or B).
    pub fn current_round_sens(&self) -> f64 {
        let (lo, hi) = self.current_pair();
        let is_high = (self.round_in_stage == 0) == self.high_first;
        if is_high { hi } else { lo }
    }

    /// Records the finished round and advances the state machine.
    pub fn record_round(&mut self, hits: u32, misses: u32, times_ms: &[f64], evs: &[Ev], date: &str, id: &str) -> RoundAdvance {
        let sens = self.current_round_sens();
        let mut metrics = evaluate_round(self.turn_sens(sens), &self.base_set, hits, misses, times_ms, evs);
        metrics.sens = sens;
        self.record_metrics(metrics, date, id)
    }

    /// Records pre-evaluated metrics (useful for deterministic tests and simulations).
    pub fn record_metrics(&mut self, metrics: RoundMetrics, date: &str, id: &str) -> RoundAdvance {
        if self.round_in_stage == 0 {
            self.first_round = Some(metrics);
            self.round_in_stage = 1;
            return RoundAdvance::NextRoundInStage;
        }
        let first = self.first_round.take().unwrap();
        let (low, high) = if self.high_first { (metrics, first) } else { (first, metrics) };
        let (winner, next_center) = resolve_stage(self.center_sens, &low, &high, self.sens_min, self.sens_max);
        let stage = CalibrationStage {
            stage: self.stage_idx + 1,
            center_sens: self.center_sens,
            spread_pct: SPREADS[self.stage_idx] * 100.0,
            low,
            high,
            winner,
            next_center_sens: next_center,
        };
        self.center_sens = next_center;
        self.stages.push(stage.clone());
        self.stage_idx += 1;
        self.round_in_stage = 0;

        if self.stage_idx >= STAGES {
            let run = self.finalize(date, id);
            RoundAdvance::Finished(run)
        } else {
            self.high_first = (self.rng.next_u64() & 1) == 1;
            RoundAdvance::NextStage {
                completed: stage,
                next_spread_pct: SPREADS[self.stage_idx] * 100.0,
            }
        }
    }

    fn finalize(&self, date: &str, id: &str) -> CalibrationRun {
        let rec = self.center_sens.clamp(self.sens_min, self.sens_max);
        let rec = if self.ads.is_some() { round_ads(rec) } else { round_sens(rec) };
        let start_cm360 = self.cm360(self.start_sens);
        let rec_cm360 = self.cm360(rec);
        let (confidence, verdict) = build_verdict(&self.stages, self.start_sens, rec, rec_cm360, self.ads.is_some());
        CalibrationRun {
            id: id.to_string(),
            date: date.to_string(),
            game_id: self.game_id.clone(),
            game_name: self.game_name.clone(),
            dpi: self.base_set.dpi,
            fov: self.base_set.fov,
            yaw: self.base_set.yaw,
            start_sens: self.start_sens,
            start_cm360,
            recommended_sens: rec,
            recommended_cm360: rec_cm360,
            confidence,
            verdict,
            applied: false,
            ads: self.ads.is_some(),
            hip_sens: self.ads.map_or(0.0, |a| a.hip_sens),
            ads_factor: self.ads.map_or(0.0, |a| a.factor),
            stages: self.stages.clone(),
        }
    }
}

/// Decides the winner of a stage and computes the next center using the
/// geometric midpoint between the current center and the winning side.
pub fn resolve_stage(center: f64, low: &RoundMetrics, high: &RoundMetrics, sens_min: f64, sens_max: f64) -> (StageWinner, f64) {
    let max_s = low.score.max(high.score);
    let rel_diff = if max_s > 0.0 {
        (low.score - high.score).abs() / max_s
    } else {
        0.0
    };
    if rel_diff < TIE_MARGIN {
        return (StageWinner::Tie, center.clamp(sens_min, sens_max));
    }
    if low.score > high.score {
        let next = (center * low.sens).sqrt().clamp(sens_min, sens_max);
        (StageWinner::Low, next)
    } else {
        let next = (center * high.sens).sqrt().clamp(sens_min, sens_max);
        (StageWinner::High, next)
    }
}

fn build_verdict(stages: &[CalibrationStage], start_sens: f64, rec_sens: f64, rec_cm360: f64, ads: bool) -> (Confidence, String) {
    let what = if ads { "aim-down-sights multiplier" } else { "sensitivity" };
    let show = |v: f64| if ads { format!("{v:.2}") } else { format_sens(v) };
    let mut acc_sum = 0.0;
    let mut n = 0.0;
    for s in stages {
        acc_sum += s.low.accuracy_pct + s.high.accuracy_pct;
        n += 2.0;
    }
    let avg_acc = if n > 0.0 { acc_sum / n } else { 0.0 };

    // Count how often consecutive non-tie stages reversed direction in the last 3 stages.
    let mut reversals = 0usize;
    let mut prev_dir: Option<StageWinner> = None;
    for s in stages.iter().skip(stages.len().saturating_sub(3)) {
        if s.winner != StageWinner::Tie {
            if let Some(p) = prev_dir {
                if p != s.winner {
                    reversals += 1;
                }
            }
            prev_dir = Some(s.winner);
        }
    }
    // Check whether the final stage showed a tight pair (settled on the peak)
    // or clean accuracy.
    let final_spread_tight = stages.last().map(|s| {
        let hi = s.low.score.max(s.high.score);
        if hi <= 0.0 {
            false
        } else {
            (s.low.score - s.high.score).abs() / hi <= 0.12
        }
    }).unwrap_or(false);

    let confidence = if avg_acc < 60.0 || stages.is_empty() {
        Confidence::Low
    } else if avg_acc >= 75.0 && (reversals <= 1 || final_spread_tight) {
        Confidence::High
    } else {
        Confidence::Medium
    };

    let pct = if start_sens > 0.0 {
        (rec_sens - start_sens) / start_sens * 100.0
    } else {
        0.0
    };
    let mut verdict = if pct.abs() < 3.0 {
        format!(
            "Your current {what} ({}) is already right near your sweet spot ({}, {:.1} cm/360°). No big change needed.",
            show(start_sens),
            show(rec_sens),
            rec_cm360
        )
    } else if rec_sens < start_sens {
        format!(
            "Recommended {what}: {} ({:.1} cm/360°), {:.0}% lower than your current {}. The lower settings scored better overall.",
            show(rec_sens),
            rec_cm360,
            pct.abs(),
            show(start_sens)
        )
    } else {
        format!(
            "Recommended {what}: {} ({:.1} cm/360°), {:.0}% higher than your current {}. The higher settings scored better overall.",
            show(rec_sens),
            rec_cm360,
            pct.abs(),
            show(start_sens)
        )
    };

    if confidence == Confidence::Low {
        verdict.push_str(" Accuracy was low during the run, so repeat this calibration once more before switching.");
    } else if pct.abs() >= 3.0 {
        verdict.push_str(" One run can be 10 to 15% off by luck, so run it again on another day before you change your game.");
    }
    (confidence, verdict)
}

// ---------------------------------------------------------------- persistence

pub const HISTORY_FILE: &str = "calibration_history.json";

/// One run is too noisy to be sure: a player with no real preference still gets
/// a clear-looking result. "High" confidence needs two earlier runs, on other
/// days, that landed on about the same cm/360 in the same game.
pub fn cap_confidence(runs: &mut [CalibrationRun]) {
    let day = |r: &CalibrationRun| r.date.chars().take(10).collect::<String>();
    for i in 0..runs.len() {
        let r = &runs[i];
        let days: std::collections::BTreeSet<String> = runs[..i]
            .iter()
            .filter(|e| e.game_id == r.game_id && e.ads == r.ads && day(e) != day(r) && (e.recommended_cm360 / r.recommended_cm360 - 1.0).abs() <= 0.10)
            .map(day)
            .collect();
        if days.len() < 2 && runs[i].confidence == Confidence::High {
            runs[i].confidence = Confidence::Medium;
        }
    }
}

/// The saved runs, oldest first. A run that can't be read is left out, without
/// losing the others.
pub fn load_history(base: &Path) -> Vec<CalibrationRun> {
    let Ok(s) = std::fs::read_to_string(base.join(HISTORY_FILE)) else { return Vec::new() };
    let mut runs: Vec<CalibrationRun> = match serde_json::from_str::<Vec<serde_json::Value>>(&s) {
        Ok(v) => v.into_iter().filter_map(|r| serde_json::from_value(r).ok()).collect(),
        Err(_) => {
            // keep the damaged file: the next save would replace it
            let _ = std::fs::rename(base.join(HISTORY_FILE), base.join("calibration_history.damaged.json"));
            Vec::new()
        }
    };
    cap_confidence(&mut runs);
    runs
}

pub fn save_history(base: &Path, runs: &[CalibrationRun]) {
    if let Ok(s) = serde_json::to_string_pretty(runs) {
        crate::store::write_atomic(&base.join(HISTORY_FILE), &s);
    }
}

pub fn append_run(base: &Path, mut run: CalibrationRun) -> CalibrationRun {
    let mut runs = load_history(base);
    // the id names the report file too, so two runs can't share one
    let first = run.id.clone();
    let mut k = 2;
    while runs.iter().any(|r| r.id == run.id) {
        run.id = format!("{first}-{k}");
        k += 1;
    }
    let saved = run.clone();
    runs.push(run);
    save_history(base, &runs);
    saved
}

/// What the runs of several days say together.
#[derive(Clone, Debug, PartialEq)]
pub struct Consensus {
    pub days: usize,
    /// average over the days, as cm for a full turn (so DPI changes don't matter)
    pub cm360: f64,
    /// lowest and highest day
    pub lo: f64,
    pub hi: f64,
}

impl Consensus {
    /// Enough days, and they agree (each within about 10% of the middle).
    pub fn solid(&self) -> bool {
        self.days >= 3 && self.hi / self.lo <= 1.22
    }
}

/// Averages a game's runs, one value per day, over the last 5 days with a run.
/// Runs with low accuracy are left out. None with fewer than 2 days.
pub fn consensus(runs: &[CalibrationRun], game_id: &str, ads: bool) -> Option<Consensus> {
    let mut days: std::collections::BTreeMap<String, Vec<f64>> = Default::default();
    for r in runs.iter().filter(|r| r.game_id == game_id && r.ads == ads && r.confidence != Confidence::Low && r.recommended_cm360 > 0.0) {
        days.entry(r.date.chars().take(10).collect()).or_default().push(r.recommended_cm360.ln());
    }
    let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len() as f64;
    let per_day: Vec<f64> = days.values().rev().take(5).map(|v| mean(v)).collect();
    if per_day.len() < 2 {
        return None;
    }
    Some(Consensus {
        days: per_day.len(),
        cm360: mean(&per_day).exp(),
        lo: per_day.iter().cloned().fold(f64::MAX, f64::min).exp(),
        hi: per_day.iter().cloned().fold(f64::MIN, f64::max).exp(),
    })
}

impl CalibrationRun {
    /// A tested or recommended value, as the game shows it.
    pub fn fmt(&self, v: f64) -> String {
        if self.ads { format!("{v:.2}") } else { format_sens(v) }
    }

    /// What the values are.
    pub fn what(&self) -> &'static str {
        if self.ads { "ADS multiplier" } else { "sensitivity" }
    }

    /// The recommended sensitivity at this DPI: the same cm for a full turn,
    /// also when the DPI changed since the calibration.
    /// For the aim-down-sights multiplier the sensitivity matters the same way.
    pub fn sens_at(&self, dpi: f64, hip_sens: f64) -> f64 {
        if self.ads {
            let then = self.dpi * self.hip_sens;
            let now = dpi * hip_sens;
            return if then > 0.0 && now > 0.0 { round_ads(self.recommended_sens * then / now) } else { self.recommended_sens };
        }
        if dpi > 0.0 && self.dpi > 0.0 && (dpi - self.dpi).abs() > 0.5 {
            (self.recommended_sens * self.dpi / dpi * 1000.0).round() / 1000.0
        } else {
            self.recommended_sens
        }
    }
}

pub fn mark_applied(base: &Path, id: &str) {
    let mut runs = load_history(base);
    let mut changed = false;
    for r in &mut runs {
        if r.id == id && !r.applied {
            r.applied = true;
            changed = true;
        }
    }
    if changed {
        save_history(base, &runs);
    }
}

pub fn delete_run(base: &Path, id: &str) {
    let mut runs = load_history(base);
    let before = runs.len();
    runs.retain(|r| r.id != id);
    if runs.len() != before {
        save_history(base, &runs);
    }
}

#[allow(clippy::too_many_arguments)]
/// Builds a realistic simulated calibration run (used by Studio `--demo` mode).
pub fn demo_run(id: &str, date: &str, game_id: &str, game_name: &str, dpi: f64, yaw: f64, start_sens: f64, target_sens: f64, applied: bool) -> CalibrationRun {
    let mut set = Settings::new(dpi, start_sens, 100.0);
    set.yaw = yaw;
    let sess = CalibrationSession::new(game_id.into(), game_name.into(), set, 0.05, 50.0, 42);
    play_demo(sess, id, date, target_sens, applied)
}

/// The same for the aim-down-sights multiplier in Call of Duty.
pub fn demo_ads_run(id: &str, date: &str, dpi: f64, sens: f64, start: f64, target: f64) -> CalibrationRun {
    let mut set = Settings::new(dpi, sens, 100.0);
    set.ads = start;
    play_demo(CalibrationSession::new_ads("cod".into(), "Call of Duty".into(), set, 42), id, date, target, false)
}

fn play_demo(mut sess: CalibrationSession, id: &str, date: &str, target_sens: f64, applied: bool) -> CalibrationRun {
    loop {
        let s = sess.current_round_sens();
        let dist = ((s / target_sens).ln()).abs();
        // Simulated player peaks around target_sens: higher accuracy & faster time there,
        // more overshoot when above target_sens, more undershoot when below.
        let acc = (0.94 - dist * 0.28).clamp(0.65, 0.96);
        let hits = TARGETS_PER_ROUND;
        let misses = ((hits as f64 / acc) - hits as f64).round().max(0.0) as u32;
        let avg_ms = 435.0 + dist * 210.0;
        let over_pct = if s > target_sens { (14.0 + dist * 48.0).min(55.0) } else { (10.0 - dist * 6.0).max(4.0) };
        let under_pct = if s < target_sens { (14.0 + dist * 42.0).min(50.0) } else { (10.0 - dist * 6.0).max(4.0) };
        let m = RoundMetrics {
            sens: s,
            cm360: sess.cm360(s),
            hits,
            misses,
            accuracy_pct: hits as f64 * 100.0 / (hits + misses).max(1) as f64,
            avg_ms,
            over_pct,
            under_pct,
            settle_ms: 115.0 + dist * 70.0,
            flicks_judged: 12,
            score: compute_score(hits, misses, avg_ms, over_pct, under_pct, 12),
        };
        if let RoundAdvance::Finished(mut run) = sess.record_metrics(m, date, id) {
            run.applied = applied;
            return run;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fake_metrics(sens: f64, target_sens: f64, dpi: f64, yaw: f64) -> RoundMetrics {
        // Unimodal performance curve peaking at target_sens.
        let err = (sens / target_sens).ln().abs();
        let acc = (0.95 - err * 0.35).clamp(0.50, 0.97);
        let hits = TARGETS_PER_ROUND;
        let misses = ((hits as f64 / acc) - hits as f64).round().max(0.0) as u32;
        let avg_ms = 420.0 + err * 240.0;
        let over_pct = if sens > target_sens { (12.0 + err * 50.0).min(60.0) } else { 8.0 };
        let under_pct = if sens < target_sens { (12.0 + err * 45.0).min(55.0) } else { 8.0 };
        let score = compute_score(hits, misses, avg_ms, over_pct, under_pct, 12);
        RoundMetrics {
            sens,
            cm360: games::cm_per_360(dpi, sens, yaw),
            hits,
            misses,
            accuracy_pct: hits as f64 * 100.0 / (hits + misses).max(1) as f64,
            avg_ms,
            over_pct,
            under_pct,
            settle_ms: 120.0,
            flicks_judged: 12,
            score,
        }
    }

    #[test]
    fn converges_toward_lower_optimum() {
        let set = Settings::new(1600.0, 5.0, 100.0);
        let true_opt = 3.5;
        let mut sess = CalibrationSession::new("cod".into(), "Call of Duty".into(), set, 0.5, 20.0, 123);
        let mut final_run = None;
        for _ in 0..10 {
            let s = sess.current_round_sens();
            let m = fake_metrics(s, true_opt, set.dpi, set.yaw);
            if let RoundAdvance::Finished(run) = sess.record_metrics(m, "2026-12-26 12:00", "2026-12-26_12-00") {
                final_run = Some(run);
            }
        }
        let run = final_run.expect("should finish after 10 rounds");
        assert_eq!(run.stages.len(), STAGES);
        assert!(
            (run.recommended_sens - true_opt).abs() / true_opt < 0.06,
            "expected near {}, got {}",
            true_opt,
            run.recommended_sens
        );
        assert_eq!(run.confidence, Confidence::High);
        assert!(run.verdict.contains("lower"));
    }

    #[test]
    fn converges_toward_higher_optimum() {
        let mut set = Settings::new(800.0, 0.30, 103.0);
        set.yaw = 0.07;
        let true_opt = 0.42;
        let mut sess = CalibrationSession::new("valorant".into(), "Valorant".into(), set, 0.05, 5.0, 777);
        let mut final_run = None;
        for _ in 0..10 {
            let s = sess.current_round_sens();
            let m = fake_metrics(s, true_opt, set.dpi, set.yaw);
            if let RoundAdvance::Finished(run) = sess.record_metrics(m, "2026-12-26 12:00", "2026-12-26_12-00") {
                final_run = Some(run);
            }
        }
        let run = final_run.expect("should finish after 10 rounds");
        assert!(
            (run.recommended_sens - true_opt).abs() / true_opt < 0.06,
            "expected near {}, got {}",
            true_opt,
            run.recommended_sens
        );
        assert!(run.verdict.contains("higher"));
    }

    #[test]
    fn aiming_down_sights_finds_the_multiplier() {
        let mut set = Settings::new(1600.0, 2.83, 111.0);
        set.ads = 0.55;
        let mut runs = Vec::new();
        for (day, best) in [(1, 0.75), (2, 0.42), (3, 0.55)] {
            let mut s = CalibrationSession::new_ads("cod".into(), "Call of Duty".into(), set, 5 + day);
            assert!((s.current_pair().0 - 0.55 * 0.65).abs() < 1e-9);
            loop {
                let v = s.current_round_sens();
                let mut m = fake_metrics(v, best, set.dpi, set.yaw);
                m.cm360 = s.cm360(v);
                if let RoundAdvance::Finished(r) = s.record_metrics(m, &format!("2026-12-0{day} 12:00"), "x") {
                    assert!((r.recommended_sens / best - 1.0).abs() < 0.08, "{} for {best}", r.recommended_sens);
                    assert!(r.ads && r.verdict.contains("multiplier") && !r.verdict.contains("sensitivity"), "{}", r.verdict);
                    runs.push(r);
                    break;
                }
            }
        }
        // slower than from the hip: by the multiplier and by the zoom
        let hip = games::cm_per_360(1600.0, 2.83, 0.0066);
        assert!((runs[0].start_cm360 - hip / 0.55 / runs[0].ads_factor).abs() < 1e-6);
        // a higher sensitivity in the game needs a lower multiplier for the same aim
        let r = &runs[0];
        assert_eq!(r.sens_at(1600.0, 2.83), r.recommended_sens);
        assert_eq!(r.sens_at(1600.0, 5.66), round_ads(r.recommended_sens / 2.0));
        // the two kinds never mix
        assert_eq!(consensus(&runs, "cod", true).unwrap().days, 3);
        assert_eq!(consensus(&runs, "cod", false), None);
        // runs saved before 2.6 are for the sensitivity
        let mut old = serde_json::to_value(demo_run("a", "2026-12-01 12:00", "cod", "Call of Duty", 1600.0, 0.0066, 5.0, 3.5, false)).unwrap();
        for k in ["ads", "hip_sens", "ads_factor"] {
            old.as_object_mut().unwrap().remove(k);
        }
        assert!(!serde_json::from_value::<CalibrationRun>(old).unwrap().ads);
    }

    #[test]
    fn aiming_down_sights_judges_real_mouse_movement() {
        // the same hand movement is a smaller turn, so flicks are judged in the slower scale
        let mut set = Settings::new(1600.0, 2.83, 111.0);
        set.ads = 0.55;
        let mut s = CalibrationSession::new_ads("cod".into(), "Call of Duty".into(), set, 3);
        let v = s.current_round_sens();
        let turn = Settings { sens: s.turn_sens(v), ..set };
        let evs = crate::synth::session(&crate::synth::Profile::good(), &turn, 40.0, 9);
        s.record_round(16, 1, &[500.0; 16], &evs, "2026-12-01 12:00", "x");
        let m = s.first_round.clone().unwrap();
        assert!(m.sens == v && (m.cm360 - s.cm360(v)).abs() < 1e-9 && m.flicks_judged >= 8, "{m:?}");
    }

    #[test]
    fn stays_centered_when_already_optimal() {
        let set = Settings::new(1600.0, 3.1, 100.0);
        let mut sess = CalibrationSession::new("cod".into(), "Call of Duty".into(), set, 0.5, 20.0, 99);
        let mut final_run = None;
        for _ in 0..10 {
            let s = sess.current_round_sens();
            let m = fake_metrics(s, 3.1, set.dpi, set.yaw);
            if let RoundAdvance::Finished(run) = sess.record_metrics(m, "2026-12-26 12:00", "2026-12-26_12-00") {
                final_run = Some(run);
            }
        }
        let run = final_run.unwrap();
        assert!((run.recommended_sens - 3.1).abs() / 3.1 < 0.05, "got {}", run.recommended_sens);
    }

    #[test]
    fn tie_keeps_center() {
        let m_lo = RoundMetrics { sens: 2.0, cm360: 30.0, hits: 16, misses: 2, accuracy_pct: 88.9, avg_ms: 500.0, over_pct: 10.0, under_pct: 10.0, settle_ms: 100.0, flicks_judged: 10, score: 1.70 };
        let m_hi = RoundMetrics { sens: 4.0, cm360: 15.0, score: 1.72, ..m_lo.clone() };
        let (w, next) = resolve_stage(3.0, &m_lo, &m_hi, 0.5, 20.0);
        assert_eq!(w, StageWinner::Tie);
        assert!((next - 3.0).abs() < 1e-9);
    }

    #[test]
    fn score_penalizes_excess_overshoot() {
        let clean = compute_score(16, 2, 480.0, 8.0, 8.0, 12);
        let overshooting = compute_score(16, 2, 480.0, 45.0, 5.0, 12);
        assert!(clean > overshooting);
    }

    #[test]
    fn history_roundtrip_and_apply() {
        let dir = std::env::temp_dir().join(format!("aimlens-cal-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let run = demo_run("2026-12-26_12-00", "2026-12-26 12:00", "cod", "Call of Duty", 1600.0, 0.0066, 5.0, 3.6, false);
        append_run(&dir, run);
        let loaded = load_history(&dir);
        assert_eq!(loaded.len(), 1);
        assert!(!loaded[0].applied);
        mark_applied(&dir, "2026-12-26_12-00");
        let loaded2 = load_history(&dir);
        assert!(loaded2[0].applied);
        delete_run(&dir, "2026-12-26_12-00");
        assert!(load_history(&dir).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn several_days_make_a_consensus() {
        let run = |date: &str, cm: f64| {
            let mut r = demo_run("same-id", date, "cod", "Call of Duty", 1600.0, 0.0066, 5.0, 3.35, false);
            r.confidence = Confidence::Medium;
            r.recommended_cm360 = cm;
            r
        };
        assert_eq!(consensus(&[run("2026-12-20 10:00", 30.0), run("2026-12-20 11:00", 32.0)], "cod", false), None);
        let mut runs = vec![run("2026-12-20 10:00", 30.0), run("2026-12-21 10:00", 27.0), run("2026-12-22 10:00", 28.5)];
        let c = consensus(&runs, "cod", false).unwrap();
        assert!(c.days == 3 && c.solid() && (c.cm360 - 28.47).abs() < 0.05, "{c:?}");
        assert_eq!(consensus(&runs, "cs2", false), None);
        runs.push(run("2026-12-23 10:00", 45.0));
        assert!(!consensus(&runs, "cod", false).unwrap().solid());
        // two runs with one id are saved under two
        let dir = std::env::temp_dir().join(format!("aimlens-ids-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        append_run(&dir, runs[0].clone());
        assert_eq!(append_run(&dir, runs[1].clone()).id, "same-id-2");
        delete_run(&dir, "same-id");
        assert_eq!(load_history(&dir).len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn works_at_the_edge_of_the_games_range() {
        for start in [0.05, 0.06, 9.5, 10.0] {
            let mut s = CalibrationSession::new("x".into(), "X".into(), Settings::new(800.0, start, 100.0), 0.05, 10.0, 7);
            loop {
                let (lo, hi) = s.current_pair();
                assert!((0.05..=10.0).contains(&lo) && (0.05..=10.0).contains(&hi) && lo < hi, "{lo} {hi}");
                let m = fake_metrics(s.current_round_sens(), start, 800.0, 0.0066);
                if let RoundAdvance::Finished(r) = s.record_metrics(m, "2026-12-26 12:00", "x") {
                    assert!((0.05..=10.0).contains(&r.recommended_sens) && r.recommended_cm360.is_finite());
                    break;
                }
            }
        }
    }

    #[test]
    fn one_run_is_never_sure() {
        let run = |day: u32, target: f64| demo_run(&format!("r{day}{target}"), &format!("2026-12-{day:02} 12:00"), "cod", "Call of Duty", 1600.0, 0.0066, 5.0, target, false);
        assert_eq!(run(1, 3.5).confidence, Confidence::High);
        let mut same = [run(1, 3.5), run(1, 3.5), run(1, 3.5), run(2, 3.5), run(3, 3.5)];
        cap_confidence(&mut same);
        let c: Vec<Confidence> = same.iter().map(|r| r.confidence).collect();
        assert_eq!(c, [Confidence::Medium, Confidence::Medium, Confidence::Medium, Confidence::Medium, Confidence::High]);
        let mut apart = [run(1, 3.0), run(2, 5.0), run(3, 4.0)];
        cap_confidence(&mut apart);
        assert!(apart.iter().all(|r| r.confidence == Confidence::Medium));
        // the same turn distance at another DPI
        assert!((same[0].sens_at(800.0, 5.0) - 2.0 * same[0].recommended_sens).abs() < 1e-9);
        assert_eq!(same[0].sens_at(1600.0, 5.0), same[0].recommended_sens);
    }

    #[test]
    fn a_damaged_run_does_not_lose_the_others() {
        let dir = std::env::temp_dir().join("aimlens_cal_test_damaged");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let good = serde_json::to_string(&demo_run("a", "2026-12-26 12:00", "cod", "Call of Duty", 1600.0, 0.0066, 5.0, 3.5, false)).unwrap();
        std::fs::write(dir.join(HISTORY_FILE), format!("[{good},{{\"id\":null}}]")).unwrap();
        assert_eq!(load_history(&dir).len(), 1);
        std::fs::write(dir.join(HISTORY_FILE), "[{ half a fi").unwrap();
        assert!(load_history(&dir).is_empty());
        assert!(dir.join("calibration_history.damaged.json").exists());
    }

    #[test]
    fn calibration_html_contains_expected_sections() {
        let run = demo_run("2026-12-26_12-00", "2026-12-26 12:00", "cod", "Call of Duty", 1600.0, 0.0066, 5.0, 3.5, false);
        let html = crate::report::calibration_html(&run);
        assert!(html.contains("Sensitivity calibration"));
        assert!(html.contains("Call of Duty"));
        assert!(html.contains("<svg"));
        assert!(html.contains("Stage 1"));
        assert!(html.contains("Stage 5"));
        assert!(html.contains(&format_sens(run.recommended_sens)));
    }
}
