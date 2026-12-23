//! Turns the player's own sound into the visualizer's bars. Playback never depends on it.
use crate::platform::recorder;
use rustfft::{Fft, FftPlanner, num_complex::Complex};
use std::{
    f32::consts::PI,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
    time::{Duration, Instant},
};

pub const BANDS: usize = 72;
const FFT_SIZE: usize = 4096;
pub const SAMPLE_RATE: f32 = 48_000.0;
const MIN_FREQUENCY: f32 = 40.0;
const MAX_FREQUENCY: f32 = 16_000.0;

/// The latest samples, shared between the recorder and the UI.
pub struct AudioTap {
    ring: Mutex<Vec<f32>>,
    wanted: AtomicBool,
    last_watched_at: Mutex<Instant>,
    pub pid: AtomicU32,
}
impl Default for AudioTap {
    fn default() -> Self {
        Self {
            ring: Mutex::new(vec![0.0; FFT_SIZE]),
            wanted: AtomicBool::new(false),
            last_watched_at: Mutex::new(Instant::now()),
            pid: AtomicU32::new(0),
        }
    }
}
impl AudioTap {
    pub fn push(&self, bytes: &[u8]) {
        let mono: Vec<f32> = bytes
            .as_chunks::<8>()
            .0
            .iter()
            .map(|f| {
                let at = |i| f32::from_le_bytes([f[i], f[i + 1], f[i + 2], f[i + 3]]);
                (at(0) + at(4)) / 2.0
            })
            .collect();
        let mut ring = self.ring.lock().unwrap_or_else(|e| e.into_inner());
        let new = mono.len().min(FFT_SIZE);
        ring.drain(..new);
        ring.extend_from_slice(&mono[mono.len() - new..]);
    }
    /// Called on every drawn frame, so recording stops when the window is hidden.
    pub fn set_watched(&self, on: bool) {
        self.wanted.store(on, Ordering::Relaxed);
        if on {
            *self
                .last_watched_at
                .lock()
                .unwrap_or_else(|e| e.into_inner()) = Instant::now();
        }
    }
    /// Whether to go on recording this player.
    pub fn wants(&self, pid: u32) -> bool {
        self.is_watched() && self.pid.load(Ordering::Relaxed) == pid
    }
    fn is_watched(&self) -> bool {
        self.wanted.load(Ordering::Relaxed)
            && self
                .last_watched_at
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .elapsed()
                < Duration::from_secs(2)
    }
    pub fn clear(&self) {
        self.ring
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .fill(0.0);
    }
    pub fn latest(&self) -> Vec<f32> {
        self.ring.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

/// Listens to the player whenever someone can see the visualizer.
pub async fn record_while_watched(tap: Arc<AudioTap>) {
    let mut wait = Duration::from_secs(1);
    loop {
        tokio::time::sleep(Duration::from_millis(250)).await;
        let pid = tap.pid.load(Ordering::Relaxed);
        if pid == 0 || !tap.is_watched() {
            continue;
        }
        let started_at = Instant::now();
        if let Err(error) = recorder::record(&tap, pid).await {
            log::debug!("Visualizer: {error}");
        }
        tap.clear();
        if started_at.elapsed() > Duration::from_secs(5) {
            wait = Duration::from_secs(1);
        } else if tap.is_watched() {
            // The player may not be making sound yet.
            tokio::time::sleep(wait).await;
            wait = (wait * 2).min(Duration::from_secs(8));
        }
    }
}

/// Logarithmically spaced bands with a fast attack and slow decay.
pub struct Analyzer {
    fft: Arc<dyn Fft<f32>>,
    window: Vec<f32>,
    pub shown: [f32; BANDS],
}
impl Default for Analyzer {
    fn default() -> Self {
        Self {
            fft: FftPlanner::new().plan_fft_forward(FFT_SIZE),
            window: (0..FFT_SIZE)
                .map(|i| 0.5 - 0.5 * (2.0 * PI * i as f32 / (FFT_SIZE - 1) as f32).cos())
                .collect(),
            shown: [0.0; BANDS],
        }
    }
}
impl Analyzer {
    /// Returns whether anything is still moving.
    pub fn update(&mut self, tap: &AudioTap, playing: bool, dt: f32) -> bool {
        let target = if playing {
            self.band_levels(&tap.latest())
        } else {
            [0.0; BANDS]
        };
        self.ease_towards(&target, dt)
    }
    pub fn ease_towards(&mut self, target: &[f32; BANDS], dt: f32) -> bool {
        for (shown, target) in self.shown.iter_mut().zip(target) {
            let speed = if target > shown { 28.0 } else { 7.0 };
            *shown += (target - *shown) * (dt * speed).min(1.0);
        }
        self.shown.iter().any(|v| *v > 0.003)
    }
    fn band_levels(&self, samples: &[f32]) -> [f32; BANDS] {
        let mut data: Vec<_> = samples
            .iter()
            .zip(&self.window)
            .map(|(s, w)| Complex::new(s * w, 0.0))
            .collect();
        self.fft.process(&mut data);
        let norm = (4.0 / FFT_SIZE as f32).powi(2);
        let bin = SAMPLE_RATE / FFT_SIZE as f32;
        std::array::from_fn(|b| {
            let edge = |b: usize| {
                MIN_FREQUENCY * (MAX_FREQUENCY / MIN_FREQUENCY).powf(b as f32 / BANDS as f32)
            };
            let power = |i: usize| data[i.clamp(1, FFT_SIZE / 2 - 1)].norm_sqr() * norm;
            // Low bands are narrower than one FFT bin, so interpolate between bins.
            let between = |f: f32| {
                let at = f / bin;
                power(at as usize) * (1.0 - at.fract()) + power(at as usize + 1) * at.fract()
            };
            let (first, last) = (
                (edge(b) / bin).ceil() as usize,
                (edge(b + 1) / bin) as usize,
            );
            let peak = (first..=last)
                .map(power)
                .fold(between((edge(b) * edge(b + 1)).sqrt()), f32::max);
            let db = 10.0 * (peak + 1e-12).log10() + 6.0 * b as f32 / (BANDS - 1) as f32;
            let x = ((db + 55.0) / 55.0).clamp(0.0, 1.0);
            x * x.sqrt()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_tone_lights_up_its_own_band_and_silence_lights_none() {
        let tap = AudioTap::default();
        let mut analyzer = Analyzer::default();
        assert!(!analyzer.update(&tap, true, 0.1));
        let bytes: Vec<u8> = (0..4096)
            .flat_map(|i| {
                let sample = (2.0 * PI * 1000.0 * i as f32 / SAMPLE_RATE).sin() * 0.8;
                [sample, sample].into_iter().flat_map(f32::to_le_bytes)
            })
            .collect();
        tap.push(&bytes);
        analyzer.update(&tap, true, 0.1);
        let loudest = (0..BANDS)
            .max_by(|x, y| analyzer.shown[*x].total_cmp(&analyzer.shown[*y]))
            .unwrap();
        let expected = ((1000.0f32 / MIN_FREQUENCY).ln() / (MAX_FREQUENCY / MIN_FREQUENCY).ln()
            * BANDS as f32) as usize;
        assert!(
            loudest.abs_diff(expected) <= 1,
            "band {loudest}, expected {expected}"
        );
        assert!(analyzer.shown[loudest] > 0.7 && analyzer.shown[BANDS - 1] < 0.2);
        for _ in 0..60 {
            analyzer.update(&tap, false, 0.05);
        }
        assert!(analyzer.shown.iter().all(|v| *v < 0.003));
    }
}
