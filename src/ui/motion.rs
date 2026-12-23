//! Four small animations: the record swap, the like burst, the cover that flies to its page and
//! the sleepy ghost.
use super::{
    pages::{HEADER_RADIUS, TILE_RADIUS},
    *,
};
use eframe::egui::{Painter, TextureHandle, epaint::RectShape};
use std::f32::consts::TAU;

/// The part of an animation between `start` and `end`, stretched to 0..1.
fn stretch(t: f32, start: f32, end: f32) -> f32 {
    ((t - start) / (end - start)).clamp(0.0, 1.0)
}

const SWAP_SECONDS: f32 = 1.5;
/// The arm waits beside the record until this part of the swap.
const ARM_RETURNS: f32 = 0.74;

/// What a record looked like, kept while it slides away.
pub struct OldRecord {
    pub wax: Option<TextureHandle>,
    pub cover: Option<Arc<Cover>>,
}
#[derive(Default)]
pub struct RecordSwap {
    album: String,
    last_cover: Option<Arc<Cover>>,
    old: Option<(OldRecord, Instant)>,
}
/// Where a sliding record is. Distances are in record radii.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Slide {
    pub offset: f32,
    pub turn: f32,
    pub opacity: f32,
}
impl Slide {
    const RESTING: Self = Self {
        offset: 0.0,
        turn: 0.0,
        opacity: 1.0,
    };
    /// `away` is 0 on the turntable and 1 when gone. `side` is -1 for left and 1 for right.
    fn new(away: f32, side: f32) -> Self {
        Self {
            offset: side * away * 2.6,
            turn: side * away * 2.6,
            opacity: 1.0 - stretch(away, 0.45, 1.0),
        }
    }
}
impl RecordSwap {
    /// `is_visible` says whether the last record was on screen just before this one.
    pub fn update(
        &mut self,
        album: &str,
        is_visible: bool,
        wax: impl FnOnce() -> Option<TextureHandle>,
    ) {
        if self
            .old
            .as_ref()
            .is_some_and(|(_, at)| at.elapsed().as_secs_f32() >= SWAP_SECONDS)
        {
            self.old = None;
        }
        if self.album == album {
            return;
        }
        self.album = album.to_owned();
        // Skipping through albums only changes the record that is already coming in.
        if is_visible && self.old.is_none() {
            let old = OldRecord {
                wax: wax(),
                cover: self.last_cover.take(),
            };
            self.old = Some((old, Instant::now()));
        }
    }
    pub fn remember_cover(&mut self, cover: Option<Arc<Cover>>) {
        self.last_cover = cover;
    }
    fn progress(&self) -> Option<f32> {
        let (_, at) = self.old.as_ref()?;
        Some((at.elapsed().as_secs_f32() / SWAP_SECONDS).min(1.0))
    }
    pub fn is_running(&self) -> bool {
        self.old.is_some()
    }
    pub fn is_arm_away(&self) -> bool {
        self.progress().is_some_and(|t| t < ARM_RETURNS)
    }
    pub fn outgoing(&self) -> Option<(&OldRecord, Slide)> {
        let away = stretch(self.progress()?, 0.15, 0.57).powi(2);
        let (record, _) = self.old.as_ref()?;
        (away < 1.0).then(|| (record, Slide::new(away, -1.0)))
    }
    pub fn incoming(&self) -> Slide {
        self.progress().map_or(Slide::RESTING, |t| {
            Slide::new(1.0 - ease_out(stretch(t, 0.27, 0.77)), 1.0)
        })
    }
}

const BURST_SECONDS: f32 = 0.7;
const SPARKS: u8 = 10;

/// The song that was just liked, and when.
pub struct LikeBurst {
    pub uri: String,
    pub started_at: Instant,
}
impl LikeBurst {
    pub fn progress(&self, uri: &str) -> Option<f32> {
        let t = self.started_at.elapsed().as_secs_f32() / BURST_SECONDS;
        (self.uri == uri && t < 1.0).then_some(t)
    }
}
/// The star shrinks, pops past its size and settles.
pub fn star_scale(t: f32) -> f32 {
    if t < 0.32 {
        egui::lerp(0.6..=1.28, ease_out(t / 0.32))
    } else {
        egui::lerp(1.28..=1.0, ease_out(stretch(t, 0.32, 0.8)))
    }
}
pub fn paint_sparks(painter: &Painter, center: Pos2, star: f32, t: f32) {
    // Sparks around a small star would be too tiny to see.
    let unit = star.max(20.0);
    for i in 0..SPARKS {
        let is_red = i % 2 == 1;
        let (reach, size, color) = if is_red {
            (1.3, 0.11, ACCENT)
        } else {
            (1.0, 0.085, fg())
        };
        let distance = unit * egui::lerp(0.35..=reach, ease_out(t));
        let direction = Vec2::angled(f32::from(i) / f32::from(SPARKS) * TAU);
        painter.circle_filled(
            center + direction * distance,
            unit * size * (1.0 - t * t),
            color,
        );
    }
}

const FLIGHT_SECONDS: f32 = 0.42;

/// A cover on its way from the tile that was clicked to the top of its page.
pub struct CoverFlight {
    pub page: String,
    pub url: String,
    pub from: Rect,
    pub started_at: Instant,
    /// Where the page wants its cover, once the page has loaded.
    pub target: Option<Rect>,
}
impl CoverFlight {
    fn progress(&self) -> f32 {
        (self.started_at.elapsed().as_secs_f32() / FLIGHT_SECONDS).min(1.0)
    }
}
impl App {
    pub fn start_cover_flight(&mut self, card: &Card, from: Rect) {
        self.cover_flight = self
            .covers
            .get(&card.art.medium)
            .is_some()
            .then(|| CoverFlight {
                page: card.uri.clone(),
                url: card.art.medium.clone(),
                from,
                started_at: Instant::now(),
                target: None,
            });
    }
    /// Tells the flying cover where to land. Returns whether it is still drawn instead of the
    /// page's own cover, which may take longer to load.
    pub fn guide_cover_flight(&mut self, page: &str, target: Rect, own_cover: &str) -> bool {
        let has_own_cover = self.covers.get(own_cover).is_some();
        let Some(flight) = self.cover_flight.as_mut().filter(|f| f.page == page) else {
            return false;
        };
        flight.target = Some(target);
        if flight.progress() >= 1.0 && has_own_cover {
            self.cover_flight = None;
        }
        self.cover_flight.is_some()
    }
    /// `landing` is used until the page has loaded.
    pub fn paint_cover_flight(&mut self, ui: &Ui, page: &str, landing: Rect) {
        let has_failed = self.pages.get(page).is_some_and(|p| p.error.is_some());
        self.cover_flight.take_if(|f| f.page != page || has_failed);
        let Some(flight) = &self.cover_flight else {
            return;
        };
        let progress = flight.progress();
        let t = ease_in_out(progress);
        let rect = lerp_rect(flight.from, flight.target.unwrap_or(landing), t);
        let radius = if uri_kind(page) == "artist" {
            rect.width() / 2.0
        } else {
            egui::lerp(TILE_RADIUS..=HEADER_RADIUS, t)
        };
        let Some(cover) = self.covers.get(&flight.url) else {
            return;
        };
        ui.painter().add(cover_shadow(t).as_shape(rect, radius));
        paint_texture(ui, rect, radius, cover.texture.id(), Color32::WHITE);
        if progress < 1.0 {
            ui.ctx().request_repaint();
        }
    }
}
/// The shadow under the cover at the top of a page.
pub fn cover_shadow(strength: f32) -> egui::Shadow {
    egui::Shadow {
        offset: [0, 10],
        blur: 34,
        spread: 0,
        color: Color32::from_black_alpha((120.0 * strength) as u8),
    }
}

/// How long nothing may play before the ghost falls asleep.
const SLEEPS_AFTER: Duration = Duration::from_secs(60);
const FLOAT_SECONDS: f32 = 3.6;
/// The logo's own size. The distances below use the same units.
const LOGO_UNITS: f32 = 108.0;
const FLOAT_HEIGHT: f32 = 5.5;
const EYE_STEPS: f32 = 16.0;
const OPEN_EYES: [&str; 2] = [
    " M45.5,56.5 a3.1,4.6 0 1,0 6.2,0 a3.1,4.6 0 1,0 -6.2,0 Z",
    " M59,56.5 a3.1,4.6 0 1,0 6.2,0 a3.1,4.6 0 1,0 -6.2,0 Z",
];
const EYE_CENTERS: [f32; 2] = [48.6, 62.1];

pub struct SleepyGhost {
    pub last_played_at: Instant,
    updated_at: Instant,
    /// 0 is open and 1 is closed.
    eyelids: f32,
    /// How strongly it floats, from 0 to 1.
    drift: f32,
    float_angle: f32,
}
impl Default for SleepyGhost {
    fn default() -> Self {
        Self {
            last_played_at: Instant::now(),
            updated_at: Instant::now(),
            eyelids: 0.0,
            drift: 0.0,
            float_angle: 0.0,
        }
    }
}
impl SleepyGhost {
    /// `None` while awake.
    fn sleeping_for(&self) -> Option<f32> {
        let quiet = self.last_played_at.elapsed();
        (quiet >= SLEEPS_AFTER).then(|| (quiet - SLEEPS_AFTER).as_secs_f32())
    }
    /// Floating stops when nobody is looking, to save battery.
    fn update(&mut self, is_watched: bool) {
        let dt = self.updated_at.elapsed().as_secs_f32().min(0.1);
        self.updated_at = Instant::now();
        let sleeping_for = self.sleeping_for();
        self.eyelids = match sleeping_for {
            Some(seconds) => eyelids_after(seconds),
            None => (self.eyelids - dt / 0.22).max(0.0),
        };
        let is_floating = is_watched && sleeping_for.is_some_and(|s| s > 1.6);
        self.drift = if is_floating {
            (self.drift + dt / 2.0).min(1.0)
        } else {
            (self.drift - dt / 0.5).max(0.0)
        };
        self.float_angle = if self.drift > 0.0 {
            (self.float_angle + dt / FLOAT_SECONDS * TAU) % TAU
        } else {
            0.0
        };
    }
    fn next_repaint(&self) -> Option<Duration> {
        let is_awake = self.sleeping_for().is_none();
        if is_awake && self.eyelids == 0.0 && self.drift == 0.0 {
            // Come back when it's time to fall asleep.
            return Some(SLEEPS_AFTER.saturating_sub(self.last_played_at.elapsed()));
        }
        if is_awake || self.eyelids < 1.0 {
            return Some(Duration::ZERO);
        }
        // Floating is slow enough to look smooth at 20 frames per second.
        (self.drift > 0.0).then_some(Duration::from_millis(50))
    }
}
/// One slow, drowsy blink, and then the eyes gently close.
fn eyelids_after(seconds: f32) -> f32 {
    if seconds >= 2.5 {
        return 1.0;
    }
    let blink = ease_in_out(stretch(seconds, 0.0, 0.5)) * 0.9;
    let reopened = ease_in_out(stretch(seconds, 0.5, 1.1)) * 0.75;
    let closed = ease_in_out(stretch(seconds, 1.5, 2.5)) * 0.85;
    blink - reopened + closed
}
/// The ghost without its tile. The open eyes are holes, so closing ones replace them.
fn sleepy_svg(logo: &str, eyelids: f32, eye_color: &str) -> String {
    let tile_start = logo.find("<rect").unwrap_or(0);
    let tile_end = logo[tile_start..]
        .find("/>")
        .map_or(0, |i| tile_start + i + 2);
    let mut svg = format!("{}{}", &logo[..tile_start], &logo[tile_end..]);
    for eye in OPEN_EYES {
        svg = svg.replace(eye, "");
    }
    // The upper lid comes down until it meets the lower one in a small smile.
    let half_width = egui::lerp(3.1..=3.6, eyelids);
    let upper = egui::lerp(-6.13..=4.4, eyelids);
    let lower = egui::lerp(6.13..=4.4, eyelids);
    let thickness = 2.4 * eyelids;
    let eyes: String = EYE_CENTERS
        .iter()
        .map(|x| {
            let (left, right) = (x - half_width, x + half_width);
            format!(
                "<path d=\"M{left},56.5 C{left},{} {right},{} {right},56.5 \
                 C{right},{} {left},{} {left},56.5 Z\" fill=\"{eye_color}\" \
                 stroke=\"{eye_color}\" stroke-width=\"{thickness}\" \
                 stroke-linejoin=\"round\"/>",
                56.5 + upper,
                56.5 + upper,
                56.5 + lower,
                56.5 + lower,
            )
        })
        .collect();
    svg.replace("</g></g></svg>", &format!("{eyes}</g></g></svg>"))
}
impl App {
    pub fn logo(&mut self, ui: &Ui, center: Pos2, size: f32) {
        let is_watched = ui.input(|i| i.focused) || self.demo_mode;
        self.ghost.update(is_watched);
        if let Some(wait) = self.ghost.next_repaint() {
            ui.ctx().request_repaint_after(wait);
        }
        let (icon, tile, eye_color) = if is_light() {
            (Icon::LogoLight, Color32::BLACK, "#000")
        } else {
            (Icon::LogoDark, Color32::WHITE, "#fff")
        };
        let step = (self.ghost.eyelids * EYE_STEPS).round();
        if step == 0.0 && self.ghost.drift == 0.0 {
            self.icons
                .paint(ui.painter(), icon, center, size, Color32::WHITE);
            return;
        }
        // Twice the size keeps it sharp while it floats between pixels.
        let pixels = (size * ui.ctx().pixels_per_point() * 2.0).round() as u32;
        let name = ("sleepy ghost", icon, pixels, step as u32);
        let ghost = self.cached_texture(ui.ctx(), name, || {
            let logo = String::from_utf8_lossy(icon.svg());
            let svg = sleepy_svg(&logo, step / EYE_STEPS, eye_color);
            theme::rasterize_svg(svg.as_bytes(), pixels, pixels).unwrap_or_default()
        });
        let unit = size / LOGO_UNITS;
        let sway = self.ghost.float_angle.sin() * self.ghost.drift;
        ui.painter().add(RectShape::filled(
            Rect::from_center_size(center, Vec2::splat(size)),
            25.0 * unit,
            tile,
        ));
        ui.painter().add(record::rotated_mesh(
            center - vec2(0.0, sway * FLOAT_HEIGHT * unit),
            sway * 0.05,
            Vec2::splat(size),
            Vec2::splat(size / 2.0),
            ghost,
            Color32::WHITE,
        ));
    }
}

#[cfg(debug_assertions)]
impl App {
    /// Shows one moment of an animation, such as `swap4` for 40% of the record swap.
    pub fn demo_motion(&mut self, scene: &str, shot_at: Instant) {
        let digit = scene.chars().last().and_then(|c| c.to_digit(10));
        let part = digit.unwrap_or(0) as f32 / 10.0;
        let started_at = |seconds: f32| shot_at - Duration::from_secs_f32(seconds * part);
        let Some(track) = self.playback.track.clone() else {
            return;
        };
        if scene.starts_with("swap") {
            let other = self.queue.iter().find(|t| t.album != track.album);
            let old = OldRecord {
                wax: self.wax.current(),
                cover: other.and_then(|t| self.covers.get(&t.art.large)),
            };
            self.record_swap.album = track.album.uri;
            self.record_swap.old = Some((old, started_at(SWAP_SECONDS)));
        } else if scene.starts_with("burst") {
            self.liked.insert(track.uri.clone(), true);
            self.like_burst = Some(LikeBurst {
                uri: track.uri,
                started_at: started_at(BURST_SECONDS),
            });
        } else if scene.starts_with("albumfly") {
            let from = Rect::from_min_size(pos2(700.0, 420.0), Vec2::splat(170.0));
            let card = self.pages[self.page()].card.clone();
            self.start_cover_flight(&card, from);
            if let Some(flight) = &mut self.cover_flight {
                flight.started_at = started_at(FLIGHT_SECONDS);
            }
        } else if scene.starts_with("sleepy") {
            self.playback.playing = false;
            self.ghost.last_played_at = Instant::now() - SLEEPS_AFTER - Duration::from_secs(5);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_album_swaps_the_record_only_when_it_is_on_screen() {
        let mut swap = RecordSwap::default();
        swap.update("a", false, || None);
        assert!(!swap.is_running());
        swap.update("a", true, || None);
        assert!(!swap.is_running());
        swap.update("b", false, || None);
        assert!(!swap.is_running());
        assert_eq!(swap.incoming(), Slide::RESTING);
        swap.update("c", true, || None);
        assert!(swap.is_running() && swap.is_arm_away());
        assert!(swap.incoming().offset > 2.0 && swap.incoming().opacity < 0.1);
        assert!(swap.outgoing().unwrap().1.offset.abs() < 0.1);
    }

    #[test]
    fn skipping_through_albums_does_not_restart_the_swap() {
        let mut swap = RecordSwap::default();
        swap.update("a", false, || None);
        swap.update("b", true, || None);
        let halfway = Instant::now() - Duration::from_secs_f32(SWAP_SECONDS / 2.0);
        swap.old.as_mut().unwrap().1 = halfway;
        swap.update("c", true, || None);
        assert_eq!(swap.old.as_ref().unwrap().1, halfway);
        swap.old.as_mut().unwrap().1 = Instant::now() - Duration::from_secs(2);
        swap.update("c", true, || None);
        assert!(!swap.is_running());
    }

    #[test]
    fn a_record_is_always_in_view_during_the_swap() {
        let mut swap = RecordSwap::default();
        swap.update("a", false, || None);
        swap.update("b", true, || None);
        for step in 0..100 {
            let seconds = SWAP_SECONDS * step as f32 / 100.0;
            swap.old.as_mut().unwrap().1 = Instant::now() - Duration::from_secs_f32(seconds);
            let out = swap.outgoing().map_or(0.0, |(_, slide)| slide.opacity);
            assert!(out.max(swap.incoming().opacity) > 0.3, "{step}");
        }
    }

    #[test]
    fn the_eyes_blink_and_then_close_smoothly() {
        assert_eq!(eyelids_after(0.0), 0.0);
        assert!(eyelids_after(0.5) > 0.85);
        assert!(eyelids_after(1.2) < 0.2);
        assert_eq!(eyelids_after(2.5), 1.0);
        for step in 0..300 {
            let seconds = step as f32 / 100.0;
            let change = eyelids_after(seconds + 0.01) - eyelids_after(seconds);
            assert!(change.abs() < 0.06, "{seconds}");
        }
    }

    #[test]
    fn the_ghost_sleeps_after_a_quiet_minute_and_wakes_with_the_music() {
        let mut ghost = SleepyGhost::default();
        let wait = |ghost: &mut SleepyGhost| {
            ghost.updated_at = Instant::now() - Duration::from_millis(100);
            ghost.update(true);
        };
        wait(&mut ghost);
        assert_eq!((ghost.eyelids, ghost.drift), (0.0, 0.0));
        assert!(ghost.next_repaint().unwrap() > Duration::from_secs(55));
        ghost.last_played_at = Instant::now() - Duration::from_secs(70);
        for _ in 0..30 {
            wait(&mut ghost);
        }
        assert_eq!((ghost.eyelids, ghost.drift), (1.0, 1.0));
        ghost.last_played_at = Instant::now();
        wait(&mut ghost);
        assert!(ghost.eyelids > 0.0 && ghost.eyelids < 1.0);
        for _ in 0..10 {
            wait(&mut ghost);
        }
        assert_eq!((ghost.eyelids, ghost.drift), (0.0, 0.0));
    }

    #[test]
    fn a_sleeping_ghost_stops_redrawing_when_nobody_is_looking() {
        let mut ghost = SleepyGhost {
            last_played_at: Instant::now() - Duration::from_secs(70),
            drift: 1.0,
            ..Default::default()
        };
        for _ in 0..20 {
            ghost.updated_at = Instant::now() - Duration::from_millis(100);
            ghost.update(false);
        }
        assert_eq!(ghost.next_repaint(), None);
    }

    #[test]
    fn both_logos_can_close_their_eyes() {
        for icon in [Icon::LogoLight, Icon::LogoDark] {
            let logo = String::from_utf8_lossy(icon.svg());
            assert!(OPEN_EYES.iter().all(|eye| logo.contains(eye)));
            let svg = sleepy_svg(&logo, 1.0, "#fff");
            assert!(!svg.contains("<rect") && svg.matches("<path").count() == 7);
            assert!(theme::rasterize_svg(svg.as_bytes(), 64, 64).is_some());
        }
    }
}
