//! The record's sixteen finishes. The patterns come from Ghostly for Android, which adapted them
//! from ReChord (https://github.com/dabestakoh/ReChord, GPLv3).
use super::{theme::rasterize_svg, *};
use crate::store::{Finish, WaxColor};
use eframe::egui::{ColorImage, TextureHandle, TextureId};
use rand::{Rng, SeedableRng, rngs::StdRng};
use std::{
    f32::consts::TAU,
    fmt::Write,
    hash::{DefaultHasher, Hash, Hasher},
    sync::mpsc,
};

pub const BLACK_WAX: Color32 = Color32::from_rgb(23, 24, 26);
/// The patterns are drawn on a disc with this radius, centred on zero.
const RADIUS: f32 = 1000.0;
/// Enough slices for a sweep of colours to look smooth.
const SWEEP_SLICES: usize = 360;
const SMOOTH: egui::TextureOptions = egui::TextureOptions {
    mipmap_mode: Some(egui::TextureFilter::Linear),
    ..egui::TextureOptions::LINEAR
};

#[derive(Clone, Copy, Debug, PartialEq)]
struct Inks {
    base: Color32,
    tint: Color32,
    dark: Color32,
    accent: Color32,
}

impl Inks {
    fn new(finish: Finish, color: WaxColor, cover: Color32) -> Self {
        if finish == Finish::Gold {
            return Self {
                base: Color32::from_rgb(200, 160, 66),
                tint: Color32::from_rgb(247, 226, 156),
                dark: Color32::from_rgb(107, 78, 18),
                accent: Color32::from_rgb(230, 195, 103),
            };
        }
        let black = color == WaxColor::Black || !finish.is_tintable();
        let base = if black {
            BLACK_WAX
        } else {
            mix_colors(brighten(cover), Color32::from_rgb(20, 20, 22), 0.16)
        };
        let tint = mix_colors(base, Color32::WHITE, if black { 0.44 } else { 0.6 });
        Self {
            base,
            tint,
            dark: mix_colors(base, Color32::BLACK, 0.72),
            accent: mix_colors(
                tint,
                Color32::from_rgb(231, 211, 163),
                if black { 0.25 } else { 0.15 },
            ),
        }
    }
}

type Key = (Finish, Inks, u64);

/// The wax of the record being shown. Some finishes take too long to draw between two frames, so
/// the last one stays until the next is ready.
#[derive(Default)]
pub struct Wax {
    shown: Option<(Key, TextureHandle)>,
    drawing: Option<(Key, mpsc::Receiver<ColorImage>)>,
}

impl Wax {
    /// `cover` is the cover's colour, once it has loaded.
    pub fn texture(
        &mut self,
        ctx: &egui::Context,
        finish: Finish,
        color: WaxColor,
        cover: Option<Color32>,
        album: &str,
    ) -> Option<TextureId> {
        let needs_cover = color == WaxColor::Cover && finish.is_tintable();
        if let Some(cover) = cover.or((!needs_cover).then_some(BLACK_WAX)) {
            let inks = Inks::new(finish, color, cover);
            self.prepare(ctx, (finish, inks, seed_for(finish, album)));
        }
        self.shown.as_ref().map(|(_, texture)| texture.id())
    }

    /// The finish on screen now, even if a new one is still being drawn.
    pub fn current(&self) -> Option<TextureHandle> {
        self.shown.as_ref().map(|(_, texture)| texture.clone())
    }

    fn prepare(&mut self, ctx: &egui::Context, key: Key) {
        if let Some((drawn, picture)) = &self.drawing
            && let Ok(picture) = picture.try_recv()
        {
            self.shown = Some((*drawn, ctx.load_texture("wax", picture, SMOOTH)));
            self.drawing = None;
        }
        let is_wanted = |other: Option<Key>| other == Some(key);
        if is_wanted(self.shown.as_ref().map(|s| s.0))
            || is_wanted(self.drawing.as_ref().map(|d| d.0))
        {
            return;
        }
        let (done, picture) = mpsc::channel();
        self.drawing = Some((key, picture));
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let (finish, inks, seed) = key;
            // Nobody waits for it any more if the song changed meanwhile.
            let _ = done.send(render(finish, &inks, seed, 800));
            ctx.request_repaint();
        });
    }
}

struct Drawing {
    svg: String,
    gradients: usize,
}

impl Drawing {
    fn new(finish: Finish, inks: &Inks, seed: u64) -> Self {
        let mut drawing = Self {
            svg: format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="{0}" height="{0}" viewBox="-{RADIUS} -{RADIUS} {0} {0}">"#,
                RADIUS * 2.0
            ),
            gradients: 0,
        };
        let opacity = match finish {
            Finish::Translucent => 0.42,
            Finish::Smoked => 0.62,
            Finish::Glitter => 0.78,
            _ => 1.0,
        };
        drawing.flood(&paint("fill", inks.base, opacity));
        drawing.pattern(finish, inks, &mut StdRng::seed_from_u64(seed));
        drawing
    }

    fn into_svg(mut self) -> String {
        self.svg.push_str("</svg>");
        self.svg
    }

    fn pattern(&mut self, finish: Finish, inks: &Inks, random: &mut StdRng) {
        let Inks {
            base,
            tint,
            dark,
            accent,
        } = *inks;
        let mix = mix_colors;
        match finish {
            Finish::Plain => {}
            Finish::Translucent => self.glassy(inks),
            Finish::Smoked => {
                self.glassy(inks);
                self.clouds(random, 0.72, |i| {
                    if i % 3 == 0 {
                        mix(dark, Color32::BLACK, 0.35)
                    } else {
                        dark
                    }
                });
            }
            Finish::Marbled | Finish::Swirl => self.veins(finish, inks, random),
            Finish::Galaxy => {
                self.flood(&paint("fill", dark, 1.0));
                self.clouds(random, 0.78, |i| match i % 3 {
                    0 => tint,
                    1 => mix(tint, Color32::from_rgb(141, 87, 189), 0.58),
                    _ => mix(accent, Color32::from_rgb(71, 146, 184), 0.48),
                });
                for (at, amount) in specks(random, 150) {
                    self.dot(at, 3.6 * amount, Color32::WHITE, (0.58 * amount).min(0.9));
                }
            }
            Finish::Splatter => self.splashes(inks, random),
            Finish::Glitter => {
                for (at, amount) in specks(random, 150) {
                    let sparkle = mix(tint, Color32::WHITE, 0.72);
                    self.dot(at, 6.5 * amount, sparkle, (0.85 * amount).min(0.95));
                }
            }
            Finish::Split => {
                self.slice(21.0, 180.0, mix(base, tint, 0.9));
                let (start, end) = (
                    polar(RADIUS * 1.5, 21f32.to_radians()),
                    polar(RADIUS * 1.5, 201f32.to_radians()),
                );
                self.line(start, end, 25.0, mix(base, tint, 0.5), 0.45);
            }
            Finish::ColorInColor => self.rings(&[
                (0.56, tint, 0.92),
                (0.67, tint, 0.78),
                (0.74, mix(tint, base, 0.5), 0.35),
                (0.80, base, 0.0),
            ]),
            Finish::Shimmer => {
                self.diagonal(&[
                    (dark, 1.0),
                    (tint, 0.22),
                    (mix(tint, Color32::WHITE, 0.28), 0.76),
                    (base, 0.52),
                    (accent, 0.46),
                ]);
                for (at, amount) in specks(random, 85) {
                    self.dot(at, 5.0 * amount, Color32::WHITE, 0.24 * amount);
                }
            }
            Finish::Metallic => self.sweep(&[
                (0.0, dark),
                (0.12, tint),
                (0.22, mix(tint, Color32::WHITE, 0.35)),
                (0.30, base),
                (0.42, dark),
                (0.60, tint),
                (0.72, mix(tint, Color32::WHITE, 0.3)),
                (0.82, base),
                (1.0, dark),
            ]),
            Finish::Gold => self.sweep(&[
                (0.0, dark),
                (0.11, base),
                (0.22, tint),
                (0.31, Color32::from_rgb(255, 244, 200)),
                (0.41, base),
                (0.52, dark),
                (0.64, base),
                (0.75, tint),
                (0.83, Color32::from_rgb(255, 240, 184)),
                (0.92, base),
                (1.0, dark),
            ]),
            Finish::Picture => {
                let ring = paint("stroke", Color32::WHITE, 0.12);
                let _ = write!(
                    self.svg,
                    r#"<circle r="985" fill="none" stroke-width="30" {ring}/>"#
                );
            }
            Finish::Pinwheel => {
                for i in 0..6 {
                    self.slice(i as f32 * 60.0 + 30.0, 30.0, mix(base, tint, 0.88));
                }
            }
            Finish::ThreeColors => {
                self.slice(90.0, 120.8, mix(base, tint, 0.86));
                self.slice(210.0, 120.0, mix(dark, accent, 0.58));
            }
        }
    }

    fn glassy(&mut self, inks: &Inks) {
        self.rings(&[
            (0.44, inks.base, 0.82),
            (0.56, inks.tint, 0.44),
            (0.82, inks.tint, 0.0),
            (0.96, inks.tint, 0.46),
            (1.0, inks.base, 0.78),
        ]);
    }

    fn clouds(&mut self, random: &mut StdRng, opacity: f32, color: impl Fn(usize) -> Color32) {
        for i in 0..11 {
            let at = polar(
                RADIUS * (0.58 + 0.34 * random.random::<f32>()),
                TAU * random.random::<f32>(),
            );
            let size = RADIUS * (0.36 + (i % 3) as f32 * 0.08);
            let ink = color(i);
            let place = format!(r#"cx="{}" cy="{}" r="{size}""#, at.x, at.y);
            let stops = [(0.0, ink, opacity), (1.0, ink, 0.0)];
            let fill = self.gradient("radialGradient", &place, &stops);
            let _ = write!(self.svg, "<circle {place} {fill}/>");
        }
    }

    fn veins(&mut self, finish: Finish, inks: &Inks, random: &mut StdRng) {
        let marbled = finish == Finish::Marbled;
        for i in 0..if marbled { 22 } else { 14 } {
            let phase = TAU * random.random::<f32>();
            let offset = (i as f32 - 10.0) * (0.082 + 0.036 * random.random::<f32>());
            let sway = 0.06 + 0.16 * random.random::<f32>();
            let point = |step: usize| {
                let t = step as f32 / 64.0;
                if marbled {
                    let across = pos2(
                        t * 2.55 - 1.275,
                        offset
                            + (t * 7.5 + phase).sin() * sway
                            + (t * 18.0 + phase * 1.6).sin() * sway * 0.28,
                    );
                    let turn = egui::emath::Rot2::from_angle(0.52 + (i % 3) as f32 * 0.08);
                    (turn * across.to_vec2()).to_pos2() * RADIUS
                } else {
                    let distance = 0.24 + t * 0.9 + (t * 8.5 + phase).sin() * sway * 0.24;
                    let start = phase * 0.36 + offset;
                    polar(distance * RADIUS, start + t * (3.5 + phase.sin()))
                }
            };
            let mut path = format!("M{} {}", point(0).x, point(0).y);
            for step in 1..64 {
                let (at, next) = (point(step), point(step + 1));
                let middle = at.lerp(next, 0.5);
                let _ = write!(path, "Q{} {} {} {}", at.x, at.y, middle.x, middle.y);
            }
            let ink = match i % 3 {
                0 => inks.dark,
                1 => inks.tint,
                _ => mix_colors(inks.tint, inks.accent, 0.5),
            };
            let width = if marbled { 8.0 } else { 34.0 } * (1 + i % 4) as f32;
            // A wide, faint stroke below a narrow one looks like ink bleeding into the wax.
            for (width, opacity) in [(width * 2.5, 0.14), (width, 0.34 + (i % 3) as f32 * 0.11)] {
                let ink = paint("stroke", ink, opacity);
                let _ = write!(
                    self.svg,
                    r#"<path d="{path}" fill="none" stroke-linecap="round" stroke-width="{width}" {ink}/>"#
                );
            }
        }
    }

    fn splashes(&mut self, inks: &Inks, random: &mut StdRng) {
        for (at, amount) in specks(random, 110) {
            let ink = if amount > 0.75 {
                inks.tint
            } else if amount > 0.45 {
                inks.accent
            } else {
                inks.dark
            };
            let outwards = at.to_vec2().angle() + (amount - 0.6) * 0.55;
            let end = at + Vec2::angled(outwards) * 105.0 * amount * amount;
            self.line(at, end, 34.0 * amount, ink, 0.18);
            self.line(at, end, 14.0 * amount, ink, 0.82);
            self.dot(at, 15.0 * amount, ink, 0.72);
        }
    }

    fn flood(&mut self, fill: &str) {
        let _ = write!(
            self.svg,
            r#"<rect x="-{RADIUS}" y="-{RADIUS}" width="{0}" height="{0}" {fill}/>"#,
            RADIUS * 2.0
        );
    }

    fn dot(&mut self, at: Pos2, radius: f32, color: Color32, opacity: f32) {
        let fill = paint("fill", color, opacity);
        let _ = write!(
            self.svg,
            r#"<circle cx="{}" cy="{}" r="{radius}" {fill}/>"#,
            at.x, at.y
        );
    }

    fn line(&mut self, from: Pos2, to: Pos2, width: f32, color: Color32, opacity: f32) {
        let ink = paint("stroke", color, opacity);
        let _ = write!(
            self.svg,
            r#"<path d="M{} {}L{} {}" stroke-linecap="round" stroke-width="{width}" {ink}/>"#,
            from.x, from.y, to.x, to.y
        );
    }

    /// Angles are in degrees, clockwise from the right. `wide` is at most 180.
    fn slice(&mut self, from: f32, wide: f32, color: Color32) {
        let far = RADIUS * 1.5;
        let (start, end) = (
            polar(far, from.to_radians()),
            polar(far, (from + wide).to_radians()),
        );
        let fill = paint("fill", color, 1.0);
        let _ = write!(
            self.svg,
            r#"<path d="M0 0L{} {}A{far} {far} 0 0 1 {} {}Z" {fill}/>"#,
            start.x, start.y, end.x, end.y
        );
    }

    /// SVG has no sweep gradient, so this lays slices over each other.
    fn sweep(&mut self, stops: &[(f32, Color32)]) {
        let wide = 360.0 / SWEEP_SLICES as f32;
        for i in 0..SWEEP_SLICES {
            let color = sweep_color(stops, i as f32 / SWEEP_SLICES as f32);
            self.slice(i as f32 * wide, wide * 1.6, color);
        }
    }

    /// Stops are (distance from the centre, colour, opacity).
    fn rings(&mut self, stops: &[(f32, Color32, f32)]) {
        let place = format!(r#"cx="0" cy="0" r="{RADIUS}""#);
        let fill = self.gradient("radialGradient", &place, stops);
        self.flood(&fill);
    }

    fn diagonal(&mut self, colors: &[(Color32, f32)]) {
        let last = (colors.len() - 1) as f32;
        let stops: Vec<_> = colors
            .iter()
            .enumerate()
            .map(|(i, (color, opacity))| (i as f32 / last, *color, *opacity))
            .collect();
        let place = format!(r#"x1="-{RADIUS}" y1="{RADIUS}" x2="{RADIUS}" y2="-{RADIUS}""#);
        let fill = self.gradient("linearGradient", &place, &stops);
        self.flood(&fill);
    }

    /// Returns the fill that uses it.
    #[must_use]
    fn gradient(&mut self, kind: &str, place: &str, stops: &[(f32, Color32, f32)]) -> String {
        let id = self.gradients;
        self.gradients += 1;
        let _ = write!(
            self.svg,
            r#"<{kind} id="g{id}" gradientUnits="userSpaceOnUse" {place}>"#
        );
        for (at, color, opacity) in stops {
            let [r, g, b, _] = color.to_array();
            let _ = write!(
                self.svg,
                r#"<stop offset="{at}" stop-color="rgb({r},{g},{b})" stop-opacity="{opacity}"/>"#
            );
        }
        let _ = write!(self.svg, "</{kind}>");
        format!(r#"fill="url(#g{id})""#)
    }
}

/// The cover's colour is dark enough for a background, and a record has to stand out from it.
fn brighten(color: Color32) -> Color32 {
    let [r, g, b, _] = color.to_array();
    let scale = (200.0 / r.max(g).max(b).max(1) as f32).clamp(1.0, 1.7);
    let [r, g, b] = [r, g, b].map(|v| (v as f32 * scale) as u8);
    Color32::from_rgb(r, g, b)
}

/// A small picture of a finish, for choosing one.
pub fn swatch(finish: Finish, color: WaxColor) -> ColorImage {
    let sample_cover = Color32::from_rgb(138, 88, 62);
    let inks = Inks::new(finish, color, sample_cover);
    render(finish, &inks, seed_for(finish, "swatch"), 128)
}

/// The same album always gets the same pattern.
fn seed_for(finish: Finish, album: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    (finish.name(), album).hash(&mut hasher);
    hasher.finish()
}

fn render(finish: Finish, inks: &Inks, seed: u64, pixels: u32) -> ColorImage {
    let drawing = Drawing::new(finish, inks, seed);
    rasterize_svg(drawing.into_svg().as_bytes(), pixels, pixels).unwrap_or_default()
}

fn polar(radius: f32, angle: f32) -> Pos2 {
    pos2(radius * angle.cos(), radius * angle.sin())
}

/// Interpolates between (position, colour) pairs.
fn sweep_color(stops: &[(f32, Color32)], at: f32) -> Color32 {
    let next = stops
        .partition_point(|s| s.0 <= at)
        .clamp(1, stops.len() - 1);
    let ((from, before), (to, after)) = (stops[next - 1], stops[next]);
    mix_colors(before, after, (at - from) / (to - from))
}

/// `what` is `fill` or `stroke`.
fn paint(what: &str, color: Color32, opacity: f32) -> String {
    let [r, g, b, _] = color.to_array();
    format!(r#"{what}="rgb({r},{g},{b})" {what}-opacity="{opacity}""#)
}

/// Places in the grooves, each with a strength.
fn specks(random: &mut StdRng, count: usize) -> Vec<(Pos2, f32)> {
    (0..count)
        .map(|_| {
            let distance = RADIUS * (0.48 + 0.54 * random.random::<f32>());
            let at = polar(distance, TAU * random.random::<f32>());
            (at, 0.14 + random.random::<f32>())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_finish_looks_different_from_the_others() {
        let mut seen: Vec<ColorImage> = vec![];
        for finish in Finish::ALL {
            for color in WaxColor::ALL {
                let picture = swatch(finish, color);
                assert_eq!(picture.resolution(), [128, 128], "{finish:?}");
                // Gold and picture records don't take a colour.
                if color == WaxColor::Cover && !finish.is_tintable() {
                    assert_eq!(seen.last(), Some(&picture), "{finish:?}");
                } else {
                    assert!(!seen.contains(&picture), "{finish:?} {color:?}");
                    seen.push(picture);
                }
            }
        }
    }

    #[test]
    fn every_gradient_is_painted() {
        for finish in Finish::ALL {
            let inks = Inks::new(finish, WaxColor::Black, BLACK_WAX);
            let drawing = Drawing::new(finish, &inks, 1);
            let painted = drawing.svg.matches("url(#").count();
            assert_eq!(painted, drawing.gradients, "{finish:?}");
        }
    }

    #[test]
    fn an_album_keeps_its_pattern() {
        let inks = Inks::new(Finish::Splatter, WaxColor::Black, Color32::RED);
        let of = |album| {
            render(
                Finish::Splatter,
                &inks,
                seed_for(Finish::Splatter, album),
                64,
            )
        };
        assert_eq!(of("one"), of("one"));
        assert_ne!(of("one"), of("two"));
    }

    #[test]
    fn the_last_record_stays_until_the_next_is_drawn() {
        let ctx = egui::Context::default();
        let mut wax = Wax::default();
        let mut get =
            |cover, album| wax.texture(&ctx, Finish::Split, WaxColor::Cover, cover, album);
        assert_eq!(get(None, "one"), None);
        let mut wait = |album, last| {
            for _ in 0..500 {
                let now = get(Some(Color32::RED), album);
                if now != last {
                    return now;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            panic!("never drawn");
        };
        let one = wait("one", None);
        assert!(one.is_some());
        let two = wait("two", one);
        assert!(two.is_some());
        assert_eq!(get(None, "three"), two);
    }

    #[test]
    #[ignore = "measures time"]
    fn real_time_to_draw_each_finish() {
        for finish in Finish::ALL {
            let inks = Inks::new(finish, WaxColor::Cover, Color32::from_rgb(120, 60, 40));
            let start = Instant::now();
            render(finish, &inks, 1, 800);
            let big = start.elapsed();
            swatch(finish, WaxColor::Cover);
            println!(
                "{}: {big:?}, small {:?}",
                finish.name(),
                start.elapsed() - big
            );
        }
    }
}
