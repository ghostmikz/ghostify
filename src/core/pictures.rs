//! Pictures the user made of a song, or picked for a playlist.
use super::*;
use image::{DynamicImage, ImageDecoder, ImageReader, codecs::jpeg::JpegEncoder};

/// Spotify takes 256 KB of Base64, which is a third longer than the picture.
const LARGEST_COVER: usize = 256 * 1024 / 4 * 3;
const COVER_SIDE: u32 = 640;

/// A cover that can be uploaded.
#[derive(Clone, Debug)]
pub struct NewCover {
    pub jpeg: Vec<u8>,
    pub side: usize,
    /// Red, green and blue, row by row.
    pub pixels: Vec<u8>,
}

pub fn prepare_cover(core: &Core, playlist: String, picture: &std::path::Path) {
    let cover = make_cover(picture);
    if let Err(error) = &cover {
        log::warn!("Couldn't use a picture as a cover: {error}");
    }
    core.send_news(News::CoverReady(playlist, cover.ok()));
}

/// Cuts the picture to a square and makes it small enough for Spotify.
fn make_cover(picture: &std::path::Path) -> anyhow::Result<NewCover> {
    let reader = ImageReader::open(picture)?.with_guessed_format()?;
    let mut decoder = reader.into_decoder()?;
    let orientation = decoder.orientation()?;
    let mut image = DynamicImage::from_decoder(decoder)?;
    image.apply_orientation(orientation);
    let shorter = image.width().min(image.height());
    let side = shorter.min(COVER_SIDE);
    let square = image
        .resize_to_fill(side, side, image::imageops::FilterType::CatmullRom)
        .to_rgb8();
    for quality in [92, 85, 75, 60, 45, 30, 15] {
        let mut jpeg = vec![];
        JpegEncoder::new_with_quality(&mut jpeg, quality).encode_image(&square)?;
        if jpeg.len() <= LARGEST_COVER {
            return Ok(NewCover {
                jpeg,
                side: side as usize,
                pixels: square.into_raw(),
            });
        }
    }
    anyhow::bail!("it's too large")
}

/// Saves without replacing another picture.
pub fn save_picture(core: &Core, name: &str, size: [u32; 2], pixels: &[u8]) {
    let saved = platform::pictures_dir()
        .map(|folder| free_path(&folder, &file_name(name)))
        .and_then(|path| write_picture(path, size, pixels));
    if let Err(error) = &saved {
        log::warn!("Couldn't save a picture: {error}");
    }
    core.send_news(News::PictureSaved(saved.ok()));
}

fn write_picture(
    path: PathBuf,
    [width, height]: [u32; 2],
    pixels: &[u8],
) -> anyhow::Result<PathBuf> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    image::save_buffer(&path, pixels, width, height, image::ColorType::Rgba8)?;
    Ok(path)
}

/// Windows allows the fewest characters, so its rules fit everywhere.
fn file_name(name: &str) -> String {
    let allowed: String = name
        .chars()
        .map(|c| {
            if c.is_control() || r#"\/:*?"<>|"#.contains(c) {
                ' '
            } else {
                c
            }
        })
        .collect();
    let words: Vec<&str> = allowed.split_whitespace().collect();
    let short: String = words.join(" ").chars().take(60).collect();
    let tidy = short.trim_matches(['.', ' ']);
    if tidy.is_empty() {
        "Ghostify".into()
    } else {
        tidy.into()
    }
}

fn free_path(folder: &std::path::Path, name: &str) -> PathBuf {
    let numbered = (2..).map(|n| folder.join(format!("{name} {n}.png")));
    std::iter::once(folder.join(format!("{name}.png")))
        .chain(numbered)
        .find(|path| !path.exists())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn any_picture_becomes_a_square_cover_small_enough_for_spotify() {
        let folder = std::env::temp_dir().join(format!("ghostify-cover-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        // Noise is the hardest to make small.
        let noise = image::RgbImage::from_fn(1500, 900, |_, _| image::Rgb(rand::random()));
        let file = folder.join("noise.png");
        noise.save(&file).unwrap();
        let cover = make_cover(&file).unwrap();
        assert_eq!((cover.side, cover.pixels.len()), (640, 640 * 640 * 3));
        assert!(cover.jpeg.len() <= LARGEST_COVER);
        let read = image::load_from_memory(&cover.jpeg).unwrap();
        assert_eq!((read.width(), read.height()), (640, 640));

        let small = folder.join("small.png");
        image::RgbaImage::new(90, 40).save(&small).unwrap();
        assert_eq!(make_cover(&small).unwrap().side, 40);
        std::fs::write(folder.join("text.jpg"), "no picture").unwrap();
        assert!(make_cover(&folder.join("text.jpg")).is_err());
        std::fs::remove_dir_all(folder).unwrap();
    }
}
