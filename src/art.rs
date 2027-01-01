//! Loads covers off the UI thread, caches them on disk, and drops unused ones from memory.
use crate::lock::lock;
use eframe::egui::{self, Color32, ColorImage, TextureHandle, TextureOptions};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, Mutex, mpsc},
    time::{Duration, Instant},
};

/// About a hundred covers of the usual size.
const MAX_LOADED_BYTES: usize = 64 << 20;
/// Covers drawn in one of the last frames may still be on the screen. The mini player can draw many
/// frames between two of the big window.
const RECENT_FRAMES: u64 = 60;
const MAX_CACHE_BYTES: u64 = 300 << 20;

pub struct Cover {
    pub texture: TextureHandle,
    /// A blurred copy for the player's background.
    pub backdrop: TextureHandle,
    pub tint: Color32,
}

impl Cover {
    fn bytes(&self) -> usize {
        // The smaller copies for drawing it small take up a third more.
        self.texture.byte_size() * 4 / 3 + self.backdrop.byte_size()
    }
}

enum Slot {
    Waiting,
    /// With the last frame that drew it.
    Ready(Arc<Cover>, u64),
    Failed(Instant),
}

struct Decoded {
    url: String,
    result: Option<(ColorImage, ColorImage, Color32)>,
}

pub struct Covers {
    slots: HashMap<String, Slot>,
    asks: mpsc::Sender<String>,
    ready: mpsc::Receiver<Decoded>,
    frame: u64,
}

impl Covers {
    pub fn new(folder: PathBuf, ctx: egui::Context) -> Self {
        let (asks, rx) = mpsc::channel::<String>();
        let (tx, ready) = mpsc::channel();
        let rx = Arc::new(Mutex::new(rx));
        let _ = std::fs::create_dir_all(&folder);
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(15))
            .build()
            .unwrap_or_default();
        let runtime = Arc::new(
            tokio::runtime::Builder::new_multi_thread()
                .worker_threads(1)
                .enable_all()
                .build()
                .expect("cover loader"),
        );
        for _ in 0..4 {
            let (rx, tx, folder, http, runtime, ctx) = (
                rx.clone(),
                tx.clone(),
                folder.clone(),
                http.clone(),
                runtime.clone(),
                ctx.clone(),
            );
            std::thread::spawn(move || {
                loop {
                    let Ok(url) = lock(&rx).recv() else {
                        return;
                    };
                    let result =
                        fetch(&runtime, &http, &folder, &url).and_then(|bytes| decode(&bytes));
                    // Remove unreadable files so they are fetched again.
                    if result.is_none()
                        && let Some(file) = cached_path(&folder, &url)
                    {
                        let _ = std::fs::remove_file(file);
                    }
                    if tx.send(Decoded { url, result }).is_err() {
                        return;
                    }
                    ctx.request_repaint();
                }
            });
        }
        std::thread::spawn(move || trim_cache(&folder));
        Self {
            slots: HashMap::new(),
            asks,
            ready,
            frame: 0,
        }
    }

    /// Uploads only a few covers per frame to keep scrolling smooth.
    pub fn update(&mut self, ctx: &egui::Context) {
        self.frame += 1;
        for _ in 0..6 {
            let Ok(done) = self.ready.try_recv() else {
                break;
            };
            let slot = match done.result {
                Some((image, backdrop, tint)) => {
                    let options = TextureOptions {
                        mipmap_mode: Some(egui::TextureFilter::Linear),
                        ..TextureOptions::LINEAR
                    };
                    Slot::Ready(
                        Arc::new(Cover {
                            texture: ctx.load_texture("cover", image, options),
                            backdrop: ctx.load_texture(
                                "backdrop",
                                backdrop,
                                TextureOptions::LINEAR,
                            ),
                            tint,
                        }),
                        self.frame,
                    )
                }
                None => Slot::Failed(Instant::now()),
            };
            self.slots.insert(done.url, slot);
            self.make_room();
            ctx.request_repaint();
        }
    }

    /// Drops the covers that weren't drawn for the longest time. They are still on disk.
    fn make_room(&mut self) {
        let mut loaded = 0;
        let mut old = vec![];
        for (url, slot) in &self.slots {
            if let Slot::Ready(cover, drawn_in) = slot {
                loaded += cover.bytes();
                if drawn_in + RECENT_FRAMES < self.frame {
                    old.push((*drawn_in, cover.bytes(), url.clone()));
                }
            }
        }
        old.sort();
        for (_, bytes, url) in old {
            if loaded <= MAX_LOADED_BYTES {
                break;
            }
            loaded -= bytes;
            self.slots.remove(&url);
        }
    }

    /// Unlike `get`, doesn't start loading it.
    pub fn is_ready(&self, url: &str) -> bool {
        matches!(self.slots.get(url), Some(Slot::Ready(..)))
    }

    pub fn get(&mut self, url: &str) -> Option<Arc<Cover>> {
        if url.is_empty() {
            return None;
        }
        match self.slots.get_mut(url) {
            Some(Slot::Ready(cover, drawn_in)) => {
                *drawn_in = self.frame;
                return Some(cover.clone());
            }
            Some(Slot::Waiting) => return None,
            Some(Slot::Failed(at)) if at.elapsed() < Duration::from_secs(20) => return None,
            _ => {}
        }
        self.slots.insert(url.to_owned(), Slot::Waiting);
        let _ = self.asks.send(url.to_owned());
        None
    }
}

fn cached_path(folder: &std::path::Path, url: &str) -> Option<PathBuf> {
    if url.starts_with("file://") {
        return None;
    }
    let name = url.rsplit('/').next().filter(|n| {
        !n.is_empty()
            && n.len() < 120
            && n.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    })?;
    Some(folder.join(name))
}

fn fetch(
    runtime: &tokio::runtime::Runtime,
    http: &reqwest::Client,
    folder: &std::path::Path,
    url: &str,
) -> Option<Vec<u8>> {
    if let Some(path) = url.strip_prefix("file://") {
        return std::fs::read(path).ok();
    }
    let file = cached_path(folder, url);
    if let Some(bytes) = file
        .as_ref()
        .and_then(|f| std::fs::read(f).ok())
        .filter(|b| !b.is_empty())
    {
        return Some(bytes);
    }
    if !url.starts_with("https://") {
        return None;
    }
    let bytes = runtime.block_on(async {
        let response = http.get(url).send().await.ok()?.error_for_status().ok()?;
        (response.content_length().unwrap_or(0) < 12 << 20).then_some(())?;
        response.bytes().await.ok()
    })?;
    if let Some(file) = file {
        let _ = std::fs::write(file.with_extension("part"), &bytes)
            .and_then(|()| std::fs::rename(file.with_extension("part"), &file));
    }
    Some(bytes.to_vec())
}

fn decode(bytes: &[u8]) -> Option<(ColorImage, ColorImage, Color32)> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(200 << 20);
    reader.limits(limits);
    let mut picture = reader.decode().ok()?.to_rgb8();
    if picture.width() != picture.height() {
        let side = picture.width().min(picture.height()).max(1);
        let (x, y) = ((picture.width() - side) / 2, (picture.height() - side) / 2);
        picture = image::imageops::crop_imm(&picture, x, y, side, side).to_image();
    }
    if picture.width() > 640 {
        picture = image::imageops::thumbnail(&picture, 640, 640);
    }
    let small = image::imageops::thumbnail(&picture, 32, 32);
    let tint = background_tint(&small);
    let mut soft = image::imageops::blur(&small, 5.0);
    for pixel in soft.pixels_mut() {
        // Dark enough for white text on any cover.
        let light = luminance(pixel.0);
        let scale = if light > 96.0 { 96.0 / light } else { 1.0 };
        for (channel, value) in pixel.0.iter_mut().enumerate() {
            let own = [tint.r(), tint.g(), tint.b()][channel] as f32;
            *value = ((*value as f32 * 0.75 + own * 0.25) * scale) as u8;
        }
    }
    let soft = image::imageops::resize(&soft, 128, 128, image::imageops::FilterType::CatmullRom);
    let image = |p: &image::RgbImage| {
        ColorImage::from_rgb([p.width() as usize, p.height() as usize], p.as_raw())
    };
    Some((image(&picture), image(&soft), tint))
}

fn luminance([r, g, b]: [u8; 3]) -> f32 {
    0.299 * r as f32 + 0.587 * g as f32 + 0.114 * b as f32
}

/// The average colour, weighted towards vivid pixels.
fn background_tint(small: &image::RgbImage) -> Color32 {
    let mut sum = [0.0f32; 3];
    let mut total_weight = 0.0;
    for pixel in small.pixels() {
        let [r, g, b] = pixel.0;
        let vivid = (r.max(g).max(b) - r.min(g).min(b)) as f32 / 255.0;
        let weight = 0.04 + vivid * vivid;
        for (s, c) in sum.iter_mut().zip([r, g, b]) {
            *s += c as f32 * weight;
        }
        total_weight += weight;
    }
    let [r, g, b] = sum.map(|s| s / f32::max(total_weight, 0.001));
    let scale = (110.0 / luminance([r as u8, g as u8, b as u8]).max(1.0)).min(1.0);
    Color32::from_rgb((r * scale) as u8, (g * scale) as u8, (b * scale) as u8)
}

/// Removes the oldest covers first.
fn trim_cache(folder: &std::path::Path) {
    let mut files: Vec<_> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|f| {
            let meta = f.metadata().ok()?;
            meta.is_file().then(|| {
                (
                    meta.modified().unwrap_or(std::time::UNIX_EPOCH),
                    meta.len(),
                    f.path(),
                )
            })
        })
        .collect();
    let mut size: u64 = files.iter().map(|f| f.1).sum();
    files.sort();
    for (_, len, path) in files {
        if size <= MAX_CACHE_BYTES {
            break;
        }
        if std::fs::remove_file(path).is_ok() {
            size -= len;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bright_covers_still_give_a_dark_enough_background() {
        let white = image::RgbImage::from_pixel(300, 200, image::Rgb([255, 255, 255]));
        let mut png = std::io::Cursor::new(Vec::new());
        white.write_to(&mut png, image::ImageFormat::Png).unwrap();
        let (cover, soft, tint) = decode(png.get_ref()).unwrap();
        assert_eq!(cover.resolution(), [200, 200]);
        assert!(soft.pixels().iter().all(|p| p.r() <= 100));
        assert!(tint.r() <= 111);
        assert!(decode(b"not a picture").is_none());
    }

    #[test]
    fn a_broken_saved_cover_is_fetched_again() {
        let folder =
            std::env::temp_dir().join(format!("ghostify-covers-{:016x}", rand::random::<u64>()));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("broken"), b"half a picture").unwrap();
        let mut covers = Covers::new(folder.clone(), egui::Context::default());
        covers.get("http://nowhere/broken");
        for _ in 0..100 {
            std::thread::sleep(Duration::from_millis(20));
            covers.update(&egui::Context::default());
            if matches!(covers.slots["http://nowhere/broken"], Slot::Failed(_)) {
                break;
            }
        }
        assert!(!folder.join("broken").exists());
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn covers_that_are_out_of_sight_make_room_for_new_ones() {
        let ctx = egui::Context::default();
        let folder =
            std::env::temp_dir().join(format!("ghostify-room-{:016x}", rand::random::<u64>()));
        let mut covers = Covers::new(folder.clone(), ctx.clone());
        let picture = |side| ColorImage::filled([side; 2], Color32::WHITE);
        let one = Arc::new(Cover {
            texture: ctx.load_texture("cover", picture(640), TextureOptions::LINEAR),
            backdrop: ctx.load_texture("backdrop", picture(128), TextureOptions::LINEAR),
            tint: Color32::WHITE,
        });
        let fitting = MAX_LOADED_BYTES / one.bytes();
        for n in 0..fitting + 10 {
            let slot = Slot::Ready(one.clone(), n as u64);
            covers.slots.insert(n.to_string(), slot);
        }
        covers.make_room();
        assert_eq!(covers.slots.len(), fitting + 10, "all may be on the screen");
        covers.frame = 1000;
        covers.get("0");
        covers.make_room();
        assert_eq!(covers.slots.len(), fitting);
        assert!(covers.slots.contains_key("0") && !covers.slots.contains_key("1"));
        ctx.tex_manager().write().take_delta().clear();
        std::fs::remove_dir_all(folder).unwrap();
    }
}
