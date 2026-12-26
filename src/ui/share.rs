//! Sharing the playing song as a picture, shaped for a story or as a square.
use super::{
    picture::{PictureSlot, take_picture},
    player::faded_cover_mesh,
    *,
};

/// The pictures are laid out as if they were this wide.
const CARD_WIDTH: f32 = 360.0;
const PICTURE_WIDTH: u32 = 1080;
/// Left and right of everything on the picture.
const MARGIN: f32 = 40.0;
const TEXT_WIDTH: f32 = CARD_WIDTH - MARGIN * 2.0;
const LINE_HEIGHT: f32 = 36.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ShareStyle {
    Cover,
    Record,
    Poster,
    Lyrics,
}

impl ShareStyle {
    const ALL: [Self; 4] = [Self::Cover, Self::Record, Self::Poster, Self::Lyrics];

    fn name(self) -> &'static str {
        match self {
            Self::Cover => "Cover",
            Self::Record => "Record",
            Self::Poster => "Poster",
            Self::Lyrics => "Lyrics",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ShareUse {
    Copy,
    Save,
}

/// What the user picked in the window.
pub struct Share {
    pub style: ShareStyle,
    pub is_square: bool,
    /// The song that `line` belongs to.
    uri: String,
    line: Option<usize>,
    /// The list has to scroll to `line`.
    line_is_new: bool,
    /// The button that was just pressed.
    wanted: Option<ShareUse>,
    /// The picture being drawn.
    asked: Option<(ShareUse, PictureSlot)>,
}

/// The chosen line, and the ones around it.
struct Quote {
    before: String,
    line: String,
    after: String,
}

/// Where things go on a picture, in its own units.
struct CardLayout {
    cover: Rect,
    record: Rect,
    /// The middle of the left edge of the song's name below those.
    name: Pos2,
    name_size: f32,
    /// The part of the picture a poster's cover fills, and where it starts to fade.
    poster_height: f32,
    poster_fade: f32,
    /// The middle of the song's name on a poster, and the bottom of the words above it.
    poster_name_y: f32,
    poster_words_end: f32,
    /// The song's name above the lyrics, and the space for the words.
    heading_y: f32,
    words: std::ops::Range<f32>,
    logo_y: f32,
}

impl CardLayout {
    fn new(is_square: bool) -> Self {
        let square = |x: f32, y: f32, side: f32| Rect::from_min_size(pos2(x, y), Vec2::splat(side));
        if is_square {
            Self {
                cover: square(72.0, 28.0, 216.0),
                record: square(64.0, 32.0, 208.0),
                name: pos2(72.0, 264.0),
                name_size: 21.0,
                poster_height: 360.0,
                poster_fade: 0.35,
                poster_name_y: 281.0,
                poster_words_end: 262.0,
                heading_y: 30.0,
                words: 98.0..304.0,
                logo_y: 330.0,
            }
        } else {
            // Apps put their own buttons over the top and the bottom of a story.
            Self {
                cover: square(MARGIN, 118.0, TEXT_WIDTH),
                record: square(30.0, 124.0, 268.0),
                name: pos2(MARGIN, 437.0),
                name_size: 28.0,
                poster_height: 474.0,
                poster_fade: 0.5,
                poster_name_y: 484.0,
                poster_words_end: 464.0,
                heading_y: 104.0,
                words: 196.0..516.0,
                logo_y: 550.0,
            }
        }
    }
}

impl App {
    pub fn open_share(&mut self) {
        let style = match self.settings.look {
            Look::Cover => ShareStyle::Cover,
            Look::Vinyl => ShareStyle::Record,
            Look::Poster => ShareStyle::Poster,
        };
        let share = Share {
            style,
            is_square: false,
            uri: String::new(),
            line: None,
            line_is_new: false,
            wanted: None,
            asked: None,
        };
        self.dialog = Some(Dialog::Share(share));
        self.request_lyrics();
    }

    /// Returns whether the window stays open.
    pub fn share_body(&mut self, ui: &mut Ui, share: &mut Share) -> bool {
        let Some(track) = self.playback.track.clone() else {
            return false;
        };
        let lines = self.lines_to_share(&track);
        if share.uri != track.uri || share.line.is_none() {
            share.uri = track.uri.clone();
            share.line = self.line_playing(&lines);
            share.line_is_new = share.line.is_some();
        }
        if lines.is_empty() && share.style == ShareStyle::Lyrics {
            share.style = ShareStyle::Cover;
        }
        if self.finish_picture(ui.ctx(), &track, share) {
            return false;
        }

        let screen = ui.ctx().content_rect().size();
        let size = vec2(656.0, 508.0).min(screen - Vec2::splat(32.0));
        let (card, _) = ui.allocate_exact_size(size, Sense::hover());
        let preview_width = if size.x < 620.0 { 170.0 } else { 259.0 };
        let place = Rect::from_min_size(
            card.min + Vec2::splat(24.0),
            vec2(preview_width, size.y - 48.0),
        );
        let preview = Rect::from_center_size(place.center(), preview_size(share, place.size()));
        let quote = share.line.and_then(|line| Quote::new(&lines, line));
        self.share_preview(ui, preview, share, &track, quote.as_ref());

        let controls = Rect::from_min_max(
            pos2(place.right() + 28.0, card.top() + 24.0),
            card.max - Vec2::splat(24.0),
        );
        let stays_open = self.share_controls(ui, controls, share, &lines);
        if let Some(purpose) = share.wanted.take()
            && share.asked.is_none()
        {
            let size = [PICTURE_WIDTH, picture_height(share)];
            let picture = take_picture(ui, preview, size, |ui, rect| {
                self.share_card(ui, rect, share, &track, quote.as_ref());
            });
            share.asked = Some((purpose, picture));
        }
        stays_open
    }

    /// Returns whether the picture was ready.
    fn finish_picture(&mut self, ctx: &egui::Context, track: &Track, share: &Share) -> bool {
        let Some((purpose, slot)) = &share.asked else {
            return false;
        };
        let Some(result) = lock(slot).take() else {
            return false;
        };
        match (result, purpose) {
            (Ok(picture), ShareUse::Copy) => {
                ctx.copy_image(picture);
                self.toast("Copied");
            }
            (Ok(picture), ShareUse::Save) => self.send(Ask::SavePicture {
                name: format!("{} - {}", track.artist_names(), track.name),
                size: picture.resolution().map(|side| side as u32),
                pixels: picture.pixels().iter().flat_map(|p| p.to_array()).collect(),
            }),
            (Err(error), _) => {
                log::warn!("Couldn't draw a picture: {error}");
                self.toast("Couldn't make the picture.");
            }
        }
        true
    }

    fn lines_to_share(&self, track: &Track) -> Vec<(u64, String)> {
        match &self.lyrics {
            Some((uri, Some(Ok(Some(lyrics))))) if *uri == track.uri => lyrics
                .lines
                .iter()
                .filter(|(_, text)| !text.trim().is_empty())
                .cloned()
                .collect(),
            _ => vec![],
        }
    }

    /// The first line if the lyrics have no times, or before the singing starts.
    fn line_playing(&self, lines: &[(u64, String)]) -> Option<usize> {
        let has_times = lines.last()?.0 > 0;
        let sung = lines.partition_point(|(ms, _)| *ms <= self.position());
        Some(if has_times { sung.saturating_sub(1) } else { 0 })
    }

    fn share_preview(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        share: &Share,
        track: &Track,
        quote: Option<&Quote>,
    ) {
        ui.scope(|ui| {
            ui.set_clip_rect(rect.intersect(ui.clip_rect()));
            // The record in it can't be played.
            ui.disable();
            ui.set_opacity(1.0);
            self.share_card(ui, rect, share, track, quote);
        });
        // Rounds the corners.
        ui.painter().rect_stroke(
            rect.expand(8.0),
            20.0,
            Stroke::new(8.0, card_fill()),
            StrokeKind::Inside,
        );
    }

    /// Returns whether the window stays open.
    fn share_controls(
        &mut self,
        ui: &mut Ui,
        area: Rect,
        share: &mut Share,
        lines: &[(u64, String)],
    ) -> bool {
        let (x, width) = (area.left(), area.width());
        let row = |y: f32| Rect::from_min_size(pos2(x, area.top() + y), vec2(width, 36.0));
        text_line(
            ui,
            pos2(x, area.top() + 14.0),
            Align2::LEFT_CENTER,
            width - 40.0,
            "Share this song",
            bold(19.0),
            fg(),
        );
        let close = pos2(area.right() - 10.0, area.top() + 14.0);
        let closed = self
            .icon_button(ui, "close", Icon::Close, close, 14.0, dim(), "Close (Esc)")
            .clicked();

        let styles = &ShareStyle::ALL[..if lines.is_empty() { 3 } else { 4 }];
        let names: Vec<&str> = styles.iter().map(|style| style.name()).collect();
        let picked = styles.iter().position(|s| *s == share.style).unwrap_or(0);
        if let Some(i) = self.segmented_control(ui, "share-style", row(44.0), &names, picked) {
            share.style = styles[i];
        }
        let shape = usize::from(share.is_square);
        let shapes = ["Story", "Square"];
        if let Some(i) = self.segmented_control(ui, "share-shape", row(90.0), &shapes, shape) {
            share.is_square = i == 1;
        }

        let buttons_y = area.bottom() - 42.0;
        if !lines.is_empty() && matches!(share.style, ShareStyle::Lyrics | ShareStyle::Poster) {
            let list = Rect::from_min_max(
                pos2(x, area.top() + 142.0),
                pos2(area.right(), buttons_y - 16.0),
            );
            self.lines_list(ui, list, share, lines);
        }
        let button = |i: f32| {
            let half = (width - 12.0) / 2.0;
            Rect::from_min_size(pos2(x + i * (half + 12.0), buttons_y), vec2(half, 42.0))
        };
        if self
            .pill(ui, "share-copy", button(0.0), None, "Copy", false)
            .clicked()
        {
            share.wanted = Some(ShareUse::Copy);
        }
        if self
            .pill(ui, "share-save", button(1.0), None, "Save picture", true)
            .clicked()
        {
            share.wanted = Some(ShareUse::Save);
        }
        !closed
    }

    fn lines_list(&self, ui: &mut Ui, area: Rect, share: &mut Share, lines: &[(u64, String)]) {
        ui.painter().rect_filled(area, 14.0, overlay(0.04));
        let inside = area.shrink(6.0);
        ui.scope_builder(
            egui::UiBuilder::new().max_rect(inside).id_salt("lines"),
            |ui| {
                ui.set_clip_rect(inside.intersect(ui.clip_rect()));
                egui::ScrollArea::vertical()
                    .id_salt(&share.uri)
                    .auto_shrink(false)
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        for (i, (_, text)) in lines.iter().enumerate() {
                            let size = vec2(ui.available_width(), LINE_HEIGHT);
                            let (rect, response) = ui.allocate_exact_size(size, Sense::click());
                            let response = response.on_hover_cursor(CursorIcon::PointingHand);
                            let picked = share.line == Some(i);
                            response.widget_info(|| {
                                egui::WidgetInfo::selected(
                                    egui::Role::RadioButton,
                                    true,
                                    picked,
                                    text,
                                )
                            });
                            if picked && std::mem::take(&mut share.line_is_new) {
                                ui.scroll_to_rect(rect, Some(egui::Align::Center));
                            }
                            if picked || response.hovered() {
                                let light = if picked { 0.13 } else { 0.06 };
                                ui.painter()
                                    .rect_filled(rect.shrink(1.0), 10.0, overlay(light));
                            }
                            text_line(
                                ui,
                                rect.left_center() + vec2(12.0, 0.0),
                                Align2::LEFT_CENTER,
                                rect.width() - 24.0,
                                text,
                                semibold(14.0),
                                if picked { fg() } else { dim() },
                            );
                            if response.clicked() {
                                share.line = Some(i);
                            }
                        }
                    });
            },
        );
    }

    fn share_card(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        share: &Share,
        track: &Track,
        quote: Option<&Quote>,
    ) {
        let _cover = on_cover(true);
        let canvas = Canvas {
            corner: rect.min,
            scale: rect.width() / CARD_WIDTH,
        };
        let layout = CardLayout::new(share.is_square);
        self.paint_backdrop(ui, rect, CornerRadius::ZERO);
        match share.style {
            ShareStyle::Cover => {
                self.shared_cover(ui, canvas, layout.cover, 16.0);
                canvas.names(ui, track, layout.name, layout.name_size);
            }
            ShareStyle::Record => {
                self.record(ui, "share", canvas.rect(layout.record), track);
                canvas.names(ui, track, layout.name, layout.name_size);
            }
            ShareStyle::Poster => {
                if let Some(cover) = self.covers.get(&track.art.large) {
                    let area = vec2(rect.width(), layout.poster_height * canvas.scale);
                    let area = Rect::from_min_size(rect.min, area);
                    let start = layout.poster_fade;
                    ui.painter()
                        .add(faded_cover_mesh(area, cover.texture.id(), 0.0, |_, y| {
                            let left = 1.0 - ((y - start) / (1.0 - start)).clamp(0.0, 1.0);
                            left * left * (3.0 - 2.0 * left)
                        }));
                }
                if let Some(quote) = quote {
                    canvas.line_above(ui, &quote.line, layout.poster_words_end, share.is_square);
                }
                canvas.names(ui, track, pos2(MARGIN, layout.poster_name_y), 18.0);
            }
            ShareStyle::Lyrics => {
                let cover = Rect::from_min_size(pos2(MARGIN, layout.heading_y), Vec2::splat(52.0));
                self.shared_cover(ui, canvas, cover, 10.0);
                let beside = pos2(cover.right() + 14.0, cover.top() + 17.0);
                canvas.names(ui, track, beside, 17.0);
                if let Some(quote) = quote {
                    canvas.quote(ui, quote, layout.words);
                }
            }
        }
        let left = match share.style {
            ShareStyle::Cover | ShareStyle::Record => layout.name.x,
            ShareStyle::Poster | ShareStyle::Lyrics => MARGIN,
        };
        let logo = canvas.at(pos2(left + 10.0, layout.logo_y));
        self.icons.paint(
            ui.painter(),
            Icon::LogoDark,
            logo,
            20.0 * canvas.scale,
            Color32::WHITE,
        );
        text_line(
            ui,
            canvas.at(pos2(left + 27.0, layout.logo_y)),
            Align2::LEFT_CENTER,
            200.0 * canvas.scale,
            "Ghostify",
            semibold(13.0 * canvas.scale),
            white(0.72),
        );
    }

    fn shared_cover(&mut self, ui: &mut Ui, canvas: Canvas, place: Rect, round: f32) {
        let (rect, round) = (canvas.rect(place), round * canvas.scale);
        // The shadow grows with the picture, unlike the one in the player.
        let shadow = egui::Shadow {
            offset: [0, (place.width() * 0.057 * canvas.scale) as i8],
            blur: (place.width() * 0.21 * canvas.scale) as u8,
            spread: 0,
            color: Color32::from_black_alpha(120),
        };
        ui.painter().add(shadow.as_shape(rect, round as u8));
        self.song_cover(ui, rect, round, 0.0);
    }
}

impl Quote {
    fn new(lines: &[(u64, String)], line: usize) -> Option<Self> {
        let text = |i: Option<usize>| {
            let line = i.and_then(|i| lines.get(i));
            line.map(|(_, text)| text.trim().to_owned())
        };
        Some(Self {
            before: text(line.checked_sub(1)).unwrap_or_default(),
            line: text(Some(line))?,
            after: text(Some(line + 1)).unwrap_or_default(),
        })
    }
}

/// Turns the units of a picture into places in the window.
#[derive(Clone, Copy)]
struct Canvas {
    corner: Pos2,
    scale: f32,
}

impl Canvas {
    fn at(self, place: Pos2) -> Pos2 {
        self.corner + place.to_vec2() * self.scale
    }

    fn rect(self, rect: Rect) -> Rect {
        Rect::from_min_max(self.at(rect.min), self.at(rect.max))
    }

    /// The song's name with its artists below. `at` is the middle of the name's left edge.
    fn names(self, ui: &Ui, track: &Track, at: Pos2, largest: f32) {
        let width = (CARD_WIDTH - MARGIN - at.x) * self.scale;
        let sizes = (15.0 * self.scale, largest * self.scale);
        let size = fitting_size(ui, &track.name, bold, sizes, width);
        text_line(
            ui,
            self.at(at),
            Align2::LEFT_CENTER,
            width,
            &track.name,
            bold(size),
            fg(),
        );
        let small = (largest * 0.64).max(13.0);
        text_line(
            ui,
            self.at(at + vec2(0.0, largest * 0.62 + small * 0.75)),
            Align2::LEFT_CENTER,
            width,
            &track.artist_names(),
            regular(small * self.scale),
            white(0.72),
        );
    }

    fn words(self, ui: &Ui, text: &str, size: f32, color: Color32) -> Arc<egui::Galley> {
        let font = heavy(size * self.scale);
        ui.painter()
            .layout(text.to_owned(), font, color, TEXT_WIDTH * self.scale)
    }

    /// The words end at `bottom`, however many rows they take.
    fn line_above(self, ui: &Ui, line: &str, bottom: f32, is_square: bool) {
        let (largest, tallest) = if is_square {
            (25.0, 130.0)
        } else {
            (31.0, 230.0)
        };
        let mut size = largest;
        let mut words = self.words(ui, line, size, fg());
        while words.size().y > tallest * self.scale && size > 12.0 {
            size -= 1.0;
            words = self.words(ui, line, size, fg());
        }
        let top = self.at(pos2(MARGIN, bottom)) - vec2(0.0, words.size().y);
        ui.painter().galley(top, words, fg());
    }

    /// The chosen line between its neighbours, as in the player. They go when it needs the room.
    fn quote(self, ui: &Ui, quote: &Quote, space: std::ops::Range<f32>) {
        let faint = white(0.34);
        let room = (space.end - space.start) * self.scale;
        let mut size = 32.0;
        let rows = loop {
            let gap = size * 0.5 * self.scale;
            let around = [
                (&quote.before, faint),
                (&quote.line, fg()),
                (&quote.after, faint),
            ];
            let mut rows: Vec<_> = around
                .into_iter()
                .filter(|(text, _)| !text.is_empty())
                .map(|(text, color)| (self.words(ui, text, size, color), color))
                .collect();
            let height = |rows: &[(Arc<egui::Galley>, Color32)]| {
                rows.iter()
                    .map(|(words, _)| words.size().y + gap)
                    .sum::<f32>()
                    - gap
            };
            if height(&rows) <= room {
                break rows;
            }
            if size <= 20.0 {
                rows.retain(|(_, color)| *color != faint);
                if height(&rows) <= room || size <= 12.0 {
                    break rows;
                }
            }
            size -= 1.0;
        };
        let mut at = self.at(pos2(MARGIN, space.start));
        for (words, color) in rows {
            let height = words.size().y;
            ui.painter().galley(at, words, color);
            at.y += height + size * 0.5 * self.scale;
        }
    }
}

fn picture_height(share: &Share) -> u32 {
    if share.is_square {
        PICTURE_WIDTH
    } else {
        PICTURE_WIDTH / 9 * 16
    }
}

fn preview_size(share: &Share, space: Vec2) -> Vec2 {
    let ratio = picture_height(share) as f32 / PICTURE_WIDTH as f32;
    let width = space.x.min(space.y / ratio);
    vec2(width, width * ratio)
}
