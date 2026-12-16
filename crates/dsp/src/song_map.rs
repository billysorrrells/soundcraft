//! Tempo, first downbeat and key of a whole recording, for lining files up as they are imported.
//!
//! Tempo: band-wise spectral rise every 10 ms, its repetition (autocorrelation) for a first guess,
//! then the phase of the same pulse over the whole file for a figure good to about 0.01 BPM.
//! Key: a pitch-class profile from spectral peaks, tuned to the recording, against major and minor
//! profiles. Every figure carries a confidence, and is `None` when the recording does not say.

use rustfft::{FftPlanner, num_complex::Complex};

/// Analysis rate; everything is brought down to about this before the transforms.
const RATE: f32 = 22_050.0;
/// Longest stretch of a file that is read (seconds).
const MAX_SECONDS: f32 = 600.0;
const BANDS: usize = 24;
const NOTES: [&str; 12] = ["C", "C#", "D", "Eb", "E", "F", "F#", "G", "Ab", "A", "Bb", "B"];

/// The pulse of a recording.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Pulse {
    pub bpm: f64,
    /// 0..1: how clearly the recording repeats at this tempo.
    pub confidence: f32,
    /// 0..1: how well one fixed tempo fits from beginning to end. Low = played without a click.
    pub steady: f32,
    /// Seconds from the start of the file to its first beat.
    pub first_beat: f64,
    /// Seconds from the start of the file to its first bar line (4/4).
    pub first_bar: f64,
    /// 0..1: how clearly one beat in four stands out as the first.
    pub bar_confidence: f32,
}

/// The key of a recording.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Key {
    /// Such as `A minor`.
    pub name: String,
    /// Pitch class, C = 0.
    pub root: u8,
    pub minor: bool,
    /// 0..1.
    pub confidence: f32,
    /// How far the recording sits from A = 440 (cents).
    pub tuning: f32,
}

#[derive(Debug, Clone, Default, PartialEq, serde::Serialize)]
pub struct SongMap {
    pub pulse: Option<Pulse>,
    pub key: Option<Key>,
}

/// Read a whole recording. `channels` are equal-length planes at `sample_rate`.
pub fn read(channels: &[&[f32]], sample_rate: f32) -> SongMap {
    if !sample_rate.is_finite() || sample_rate < 4_000.0 {
        return SongMap::default();
    }
    let Some(first) = channels.first() else { return SongMap::default() };
    let step = (sample_rate / RATE).round().max(1.0) as usize;
    let sr = sample_rate / step as f32;
    let frames = first.len().min((MAX_SECONDS * sample_rate) as usize) / step;
    let scale = 1.0 / (step * channels.len()) as f32;
    let x: Vec<f32> = (0..frames)
        .map(|i| {
            let at = i * step;
            let sum: f32 = channels.iter().filter_map(|c| c.get(at..at + step)).flat_map(|s| s.iter()).filter(|v| v.is_finite()).sum();
            sum * scale
        })
        .collect();
    let peak = x.iter().fold(0.0f32, |a, v| a.max(v.abs()));
    if peak < 1e-4 || (x.len() as f32) < sr * 1.5 {
        return SongMap::default();
    }
    SongMap { pulse: pulse(&x, sr), key: key(&x, sr) }
}

fn hann(n: usize) -> Vec<f32> {
    (0..n).map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / n as f32).cos()).collect()
}

/// Rise per 10 ms frame: all bands, the kick's band, and the snare's.
struct Rise {
    all: Vec<f32>,
    low: Vec<f32>,
    high: Vec<f32>,
    /// Per-frame band levels, for hearing changes from bar to bar.
    bands: Vec<[f32; BANDS]>,
    fps: f64,
}

fn rise(x: &[f32], sr: f32) -> Rise {
    const N: usize = 1024;
    let hop = (sr * 0.01).round().max(1.0) as usize;
    let win = hann(N);
    let fft = FftPlanner::<f32>::new().plan_fft_forward(N);
    let edge = |b: usize| (35.0 * (sr * 0.48 / 35.0).powf(b as f32 / BANDS as f32) * N as f32 / sr) as usize;
    let ranges: Vec<(usize, usize)> = (0..BANDS).map(|b| { let a = edge(b).max(1); (a, edge(b + 1).max(a + 1).min(N / 2)) }).collect();
    let frames = x.len() / hop;
    let mut buf = vec![Complex::new(0.0f32, 0.0); N];
    let mut bands: Vec<[f32; BANDS]> = Vec::with_capacity(frames);
    for f in 0..frames {
        // Centred on the frame, so a hit is reported when it happens.
        let start = (f * hop) as isize - (N / 2) as isize;
        for (i, (b, w)) in buf.iter_mut().zip(&win).enumerate() {
            let v = usize::try_from(start + i as isize).ok().and_then(|k| x.get(k)).copied().filter(|v| v.is_finite()).unwrap_or(0.0);
            *b = Complex::new(v * w, 0.0);
        }
        fft.process(&mut buf);
        let mut row = [0.0f32; BANDS];
        for (r, (a, b)) in row.iter_mut().zip(&ranges) {
            let e: f32 = buf.get(*a..*b).unwrap_or_default().iter().map(|c| c.norm_sqr()).sum();
            *r = (1.0 + 60.0 * (e / (b - a).max(1) as f32).sqrt()).ln();
        }
        bands.push(row);
    }
    let mut out = Rise { all: vec![0.0; frames], low: vec![0.0; frames], high: vec![0.0; frames], bands, fps: f64::from(sr) / hop as f64 };
    for f in 2..frames {
        let (Some(now), Some(was)) = (out.bands.get(f), out.bands.get(f - 2)) else { continue };
        let (mut a, mut l, mut h) = (0.0, 0.0, 0.0);
        for (i, (n, w)) in now.iter().zip(was).enumerate() {
            let d = (n - w).max(0.0);
            a += d;
            if i < 6 { l += d }
            if (12..20).contains(&i) { h += d }
        }
        if let Some(v) = out.all.get_mut(f) { *v = a }
        if let Some(v) = out.low.get_mut(f) { *v = l }
        if let Some(v) = out.high.get_mut(f) { *v = h }
    }
    for v in [&mut out.all, &mut out.low, &mut out.high] {
        *v = above_local_mean(v, 40);
    }
    out
}

fn above_local_mean(v: &[f32], half: usize) -> Vec<f32> {
    let mut sums = Vec::with_capacity(v.len() + 1);
    let mut s = 0.0f64;
    sums.push(0.0);
    for x in v {
        s += f64::from(*x);
        sums.push(s);
    }
    let at = |i: usize| sums.get(i.min(v.len())).copied().unwrap_or(0.0);
    v.iter()
        .enumerate()
        .map(|(i, x)| {
            let (a, b) = (i.saturating_sub(half), (i + half + 1).min(v.len()));
            (*x - ((at(b) - at(a)) / (b - a).max(1) as f64) as f32).max(0.0)
        })
        .collect()
}

/// Strength and phase of a pulse of `f` Hz (and its first harmonics) over frames `a..b`.
fn pulse_at(env: &[f32], fps: f64, f: f64, harmonic: f64) -> Complex<f64> {
    let w = -std::f64::consts::TAU * f * harmonic / fps;
    let (step, mut turn) = (Complex::from_polar(1.0, w), Complex::new(1.0, 0.0));
    let mut sum = Complex::new(0.0, 0.0);
    for (i, v) in env.iter().enumerate() {
        // Re-seat the rotor now and then so rounding does not build up.
        if i % 4096 == 0 { turn = Complex::from_polar(1.0, w * i as f64) }
        sum += turn * f64::from(*v);
        turn *= step;
    }
    sum
}

fn pulse(x: &[f32], sr: f32) -> Option<Pulse> {
    let r = rise(x, sr);
    let (env, fps, n) = (&r.all, r.fps, r.all.len());
    let total: f64 = env.iter().map(|v| f64::from(*v)).sum();
    if total <= 0.0 || (n as f64) < fps * 3.0 {
        return None;
    }
    let mean = total / n as f64;
    let dev: Vec<f64> = env.iter().map(|v| f64::from(*v) - mean).collect();
    let power: f64 = dev.iter().map(|v| v * v).sum::<f64>().max(1e-12);
    let max_lag = ((fps * 60.0 / 40.0 * 4.0) as usize + 2).min(n.saturating_sub(1));
    let ac: Vec<f64> = (0..=max_lag)
        .map(|lag| dev.iter().zip(dev.get(lag..).unwrap_or_default()).map(|(a, b)| a * b).sum::<f64>() / power * n as f64 / (n - lag).max(1) as f64)
        .collect();
    let at = |lag: f64| -> f64 {
        let (i, t) = (lag.floor() as usize, lag.fract());
        // The best of the neighbours: real hits wander a frame either way.
        let g = |k: usize| ac.get(k).copied().unwrap_or(0.0);
        (g(i) * (1.0 - t) + g(i + 1) * t).max(g(i).min(g(i + 1)))
    };
    // First guess: repeats at one, two, three and four beats, leaning toward tempos people count.
    let mut best: Vec<(f64, f64, f64)> = Vec::new();
    let mut bpm = 55.0;
    while bpm <= 190.0 {
        let lag = fps * 60.0 / bpm;
        let (a1, a2, a4) = (at(lag), at(lag * 2.0), at(lag * 4.0));
        let half = at(lag * 0.5);
        let raw = a1 + 0.8 * a2 + 0.6 * a4 + 0.25 * half;
        let lean = (-0.5 * ((bpm / 105.0f64).log2() / 0.75).powi(2)).exp();
        best.push((raw * lean, bpm, (a1 + a2 + a4) / 3.0));
        bpm *= 1.003;
    }
    best.sort_by(|a, b| b.0.total_cmp(&a.0));
    let (_, guess, clear) = *best.first()?;
    // Fine: one fixed pulse through the whole file. The longer the file, the sharper the answer.
    let secs = n as f64 / fps;
    let strength = |bpm: f64| -> f64 { [1.0, 2.0, 4.0].iter().map(|h| pulse_at(env, fps, bpm / 60.0, *h).norm()).sum::<f64>() / total };
    let mut centre = guess;
    let mut width = guess * 0.012;
    let mut top = strength(guess);
    loop {
        let step = (6.0 / secs).min(width / 2.0).max(width / 24.0);
        let from = centre;
        let count = (width / step).ceil() as i32;
        for k in -count..=count {
            let b = from + f64::from(k) * step;
            let s = strength(b);
            if s > top { top = s; centre = b }
        }
        if step < 0.002 { break }
        width = step;
    }
    // Does one tempo hold? Compare the whole-file pulse with the same pulse measured piece by piece.
    let piece = (fps * 12.0) as usize;
    let parts: f64 = env.chunks(piece.max(1)).map(|c| [1.0, 2.0, 4.0].iter().map(|h| pulse_at(c, fps, centre / 60.0, *h).norm()).sum::<f64>()).sum::<f64>() / total;
    let steady = (top / parts.max(1e-9)).clamp(0.0, 1.0) as f32;
    // A whole number when the measurement cannot tell it from one.
    let near = centre.round();
    let unsure = (1.6 / secs).clamp(0.02, 0.35);
    let bpm = if (centre - near).abs() <= unsure && strength(near) >= top * 0.97 { near } else { (centre * 100.0).round() / 100.0 };
    let confidence = ((clear * 1.6).clamp(0.0, 1.0) * (0.35 + 0.65 * f64::from(steady))) as f32;
    if confidence < 0.10 {
        return None;
    }
    let beat = fps * 60.0 / bpm;
    let comb = |v: &[f32], first: f64, every: f64| -> f64 {
        let (mut t, mut s, mut c) = (first, 0.0, 0u32);
        while t < v.len() as f64 {
            let i = t.round() as usize;
            let hit = v.get(i.saturating_sub(1)..(i + 2).min(v.len())).unwrap_or_default().iter().fold(0.0f32, |a, b| a.max(*b));
            s += f64::from(hit);
            c += 1;
            t += every;
        }
        s / f64::from(c.max(1))
    };
    let slots = (beat * 4.0).ceil() as i32;
    let phase = (0..slots)
        .map(|k| f64::from(k) / 4.0)
        .filter(|p| *p < beat)
        // Kicks and snares fall on beats; hats fall everywhere.
        .map(|p| (comb(env, p, beat) + 1.5 * comb(&r.low, p, beat) + comb(&r.high, p, beat), p))
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .map_or(0.0, |v| v.1);
    // Which beat is the one: the kick, the snare on two and four, and the sound changing.
    let change = |k: usize| -> f64 {
        let (mut t, mut s, mut c) = (phase + beat * k as f64, 0.0, 0u32);
        while t + beat < n as f64 {
            if t >= beat {
                let avg = |from: f64| -> [f32; BANDS] {
                    let (a, b) = (from as usize, (from + beat) as usize);
                    let rows = r.bands.get(a..b.min(n)).unwrap_or_default();
                    let mut m = [0.0f32; BANDS];
                    for row in rows { for (o, v) in m.iter_mut().zip(row) { *o += v / rows.len().max(1) as f32 } }
                    m
                };
                let (now, was) = (avg(t), avg(t - beat));
                s += now.iter().zip(&was).take(12).map(|(a, b)| f64::from((a - b).abs())).sum::<f64>();
                c += 1;
            }
            t += beat * 4.0;
        }
        s / f64::from(c.max(1))
    };
    let norm = |v: [f64; 4]| -> [f64; 4] { let m = v.iter().sum::<f64>().max(1e-9); v.map(|x| x * 4.0 / m) };
    let each = |f: &dyn Fn(usize) -> f64| norm([f(0), f(1), f(2), f(3)]);
    let low = each(&|k| comb(&r.low, phase + beat * k as f64, beat * 4.0));
    let high = each(&|k| comb(&r.high, phase + beat * k as f64, beat * 4.0));
    let moved = each(&change);
    let g = |v: &[f64; 4], k: usize| v.get(k % 4).copied().unwrap_or(0.0);
    let mut ones: Vec<(f64, usize)> = (0..4).map(|k| (1.2 * g(&low, k) + 0.4 * g(&low, k + 2) + 0.7 * (g(&high, k + 1) + g(&high, k + 3)) - 0.7 * g(&high, k) + 1.2 * g(&moved, k), k)).collect();
    ones.sort_by(|a, b| b.0.total_cmp(&a.0));
    let (one, gap) = match (ones.first(), ones.get(1)) { (Some(a), Some(b)) => (a.1, a.0 - b.0), _ => (0, 0.0) };
    Some(Pulse {
        bpm,
        confidence,
        steady,
        first_beat: phase / fps,
        first_bar: (phase + beat * one as f64) / fps,
        bar_confidence: (gap / 0.8).clamp(0.0, 1.0) as f32,
    })
}

fn key(x: &[f32], sr: f32) -> Option<Key> {
    const N: usize = 8192;
    let hop = N / 2;
    if x.len() < N { return None }
    let win = hann(N);
    let fft = FftPlanner::<f32>::new().plan_fft_forward(N);
    let mut buf = vec![Complex::new(0.0f32, 0.0); N];
    let (lo, hi) = ((60.0 * N as f32 / sr) as usize, ((2_000.0 * N as f32 / sr) as usize).min(N / 2 - 2));
    // Peaks as (pitch in semitones from A440, weight), frame by frame.
    let mut peaks: Vec<(f32, f32)> = Vec::new();
    let (mut tonal, mut all) = (0.0f64, 0.0f64);
    let frames = (x.len() - N) / hop + 1;
    let skip = (frames / 1500).max(1);
    for f in (0..frames).step_by(skip) {
        for ((b, w), v) in buf.iter_mut().zip(&win).zip(x.get(f * hop..).unwrap_or_default()) { *b = Complex::new(if v.is_finite() { v * w } else { 0.0 }, 0.0) }
        fft.process(&mut buf);
        let mag: Vec<f32> = buf.iter().take(N / 2).map(|c| c.norm()).collect();
        let level = mag.get(lo..hi).unwrap_or_default().iter().sum::<f32>().max(1e-9);
        let floor = level / (hi - lo).max(1) as f32;
        all += f64::from(level);
        for k in lo.max(2)..hi {
            let m = |i: usize| mag.get(i).copied().unwrap_or(0.0);
            let (a, b, c) = (m(k - 1), m(k), m(k + 1));
            if b > a && b >= c && b > m(k - 2) && b > m(k + 2) && b > floor * 3.0 {
                let d = a - 2.0 * b + c;
                let off = if d.abs() > 1e-9 { (0.5 * (a - c) / d).clamp(-0.5, 0.5) } else { 0.0 };
                let hz = (k as f32 + off) * sr / N as f32;
                tonal += f64::from(a + b + c);
                // Square root: a loud bass note should not outvote the chord above it.
                peaks.push((12.0 * (hz / 440.0).log2(), (b / level).sqrt() * level.sqrt().min(30.0)));
            }
        }
    }
    if peaks.is_empty() || all <= 0.0 { return None }
    let around: Complex<f32> = peaks.iter().map(|(p, w)| Complex::from_polar(*w, std::f32::consts::TAU * p.fract())).sum();
    let tune = around.arg() / std::f32::consts::TAU;
    let mut pc = [0.0f64; 12];
    for (p, w) in &peaks {
        let note = p - tune;
        let near = note.round();
        let close = (1.0 - 2.0 * (note - near).abs()).max(0.0);
        if let Some(v) = pc.get_mut((near as i32 + 9).rem_euclid(12) as usize) { *v += f64::from(w * close) }
    }
    // Profiles measured on popular music (Temperley's revision), major and minor.
    const MAJ: [f64; 12] = [0.748, 0.060, 0.488, 0.082, 0.670, 0.460, 0.096, 0.715, 0.104, 0.366, 0.057, 0.400];
    const MIN: [f64; 12] = [0.712, 0.084, 0.474, 0.618, 0.049, 0.460, 0.105, 0.747, 0.404, 0.067, 0.330, 0.133];
    let fit = |shape: &[f64; 12], root: usize| -> f64 {
        let (mp, ms) = (pc.iter().sum::<f64>() / 12.0, shape.iter().sum::<f64>() / 12.0);
        let (mut ab, mut aa, mut bb) = (0.0, 0.0, 0.0);
        for (i, s) in shape.iter().enumerate() {
            let (a, b) = (pc.get((i + root) % 12).copied().unwrap_or(0.0) - mp, s - ms);
            ab += a * b; aa += a * a; bb += b * b;
        }
        ab / (aa * bb).sqrt().max(1e-12)
    };
    let mut fits: Vec<(f64, usize, bool)> = (0..12).flat_map(|r| [(fit(&MAJ, r), r, false), (fit(&MIN, r), r, true)]).collect();
    fits.sort_by(|a, b| b.0.total_cmp(&a.0));
    let (top, root, minor) = *fits.first()?;
    // The relative major or minor shares every note, so it is not counted as a rival.
    let relative = |r: usize, m: bool| m != minor && r == if minor { (root + 3) % 12 } else { (root + 9) % 12 };
    let next = fits.iter().skip(1).find(|f| !relative(f.1, f.2)).map_or(0.0, |f| f.0);
    let clear = (tonal / all * 2.2).clamp(0.0, 1.0);
    let confidence = (((top - 0.45) / 0.4).clamp(0.0, 1.0) * (0.45 + ((top - next) / 0.12).clamp(0.0, 0.55)) * clear) as f32;
    if confidence < 0.18 { return None }
    Some(Key { name: format!("{} {}", NOTES.get(root)?, if minor { "minor" } else { "major" }), root: root as u8, minor, confidence, tuning: tune * 100.0 })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A kick on one and three, a snare on two and four, hats on eighths, over held chords.
    fn song(bpm: f64, lead: f64, secs: f64, chords: &[[f32; 3]]) -> Vec<f32> {
        let sr = 44_100.0;
        let mut x = vec![0.0f32; (secs * sr) as usize];
        let beat = 60.0 / bpm;
        let mut k = 0usize;
        let mut seed = 1u32;
        loop {
            let t = lead + k as f64 * beat / 2.0;
            if t >= secs { break }
            let at = (t * sr) as usize;
            for i in 0..8_000usize {
                let s = i as f32 / sr as f32;
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let noise = (seed >> 16) as f32 / 32_768.0 - 1.0;
                let v = match k % 8 { 0 | 4 => (std::f32::consts::TAU * 55.0 * s).sin() * (-s * 25.0).exp() * if k % 8 == 0 { 0.8 } else { 0.5 }, 2 | 6 => noise * (-s * 30.0).exp() * 0.4, _ => noise * (-s * 120.0).exp() * 0.08 };
                if let Some(o) = x.get_mut(at + i) { *o += v }
            }
            k += 1;
        }
        for (i, o) in x.iter_mut().enumerate() {
            let t = i as f64 / sr;
            let bar = ((t - lead).max(0.0) / (beat * 4.0)) as usize;
            if let Some(c) = chords.get(bar % chords.len().max(1)) { for hz in c { *o += 0.05 * (std::f64::consts::TAU * f64::from(*hz) * t).sin() as f32 } }
        }
        x
    }

    const AM: [[f32; 3]; 4] = [[220.0, 261.63, 329.63], [174.61, 220.0, 261.63], [146.83, 174.61, 220.0], [164.81, 207.65, 246.94]];

    #[test]
    fn finds_tempo_bar_line_and_key() {
        for (bpm, lead) in [(90.0, 0.0), (104.0, 0.37), (120.0, 0.25), (87.5, 0.8), (128.0, 0.1)] {
            let x = song(bpm, lead, 40.0, &AM);
            let m = read(&[&x], 44_100.0);
            let p = m.pulse.unwrap();
            assert!((p.bpm - bpm).abs() < 0.03, "{bpm}: {p:?}");
            let bar = 240.0 / bpm;
            let miss = (p.first_bar - lead).rem_euclid(bar);
            assert!(miss.min(bar - miss) < 0.02, "{bpm} bar line: {p:?}");
            assert_eq!(m.key.unwrap().name, "A minor", "{bpm}");
        }
    }

    #[test]
    fn silence_noise_and_hostile_input_say_nothing() {
        assert_eq!(read(&[], 48_000.0), SongMap::default());
        assert_eq!(read(&[&[0.0; 96_000]], 48_000.0), SongMap::default());
        assert_eq!(read(&[&[f32::NAN; 200_000]], 48_000.0), SongMap::default());
        assert_eq!(read(&[&[1.0; 10]], f32::NAN), SongMap::default());
        let mut seed = 7u32;
        let noise: Vec<f32> = (0..480_000).map(|_| { seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223); (seed >> 16) as f32 / 65_536.0 - 0.5 }).collect();
        let m = read(&[&noise], 48_000.0);
        assert!(m.key.is_none() && m.pulse.is_none_or(|p| p.confidence < 0.25), "noise");
    }
}
