//! Billo Rust One: Marbble-derived pattern model, adapted to SoundCraft MIDI ticks.
//! Original model: JackMechem/marbble ac907585c11fd2a2a79199e630fb952595080af2 (MIT).
//! See ../../../.. /licenses/Marbble-MIT.txt. New tick realization and command integration by Billo.
use super::{seq_mut, clip_id, bad};
use crate::{Engine, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use soundcraft_midi::Note;
use soundcraft_time::TICKS_PER_QUARTER;

/// Step rates as the steps per whole note: 1/4 to 1/32, then their triplets (6 = 1/4 triplet).
pub const RATES: [u16; 8] = [4, 8, 16, 32, 6, 12, 24, 48];
/// The most steps a pattern or a row has.
pub const MAX_STEPS: u16 = 64;
/// The most rows a pattern has.
pub const MAX_ROWS: usize = 64;
/// A new step's velocity.
pub const DEFAULT_VELOCITY: u8 = 100;

/// The rows of a new pattern region: the General MIDI drum map's kit pieces, from the kick up
/// (Logic's naming: C1 is 36).
pub const DEFAULT_KIT: [u8; 8] = [36, 38, 39, 42, 46, 45, 48, 49];

fn is_false(b: &bool) -> bool {
    !*b
}

fn is_default_velocity(v: &u8) -> bool {
    *v == DEFAULT_VELOCITY
}

fn is_full_gate(g: &u8) -> bool {
    *g == 100
}

fn yes() -> bool {
    true
}

fn is_true(b: &bool) -> bool {
    *b
}

fn is_zero(x: &f64) -> bool {
    *x == 0.0
}

/// One step of a row. Off steps keep their values, so turning one on again brings them back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Step {
    #[serde(skip_serializing_if = "is_false")]
    pub on: bool,
    /// 1–127.
    #[serde(skip_serializing_if = "is_default_velocity")]
    pub velocity: u8,
    /// Note length in percent of the step, 1–100.
    #[serde(skip_serializing_if = "is_full_gate")]
    pub gate: u8,
    /// Carries the note of the step before on through this step (Logic's Tie).
    #[serde(skip_serializing_if = "is_false")]
    pub tie: bool,
}

impl Default for Step {
    fn default() -> Self {
        Step { on: false, velocity: DEFAULT_VELOCITY, gate: 100, tie: false }
    }
}

/// One row: a pitch and its steps.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PatternRow {
    pub pitch: u8,
    #[serde(default, skip_serializing_if = "is_false")]
    pub muted: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub solo: bool,
    /// The row's own step rate (see [`RATES`]); None follows the pattern's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rate: Option<u16>,
    /// The row's own length in steps, after which it repeats; None follows the pattern's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub length: Option<u16>,
    /// The steps; missing ones at the end are off.
    #[serde(default)]
    pub steps: Vec<Step>,
}

impl PatternRow {
    pub fn new(pitch: u8) -> Self {
        PatternRow { pitch, muted: false, solo: false, rate: None, length: None, steps: Vec::new() }
    }

    /// Step `i` (off when the list doesn't reach it).
    pub fn step(&self, i: usize) -> Step {
        self.steps.get(i).copied().unwrap_or_default()
    }
}

/// A pattern region's pattern (Logic's Step Sequencer).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Pattern {
    /// Length in steps.
    pub length: u16,
    /// Steps per whole note (see [`RATES`]).
    pub rate: u16,
    /// Swing in percent: every second step of a straight row moves up to half a step later
    /// (0 = straight; about 66 is the triplet feel).
    #[serde(default)]
    pub swing: u8,
    /// Repeats to the region's end; off, the pattern plays once.
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub looped: bool,
    pub rows: Vec<PatternRow>,
    /// Quarter notes into the pattern where the region starts: 0 for a region that starts the
    /// pattern; more for a piece an Arrangement move or a section edit cut off a longer pattern
    /// region, which plays on from where it was cut. Splitting by hand starts the pattern again.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub offset: f64,
}

impl Default for Pattern {
    /// The pattern of a new pattern region: a bar of sixteenth notes on the default kit.
    fn default() -> Self {
        Pattern { length: 16, rate: 16, swing: 0, looped: true, rows: DEFAULT_KIT.iter().map(|&p| PatternRow::new(p)).collect(), offset: 0.0 }
    }
}

/// Quarter notes per step at `rate` steps per whole note.
pub fn step_quarters(rate: u16) -> f64 {
    4.0 / rate.max(1) as f64
}

/// Whether a rate is a triplet (triplet rows don't swing).
pub fn is_triplet(rate: u16) -> bool {
    rate.is_multiple_of(3)
}

fn nearest_rate(rate: u16) -> u16 {
    if RATES.contains(&rate) {
        rate
    } else {
        RATES.iter().min_by_key(|r| r.abs_diff(rate)).copied().unwrap_or(16)
    }
}

impl Pattern {
    /// The rate row `r` plays at.
    pub fn row_rate(&self, r: &PatternRow) -> u16 {
        r.rate.unwrap_or(self.rate)
    }

    /// The steps row `r` has before it repeats.
    pub fn row_length(&self, r: &PatternRow) -> u16 {
        r.length.unwrap_or(self.length).max(1)
    }

    /// The pattern's length in quarter notes.
    pub fn quarters(&self) -> f64 {
        self.length as f64 * step_quarters(self.rate)
    }

    /// The same pattern with every value brought into range: rates to the nearest that
    /// exists, lengths 1–[`MAX_STEPS`], velocities 1–127, gates 1–100, at most [`MAX_ROWS`]
    /// rows, and no steps stored past a row's length.
    pub fn clamped(mut self) -> Self {
        self.rate = nearest_rate(self.rate);
        self.length = self.length.clamp(1, MAX_STEPS);
        self.swing = self.swing.min(100);
        self.rows.truncate(MAX_ROWS);
        for r in &mut self.rows {
            r.pitch = r.pitch.min(127);
            r.rate = r.rate.map(nearest_rate);
            r.length = r.length.map(|l| l.clamp(1, MAX_STEPS));
            let len = r.length.unwrap_or(MAX_STEPS) as usize;
            r.steps.truncate(len.max(self.length as usize).min(MAX_STEPS as usize));
            for s in &mut r.steps {
                s.velocity = s.velocity.clamp(1, 127);
                s.gate = s.gate.clamp(1, 100);
            }
        }
        self
    }


}

const MAX_NOTES: usize = 32768;
const MAX_ITERATIONS: i64 = 131072;

fn realize_ticks(pattern: &Pattern, duration: i64) -> std::result::Result<Vec<Note>, &'static str> {
    if duration <= 0 || pattern.offset != 0.0 { return Err("nonpositive clip or unsupported pattern offset"); }
    if !RATES.contains(&pattern.rate) || !(1..=MAX_STEPS).contains(&pattern.length) || pattern.swing > 100 || pattern.rows.len() > MAX_ROWS { return Err("invalid pattern dimensions"); }
    let mut notes = Vec::new();
    let solo = pattern.rows.iter().any(|r| r.solo);
    let step_ticks = |rate: u16| -> i64 { TICKS_PER_QUARTER * 4 / i64::from(rate) };
    let limit = if pattern.looped { duration } else { duration.min(step_ticks(pattern.rate) * i64::from(pattern.length)) };
    for row in &pattern.rows {
        let rate = row.rate.unwrap_or(pattern.rate);
        let len = row.length.unwrap_or(pattern.length);
        if row.pitch > 127 || !RATES.contains(&rate) || !(1..=MAX_STEPS).contains(&len) || row.steps.len() > usize::from(len) || row.steps.iter().any(|s| !(1..=127).contains(&s.velocity) || !(1..=100).contains(&s.gate)) {
            return Err("invalid row, pitch, velocity or gate");
        }
        if row.muted || (solo && !row.solo) { continue; }
        let step = step_ticks(rate);
        let swing = if is_triplet(rate) { 0 } else { step * i64::from(pattern.swing) / 200 };
        let count = (limit - 1) / step + 1;
        if count > MAX_ITERATIONS { return Err("pattern too long; split the clip"); }
        let at = |k: i64| k * step + if k % 2 == 1 { swing } else { 0 };
        let mut held: Option<Note> = None;
        for k in 0..count {
            let on = at(k);
            if on >= limit { break; }
            let s = row.step((k % i64::from(len)) as usize);
            let end = (on + (step * i64::from(s.gate) / 100).max(1)).min(at(k + 1)).min(limit);
            if s.tie {
                if let Some(n) = held.as_mut() { n.length = (end - n.start).max(1); continue; }
            }
            if let Some(n) = held.take() { notes.push(n); if notes.len() > MAX_NOTES { return Err("too many notes"); } }
            if s.on {
                held = Some(Note { pitch: row.pitch, velocity: s.velocity, release_velocity: 64, channel: 0, start: on, length: (end - on).max(1) });
            }
        }
        if let Some(n) = held.take() { notes.push(n); }
        if notes.len() > MAX_NOTES { return Err("too many notes"); }
    }
    notes.sort_by_key(|n| (n.start, n.pitch));
    Ok(notes)
}

fn proposed(e: &Engine, p: &Value, id: soundcraft_model::ClipId) -> Result<Vec<Note>> {
    let s = e.session();
    let (_, clip) = s.find_clip(id).ok_or_else(|| bad("midi.billo_pattern", "unknown clip"))?;
    if !matches!(clip.content, soundcraft_model::ClipContent::Midi { .. }) { return Err(bad("midi.billo_pattern", "not a MIDI clip")); }
    let duration = s.tempo.samples_to_ticks(clip.end(), s.sample_rate) - s.tempo.samples_to_ticks(clip.start, s.sample_rate);
    let pat: Pattern = serde_json::from_value(p.get("pattern").cloned().ok_or_else(|| bad("midi.billo_pattern", "pattern required"))?).map_err(|_| bad("midi.billo_pattern", "invalid pattern JSON"))?;
    realize_ticks(&pat, duration).map_err(|msg| bad("midi.billo_pattern", msg))
}

pub(super) fn preview(e: &mut Engine, p: &Value) -> Result<Value> {
    let id = clip_id(p, "midi.billo_pattern_preview")?;
    let notes = proposed(e, p, id)?;
    Ok(json!({"count":notes.len(),"notes":notes}))
}

pub(super) fn apply(e: &mut Engine, p: &Value) -> Result<Value> {
    let id = clip_id(p, "midi.billo_pattern")?;
    let notes = proposed(e,p,id)?;
    let replace = p.get("replace").and_then(Value::as_bool).unwrap_or(false);
    let seq = seq_mut(e,id,"midi.billo_pattern")?;
    if notes.len() + if replace { 0 } else { seq.notes.len() } > MAX_NOTES { return Err(bad("midi.billo_pattern","note limit exceeded")); }
    if replace { seq.notes.clear(); }
    let added = notes.len();
    seq.notes.extend(notes);
    seq.sort();
    Ok(json!({"added":added,"total":seq.notes.len(),"replaced":replace}))
}

#[cfg(test)]
mod billo_tests {
    use super::*;
    fn fixture() -> Pattern { let mut p = Pattern::default(); p.looped = false; p.rows = vec![PatternRow { pitch: 36, muted:false, solo:false, rate:None,length:None,steps:vec![Step{on:true,..Step::default()},Step{on:true,..Step::default()}] }]; p }
    #[test]
    fn straight_swing_and_gate() { let mut p=fixture(); let t=TICKS_PER_QUARTER/4; let a=realize_ticks(&p,t*16).unwrap(); assert_eq!(a.len(),2); assert_eq!(a[1].start,t); p.swing=100; let b=realize_ticks(&p,t*16).unwrap(); assert_eq!(b[1].start,t+t/2); assert_eq!(b[1].length,t/2); }
    #[test]
    fn tie_and_clip_end() { let mut p=fixture();p.rows[0].steps[1].tie=true;let t=TICKS_PER_QUARTER/4;let a=realize_ticks(&p,t+t/2).unwrap();assert_eq!(a.len(),1);assert_eq!(a[0].length,t+t/2); }
    #[test]
    fn invalid_rate_rejected() {let mut p=fixture();p.rate=0;assert!(realize_ticks(&p,960).is_err());}
    #[test]
    fn native_command_transaction() {
        use soundcraft_model::{ChannelFormat,TrackKind};
        let mut e=Engine::default();
        let t=e.session_mut().add_track(TrackKind::Instrument,ChannelFormat::Stereo,Some("Billo Beat"));
        let c=e.execute("midi.new_clip",&json!({"track":t.0})).unwrap()["clip"].clone();
        let p=json!({"clip":c,"pattern":fixture()});
        let before=e.execute("midi.notes",&json!({"clip":c})).unwrap();
        let preview=e.execute("midi.billo_pattern_preview",&p).unwrap();
        assert_eq!(preview["count"],2);assert_eq!(before,e.execute("midi.notes",&json!({"clip":c})).unwrap());
        assert_eq!(e.execute("midi.billo_pattern",&p).unwrap()["added"],2);
    }
}
