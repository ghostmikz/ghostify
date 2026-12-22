//! Listens in on the player's sound for the visualizer.
//!
//! PipeWire hands a copy of the player's stream to a small recorder process.
//! The music itself never passes through here: if this fails, the bars go
//! still and the song plays on.
use rustfft::{Fft, FftPlanner, num_complex::Complex};
use serde_json::Value;
use std::{f32::consts::PI, sync::{Arc, Mutex, atomic::{AtomicBool, AtomicU32, Ordering}}, time::{Duration, Instant}};
use tokio::{io::AsyncReadExt, process::Command};

pub const BANDS: usize = 72;
const SIZE: usize = 4096;
const RATE: f32 = 48_000.0;
const LOW: f32 = 40.0;
const HIGH: f32 = 16_000.0;

/// The most recent sound, shared between the recorder and the picture.
pub struct Tap {
    ring: Mutex<Vec<f32>>,
    /// Whether anyone is looking, and when they last did. Nothing records otherwise.
    wanted: AtomicBool,
    looked: Mutex<Instant>,
    pub pid: AtomicU32,
}
impl Default for Tap {
    fn default() -> Self {
        Self { ring: Mutex::new(vec![0.0; SIZE]), wanted: AtomicBool::new(false), looked: Mutex::new(Instant::now()), pid: AtomicU32::new(0) }
    }
}
impl Tap {
    pub fn push(&self, bytes: &[u8]) {
        let mono: Vec<f32> = bytes.chunks_exact(8).map(|f| {
            let at = |i| f32::from_le_bytes([f[i], f[i + 1], f[i + 2], f[i + 3]]);
            (at(0) + at(4)) / 2.0
        }).collect();
        let mut ring = self.ring.lock().unwrap_or_else(|e| e.into_inner());
        let new = mono.len().min(SIZE);
        ring.drain(..new);
        ring.extend_from_slice(&mono[mono.len() - new..]);
    }
    /// Said again with every picture drawn, so a window that's out of sight stops the recording.
    pub fn look(&self, on: bool) {
        self.wanted.store(on, Ordering::Relaxed);
        if on { *self.looked.lock().unwrap_or_else(|e| e.into_inner()) = Instant::now(); }
    }
    fn watched(&self) -> bool {
        self.wanted.load(Ordering::Relaxed) && self.looked.lock().unwrap_or_else(|e| e.into_inner()).elapsed() < Duration::from_secs(2)
    }
    fn clear(&self) {
        self.ring.lock().unwrap_or_else(|e| e.into_inner()).fill(0.0);
    }
    fn latest(&self) -> Vec<f32> {
        self.ring.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

pub async fn listen(tap: Arc<Tap>) {
    let mut wait = Duration::from_secs(1);
    loop {
        tokio::time::sleep(Duration::from_millis(250)).await;
        let pid = tap.pid.load(Ordering::Relaxed);
        if pid == 0 || !tap.watched() {
            continue;
        }
        let Some(serial) = find(pid).await else {
            tokio::time::sleep(wait).await;
            wait = (wait * 2).min(Duration::from_secs(8));
            continue;
        };
        let started = std::time::Instant::now();
        if let Err(error) = record(&tap, serial, pid).await {
            log::debug!("Visualizer: {error}");
        }
        tap.clear();
        if started.elapsed() > Duration::from_secs(3) {
            wait = Duration::from_secs(1);
        } else if tap.watched() {
            // It ended at once, so trying again right away would only do the same.
            tokio::time::sleep(wait).await;
            wait = (wait * 2).min(Duration::from_secs(30));
        }
    }
}
async fn find(pid: u32) -> Option<u64> {
    let output = tokio::time::timeout(Duration::from_secs(4), Command::new("pw-dump").kill_on_drop(true).output()).await.ok()?.ok()?;
    stream_of(&serde_json::from_slice(&output.stdout).ok()?, pid)
}
/// The serial of the sound stream that belongs to `pid`.
fn stream_of(dump: &Value, pid: u32) -> Option<u64> {
    let same = |v: &Value| v.as_u64() == Some(pid.into()) || v.as_str().and_then(|s| s.parse().ok()) == Some(pid);
    let objects = dump.as_array()?;
    let props = |o: &'_ Value| o["info"]["props"].clone();
    let clients: Vec<u64> = objects.iter().filter(|o| {
        let p = props(o);
        o["type"] == "PipeWire:Interface:Client" && (same(&p["application.process.id"]) || same(&p["pipewire.sec.pid"]))
    }).filter_map(|o| o["id"].as_u64()).collect();
    objects.iter().find_map(|o| {
        let p = props(o);
        let ours = same(&p["application.process.id"]) || p["client.id"].as_u64().is_some_and(|c| clients.contains(&c));
        // The player's own client entry carries the same media class, but only the node can be heard.
        (o["type"] == "PipeWire:Interface:Node" && p["media.class"] == "Stream/Output/Audio" && ours).then(|| p["object.serial"].as_u64())?
    })
}
/// Marked internal, since this is the player's own sound and never a microphone:
/// otherwise the desktop shows its microphone icon.
async fn record(tap: &Tap, serial: u64, pid: u32) -> anyhow::Result<()> {
    let mut child = Command::new("pw-record")
        .args(["--target", &serial.to_string(), "--raw", "--format", "f32", "--rate", "48000", "--channels", "2", "--latency", "20ms"])
        .args(["-P", "{ media.class=Stream/Input/Audio/Internal node.name=ghostly-visualizer node.passive=true node.dont-reconnect=true node.dont-fallback=true }", "-"])
        .stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null())
        .kill_on_drop(true).spawn()?;
    let mut out = child.stdout.take().ok_or_else(|| anyhow::anyhow!("no output"))?;
    let mut buffer = vec![0u8; 16_384];
    let mut held = 0;
    loop {
        if !tap.watched() || tap.pid.load(Ordering::Relaxed) != pid {
            break;
        }
        match tokio::time::timeout(Duration::from_millis(700), out.read(&mut buffer[held..])).await {
            Ok(Ok(0)) | Ok(Err(_)) => break,
            Ok(Ok(n)) => {
                held += n;
                let whole = held / 8 * 8;
                tap.push(&buffer[..whole]);
                buffer.copy_within(whole..held, 0);
                held -= whole;
            }
            // Paused: nothing comes, and nothing should be shown.
            Err(_) => tap.clear(),
        }
    }
    let _ = child.kill().await;
    Ok(())
}

/// Ghostly's analysis: bands spaced like hearing, quick to rise, slow to fall.
pub struct Analyzer {
    fft: Arc<dyn Fft<f32>>,
    window: Vec<f32>,
    pub shown: [f32; BANDS],
}
impl Default for Analyzer {
    fn default() -> Self {
        Self {
            fft: FftPlanner::new().plan_fft_forward(SIZE),
            window: (0..SIZE).map(|i| 0.5 - 0.5 * (2.0 * PI * i as f32 / (SIZE - 1) as f32).cos()).collect(),
            shown: [0.0; BANDS],
        }
    }
}
impl Analyzer {
    /// Moves the bars on by `dt` seconds. True while anything still moves.
    pub fn step(&mut self, tap: &Tap, playing: bool, dt: f32) -> bool {
        let target = if playing { self.levels(&tap.latest()) } else { [0.0; BANDS] };
        self.ease(&target, dt)
    }
    pub fn ease(&mut self, target: &[f32; BANDS], dt: f32) -> bool {
        for (shown, target) in self.shown.iter_mut().zip(target) {
            let speed = if target > shown { 28.0 } else { 7.0 };
            *shown += (target - *shown) * (dt * speed).min(1.0);
        }
        self.shown.iter().any(|v| *v > 0.003)
    }
    fn levels(&self, samples: &[f32]) -> [f32; BANDS] {
        let mut data: Vec<_> = samples.iter().zip(&self.window).map(|(s, w)| Complex::new(s * w, 0.0)).collect();
        self.fft.process(&mut data);
        let norm = (4.0 / SIZE as f32).powi(2);
        let bin = RATE / SIZE as f32;
        std::array::from_fn(|b| {
            let edge = |b: usize| LOW * (HIGH / LOW).powf(b as f32 / BANDS as f32);
            let power = |i: usize| data[i.clamp(1, SIZE / 2 - 1)].norm_sqr() * norm;
            // The lowest bands are narrower than what was measured, so they're read in between.
            let between = |f: f32| {
                let at = f / bin;
                power(at as usize) * (1.0 - at.fract()) + power(at as usize + 1) * at.fract()
            };
            let (first, last) = ((edge(b) / bin).ceil() as usize, (edge(b + 1) / bin) as usize);
            let peak = (first..=last).map(power).fold(between((edge(b) * edge(b + 1)).sqrt()), f32::max);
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
        let tap = Tap::default();
        let mut a = Analyzer::default();
        assert!(!a.step(&tap, true, 0.1));
        let bytes: Vec<u8> = (0..4096).flat_map(|i| {
            let s = (2.0 * PI * 1000.0 * i as f32 / RATE).sin() * 0.8;
            [s, s].into_iter().flat_map(f32::to_le_bytes)
        }).collect();
        tap.push(&bytes);
        a.step(&tap, true, 0.1);
        let loudest = (0..BANDS).max_by(|x, y| a.shown[*x].total_cmp(&a.shown[*y])).unwrap();
        let expected = ((1000.0f32 / LOW).ln() / (HIGH / LOW).ln() * BANDS as f32) as usize;
        assert!(loudest.abs_diff(expected) <= 1, "band {loudest}, expected {expected}");
        assert!(a.shown[loudest] > 0.7 && a.shown[BANDS - 1] < 0.2);
        for _ in 0..60 { a.step(&tap, false, 0.05); }
        assert!(a.shown.iter().all(|v| *v < 0.003));
    }
    #[test]
    fn only_the_players_own_stream_is_picked() {
        let dump = json!([
            {"id":5,"type":"PipeWire:Interface:Client","info":{"props":{"pipewire.sec.pid":42,"application.process.id":42,"media.class":"Stream/Output/Audio","object.serial":89}}},
            {"id":8,"type":"PipeWire:Interface:Node","info":{"props":{"media.class":"Stream/Output/Audio","application.process.id":"7","object.serial":80}}},
            {"id":9,"type":"PipeWire:Interface:Node","info":{"props":{"media.class":"Stream/Output/Audio","client.id":5,"object.serial":90}}}]);
        assert_eq!(stream_of(&dump, 42), Some(90));
        assert_eq!(stream_of(&dump, 7), Some(80));
        assert_eq!(stream_of(&dump, 1), None);
    }

    /// A real stream on a silent output: found by its process, heard, and let go.
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "needs PipeWire"]
    async fn real_stream_is_heard_without_being_moved() {
        let mut sink = Command::new("pw-cli").args(["-m", "create-node", "adapter", "{ factory.name=support.null-audio-sink node.name=ghostly-silent media.class=Audio/Sink object.linger=false audio.position=[FL FR] }"])
            .stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::null()).kill_on_drop(true).spawn().unwrap();
        tokio::time::sleep(Duration::from_millis(700)).await;
        let file = std::env::temp_dir().join(format!("ghostly-tone-{}.wav", std::process::id()));
        let tone: Vec<u8> = (0..48_000 * 12).flat_map(|i| (((2.0 * PI * 1000.0 * i as f32 / RATE).sin() * 16_000.0) as i16).to_le_bytes()).collect();
        let (size, rate) = (tone.len() as u32, 48_000u32);
        let mut wav = [b"RIFF".as_slice(), &(size + 36).to_le_bytes(), b"WAVEfmt ", &16u32.to_le_bytes(), &[1, 0, 1, 0], &rate.to_le_bytes(), &(rate * 2).to_le_bytes(), &[2, 0, 16, 0], b"data", &size.to_le_bytes()].concat();
        wav.extend(tone);
        std::fs::write(&file, wav).unwrap();
        let mut song = Command::new("pw-play").args(["--target", "ghostly-silent"]).arg(&file).kill_on_drop(true).spawn().unwrap();
        tokio::time::sleep(Duration::from_millis(500)).await;
        let tap = Arc::new(Tap::default());
        tap.pid.store(song.id().unwrap(), Ordering::Relaxed);
        let task = tokio::spawn(listen(tap.clone()));
        let mut analyzer = Analyzer::default();
        let mut heard = false;
        for _ in 0..60 {
            tokio::time::sleep(Duration::from_millis(50)).await;
            tap.look(true);
            analyzer.step(&tap, true, 0.05);
            heard |= analyzer.shown.iter().any(|v| *v > 0.6);
        }
        let playing = song.try_wait().unwrap().is_none();
        // Nobody looks any more, as when the window is minimized.
        tokio::time::sleep(Duration::from_millis(2900)).await;
        let quiet = tap.latest().iter().all(|s| *s == 0.0);
        task.abort();
        let _ = song.kill().await;
        let _ = sink.kill().await;
        std::fs::remove_file(file).unwrap();
        assert!(heard && playing && quiet, "heard {heard}, still playing {playing}, let go {quiet}");
    }
}
