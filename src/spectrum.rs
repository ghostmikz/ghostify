//! Records the player's own PipeWire stream for the visualizer. Playback never depends on it.
use rustfft::{Fft, FftPlanner, num_complex::Complex};
use serde_json::Value;
use std::{
    f32::consts::PI,
    process::Stdio,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::{io::AsyncReadExt, process::Command};

pub const BANDS: usize = 72;
const FFT_SIZE: usize = 4096;
const SAMPLE_RATE: f32 = 48_000.0;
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
    fn is_watched(&self) -> bool {
        self.wanted.load(Ordering::Relaxed)
            && self
                .last_watched_at
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .elapsed()
                < Duration::from_secs(2)
    }
    fn clear(&self) {
        self.ring
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .fill(0.0);
    }
    fn latest(&self) -> Vec<f32> {
        self.ring.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

pub async fn record_while_watched(tap: Arc<AudioTap>) {
    let mut wait = Duration::from_secs(1);
    loop {
        tokio::time::sleep(Duration::from_millis(250)).await;
        let pid = tap.pid.load(Ordering::Relaxed);
        if pid == 0 || !tap.is_watched() {
            continue;
        }
        let Some(serial) = find_stream(pid).await else {
            tokio::time::sleep(wait).await;
            wait = (wait * 2).min(Duration::from_secs(8));
            continue;
        };
        let started = std::time::Instant::now();
        if let Err(error) = record_stream(&tap, serial, pid).await {
            log::debug!("Visualizer: {error}");
        }
        tap.clear();
        if started.elapsed() > Duration::from_secs(3) {
            wait = Duration::from_secs(1);
        } else if tap.is_watched() {
            // Back off when recording ends immediately.
            tokio::time::sleep(wait).await;
            wait = (wait * 2).min(Duration::from_secs(30));
        }
    }
}
async fn find_stream(pid: u32) -> Option<u64> {
    let output = tokio::time::timeout(
        Duration::from_secs(4),
        Command::new("pw-dump").kill_on_drop(true).output(),
    )
    .await
    .ok()?
    .ok()?;
    stream_serial(&serde_json::from_slice(&output.stdout).ok()?, pid)
}
fn stream_serial(dump: &Value, pid: u32) -> Option<u64> {
    let same = |v: &Value| {
        v.as_u64() == Some(pid.into()) || v.as_str().and_then(|s| s.parse().ok()) == Some(pid)
    };
    let objects = dump.as_array()?;
    let props = |o: &'_ Value| o["info"]["props"].clone();
    let clients: Vec<u64> = objects
        .iter()
        .filter(|o| {
            let properties = props(o);
            o["type"] == "PipeWire:Interface:Client"
                && (same(&properties["application.process.id"])
                    || same(&properties["pipewire.sec.pid"]))
        })
        .filter_map(|o| o["id"].as_u64())
        .collect();
    objects.iter().find_map(|o| {
        let properties = props(o);
        let ours = same(&properties["application.process.id"])
            || properties["client.id"]
                .as_u64()
                .is_some_and(|c| clients.contains(&c));
        // The client object has the same media class, but only the node can be recorded.
        (o["type"] == "PipeWire:Interface:Node"
            && properties["media.class"] == "Stream/Output/Audio"
            && ours)
            .then(|| properties["object.serial"].as_u64())?
    })
}
/// `Internal` keeps the desktop from showing its microphone icon.
const RECORDER_PROPERTIES: &str = "{ media.class=Stream/Input/Audio/Internal \
    node.name=ghostify-visualizer node.passive=true node.dont-reconnect=true \
    node.dont-fallback=true }";

async fn record_stream(tap: &AudioTap, serial: u64, pid: u32) -> anyhow::Result<()> {
    let mut child = Command::new("pw-record")
        .args(["--target", &serial.to_string(), "--raw"])
        .args(["--format", "f32", "--rate", "48000", "--channels", "2"])
        .args(["--latency", "20ms", "-P", RECORDER_PROPERTIES, "-"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()?;
    let mut out = child
        .stdout
        .take()
        .ok_or_else(|| anyhow::anyhow!("no output"))?;
    let mut buffer = vec![0u8; 16_384];
    let mut held = 0;
    loop {
        if !tap.is_watched() || tap.pid.load(Ordering::Relaxed) != pid {
            break;
        }
        match tokio::time::timeout(Duration::from_millis(700), out.read(&mut buffer[held..])).await
        {
            Ok(Ok(0)) | Ok(Err(_)) => break,
            Ok(Ok(n)) => {
                held += n;
                let whole = held / 8 * 8;
                tap.push(&buffer[..whole]);
                buffer.copy_within(whole..held, 0);
                held -= whole;
            }
            // No data arrives while paused.
            Err(_) => tap.clear(),
        }
    }
    let _ = child.kill().await;
    Ok(())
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
    use serde_json::json;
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
    #[test]
    fn only_the_players_own_stream_is_picked() {
        let dump = json!([
            {"id": 5, "type": "PipeWire:Interface:Client", "info": {"props": {
                "pipewire.sec.pid": 42,
                "application.process.id": 42,
                "media.class": "Stream/Output/Audio",
                "object.serial": 89,
            }}},
            {"id": 8, "type": "PipeWire:Interface:Node", "info": {"props": {
                "media.class": "Stream/Output/Audio",
                "application.process.id": "7",
                "object.serial": 80,
            }}},
            {"id": 9, "type": "PipeWire:Interface:Node", "info": {"props": {
                "media.class": "Stream/Output/Audio",
                "client.id": 5,
                "object.serial": 90,
            }}},
        ]);
        assert_eq!(stream_serial(&dump, 42), Some(90));
        assert_eq!(stream_serial(&dump, 7), Some(80));
        assert_eq!(stream_serial(&dump, 1), None);
    }

    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "needs PipeWire"]
    async fn real_stream_is_heard_without_being_moved() {
        let properties = "{ factory.name=support.null-audio-sink node.name=ghostify-silent \
            media.class=Audio/Sink object.linger=false audio.position=[FL FR] }";
        let mut sink = Command::new("pw-cli")
            .args(["-m", "create-node", "adapter", properties])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        tokio::time::sleep(Duration::from_millis(700)).await;
        let file = std::env::temp_dir().join(format!("ghostify-tone-{}.wav", std::process::id()));
        let tone: Vec<u8> = (0..48_000 * 12)
            .flat_map(|i| {
                (((2.0 * PI * 1000.0 * i as f32 / SAMPLE_RATE).sin() * 16_000.0) as i16)
                    .to_le_bytes()
            })
            .collect();
        let (size, rate) = (tone.len() as u32, 48_000u32);
        let mut wav = [
            b"RIFF".as_slice(),
            &(size + 36).to_le_bytes(),
            b"WAVEfmt ",
            &16u32.to_le_bytes(),
            &[1, 0, 1, 0],
            &rate.to_le_bytes(),
            &(rate * 2).to_le_bytes(),
            &[2, 0, 16, 0],
            b"data",
            &size.to_le_bytes(),
        ]
        .concat();
        wav.extend(tone);
        std::fs::write(&file, wav).unwrap();
        let mut song = Command::new("pw-play")
            .args(["--target", "ghostify-silent"])
            // Otherwise the tone plays at whatever volume the desktop remembers for pw-play.
            .args(["-P", "{ state.restore-props=false }"])
            .arg(&file)
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        tokio::time::sleep(Duration::from_millis(500)).await;
        let tap = Arc::new(AudioTap::default());
        tap.pid.store(song.id().unwrap(), Ordering::Relaxed);
        let task = tokio::spawn(record_while_watched(tap.clone()));
        let mut analyzer = Analyzer::default();
        let mut heard = false;
        for _ in 0..60 {
            tokio::time::sleep(Duration::from_millis(50)).await;
            tap.set_watched(true);
            analyzer.update(&tap, true, 0.05);
            heard |= analyzer.shown.iter().any(|v| *v > 0.6);
        }
        let playing = song.try_wait().unwrap().is_none();
        tokio::time::sleep(Duration::from_millis(2900)).await;
        let quiet = tap.latest().iter().all(|s| *s == 0.0);
        task.abort();
        let _ = song.kill().await;
        let _ = sink.kill().await;
        std::fs::remove_file(file).unwrap();
        assert!(
            heard && playing && quiet,
            "heard {heard}, still playing {playing}, let go {quiet}"
        );
    }
}
