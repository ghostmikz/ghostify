//! The top of a playlist, album or artist.
use super::*;

const HEADER_COVER_SIZE: f32 = 208.0;
const SMALL_HEADER_COVER_SIZE: f32 = 120.0;
const HEADER_BUTTON_HEIGHT: f32 = 42.0;
const HEADER_GAP: f32 = 10.0;
pub const HEADER_RADIUS: f32 = 16.0;

impl App {
    pub fn header(&mut self, ui: &mut Ui, key: &str, page: &Content) {
        let art_size = header_cover_rect(Pos2::ZERO, ui.available_width()).height();
        let row_rect = allocate_space(ui, art_size + 40.0);
        let art = header_cover_rect(row_rect.min, row_rect.width());
        let growth = header_growth(row_rect.width());
        let radius = if uri_kind(key) == "artist" {
            art_size / 2.0
        } else {
            HEADER_RADIUS
        };
        if key == "liked" {
            ui.painter().rect_filled(art, radius, ACCENT);
            self.icons.paint(
                ui.painter(),
                Icon::StarFilled,
                art.center(),
                art_size * 0.365,
                Color32::WHITE,
            );
        } else if !self.guide_cover_flight(key, art, &page.card.art.large) {
            ui.painter()
                .add(motion::cover_shadow(1.0).as_shape(art, radius));
            self.cover(ui, art, &page.card.art.large, radius);
        }
        let x = art.right() + egui::lerp(20.0..=30.0, growth);
        let width = row_rect.right() - x - PAGE_PADDING;
        self.header_names(
            ui,
            key,
            page,
            Rect::from_min_size(pos2(x, art.top()), vec2(width, art_size)),
            growth,
        );
        let y = art.bottom() - egui::lerp(HEADER_BUTTON_HEIGHT..=46.0, growth);
        let used = self.header_buttons(ui, key, page, pos2(x, y), width);
        if uri_kind(key) != "artist" && page.tracks.len() > 12 {
            let shown = ui.ctx().animate_bool_with_time(
                Id::unique(("filter-fits", key)),
                width > used + 130.0,
                REFLOW_TIME,
            );
            if shown > 0.0 {
                let size = vec2((width - used).clamp(60.0, 220.0), HEADER_BUTTON_HEIGHT);
                ui.scope(|ui| {
                    ui.multiply_opacity(shown);
                    self.filter_field(ui, key, Rect::from_min_size(pos2(x + used, y), size));
                });
            }
        }
    }

    /// Returns where the next thing beside the buttons goes.
    fn header_buttons(
        &mut self,
        ui: &mut Ui,
        key: &str,
        page: &Content,
        at: Pos2,
        space: f32,
    ) -> f32 {
        let own = self.playlists.iter().find(|c| c.uri == key).cloned();
        let saved = self.is_saved(key);
        let save_width = saved.map_or(0.0, |saved| save_button_look(key, saved).1);
        let mut widths = header_button_widths(space, save_width, own.is_some());
        for (i, width) in widths.iter_mut().enumerate() {
            let id = Id::unique(("header-button", key, i));
            *width = ui.ctx().animate_value_with_time(id, *width, REFLOW_TIME);
        }
        let [play, shuffle, save] = widths;
        self.header_play_buttons(ui, key, page, at, [play, shuffle]);
        let mut used = play + shuffle + HEADER_GAP * 2.0;
        if let Some(saved) = saved {
            self.save_button(ui, key, &page.card, saved, at + vec2(used, 0.0), save);
            used += save + HEADER_GAP;
        }
        if let Some(card) = own {
            let radius = HEADER_BUTTON_HEIGHT / 2.0;
            let more = self.round_button(
                ui,
                "list-more",
                Icon::More,
                at + vec2(used + radius, radius),
                radius,
                overlay(0.1),
                "More",
            );
            egui::Popup::menu(&more).show(|ui| {
                ui.set_min_width(150.0);
                self.playlist_menu(ui, &card);
            });
            used += HEADER_BUTTON_HEIGHT + HEADER_GAP;
        }
        used
    }

    fn header_names(&mut self, ui: &mut Ui, key: &str, page: &Content, area: Rect, growth: f32) {
        let (Pos2 { x, y: top }, width) = (area.min, area.width());
        let is_long = page.card.name.chars().count() > 24;
        let largest = egui::lerp(22.0..=if is_long { 28.0 } else { 40.0 }, growth);
        let size = fitting_size(ui, &page.card.name, heavy, (18.0, largest.round()), width);
        let [name_y, album_artist_y, subtitle_y, facts_y] =
            [(14.0, 50.0), (28.0, 80.0), (38.0, 90.0), (58.0, 116.0)]
                .map(|(small, full)| top + egui::lerp(small..=full, growth));
        let subtitle_font = medium(egui::lerp(14.0..=16.0, growth).round());
        text_line(
            ui,
            pos2(x, name_y),
            Align2::LEFT_CENTER,
            width,
            &page.card.name,
            heavy(size),
            fg(),
        );
        if uri_kind(key) != "artist" {
            let artists = album_artists(page);
            if uri_kind(key) == "album" && !artists.is_empty() {
                let (id, at) = (Id::unique("album"), pos2(x, album_artist_y));
                self.artist_links(ui, id, at, width, &artists, subtitle_font, overlay(0.75));
            } else {
                text_line(
                    ui,
                    pos2(x, subtitle_y),
                    Align2::LEFT_CENTER,
                    width,
                    &page.card.subtitle,
                    subtitle_font,
                    overlay(0.75),
                );
            }
            text_line(
                ui,
                pos2(x, facts_y),
                Align2::LEFT_CENTER,
                width,
                &header_facts(key, page).join("  ·  "),
                regular(egui::lerp(12.5..=14.0, growth).round()),
                overlay(0.6),
            );
            let about = &page.card.description;
            // A small header has no room for it.
            if growth > 0.0 && !about.is_empty() {
                let at = pos2(x, facts_y + 24.0);
                let color = fade(overlay(0.6), growth);
                let line = text_line(
                    ui,
                    at,
                    Align2::LEFT_CENTER,
                    width,
                    about,
                    regular(13.5),
                    color,
                );
                ui.interact(line, Id::unique("description"), Sense::hover())
                    .on_hover_text(about);
            }
        }
    }

    fn header_play_buttons(
        &mut self,
        ui: &mut Ui,
        key: &str,
        page: &Content,
        at: Pos2,
        [play, shuffle]: [f32; 2],
    ) {
        if self
            .pill(
                ui,
                "play",
                Rect::from_min_size(at, vec2(play, HEADER_BUTTON_HEIGHT)),
                Some(Icon::Play),
                "Play",
                true,
            )
            .clicked()
        {
            self.play_all(key, false);
            // The page is taken out of the map while it is drawn, so show its first song from here.
            if !self.playback.shuffle
                && let Some(track) = page.tracks.first()
            {
                self.show_track(track.clone());
            }
        }
        if self
            .pill(
                ui,
                "shuffle",
                Rect::from_min_size(
                    at + vec2(play + HEADER_GAP, 0.0),
                    vec2(shuffle, HEADER_BUTTON_HEIGHT),
                ),
                Some(Icon::Shuffle),
                "Shuffle",
                false,
            )
            .clicked()
        {
            self.play_all(key, true);
        }
    }

    fn save_button(
        &mut self,
        ui: &mut Ui,
        key: &str,
        card: &Card,
        saved: bool,
        at: Pos2,
        width: f32,
    ) {
        let icon = if saved { Icon::StarFilled } else { Icon::Star };
        let about = match (uri_kind(key) == "artist", saved) {
            (true, true) => "Stop following",
            (true, false) => "Follow this artist",
            (_, true) => "Remove from your library",
            (_, false) => "Add to your library",
        };
        let text = if width > HEADER_BUTTON_HEIGHT {
            save_button_look(key, saved).0
        } else {
            about
        };
        let area = Rect::from_min_size(at, vec2(width, HEADER_BUTTON_HEIGHT));
        let mut response = self.pill(ui, "save", area, Some(icon), text, false);
        if text != about {
            response = response.on_hover_text(about);
        }
        if response.clicked() {
            self.set_card_saved(card, !saved);
        }
    }

    fn filter_field(&mut self, ui: &mut Ui, key: &str, rect: Rect) {
        let mut filter = std::mem::take(&mut self.filter);
        ui.painter().rect_filled(rect, 21.0, overlay(0.1));
        self.icons.paint(
            ui.painter(),
            Icon::Search,
            pos2(rect.left() + 20.0, rect.center().y),
            14.0,
            dim(),
        );
        ui.place(
            Rect::from_min_max(rect.min + vec2(38.0, 0.0), rect.max - vec2(12.0, 0.0)),
            egui::TextEdit::singleline(&mut filter)
                .id(Id::unique(("filter", key)))
                .hint_text(egui::RichText::new("Find in list").color(dim()))
                .font(regular(13.0))
                .frame(egui::Frame::NONE)
                .align(egui::Align2::LEFT_CENTER),
        );
        self.filter = filter;
    }
}

/// From 0, the smallest header, to 1, the full one.
fn header_growth(page_width: f32) -> f32 {
    egui::remap_clamp(page_width, 400.0..=COMFORTABLE_PAGE_WIDTH, 0.0..=1.0)
}

pub fn header_cover_rect(page_corner: Pos2, page_width: f32) -> Rect {
    let size = egui::lerp(
        SMALL_HEADER_COVER_SIZE..=HEADER_COVER_SIZE,
        header_growth(page_width),
    );
    Rect::from_min_size(page_corner + vec2(PAGE_PADDING, 14.0), Vec2::splat(size))
}

/// The widths of Play, Shuffle and Save. The ones that don't fit lose their text.
fn header_button_widths(space: f32, save: f32, has_more: bool) -> [f32; 3] {
    let mut widths = [116.0, 122.0, save];
    let more = if has_more {
        HEADER_BUTTON_HEIGHT + HEADER_GAP
    } else {
        0.0
    };
    for i in [1, 2, 0] {
        let shown = widths.iter().filter(|w| **w > 0.0).count();
        let used = widths.iter().sum::<f32>() + (shown - 1) as f32 * HEADER_GAP + more;
        if used > space {
            widths[i] = widths[i].min(HEADER_BUTTON_HEIGHT);
        }
    }
    widths
}

/// The album only has their names. The songs have their pages, but guests are on them too.
fn album_artists(page: &Content) -> Vec<Named> {
    let mut artists: Vec<Named> = vec![];
    for artist in page.tracks.iter().flat_map(|t| &t.artists) {
        if !artists.contains(artist) {
            artists.push(artist.clone());
        }
    }
    let names = &page.card.subtitle;
    if let Some(only) = artists.iter().find(|a| a.name == *names) {
        return vec![only.clone()];
    }
    let place = |artist: &Named| names.split(", ").position(|name| name == artist.name);
    artists.retain(|artist| place(artist).is_some());
    artists.sort_by_key(place);
    artists
}

/// Year, number of songs and length.
fn header_facts(key: &str, page: &Content) -> Vec<String> {
    let count = page.card.count.max(page.tracks.len() as u32);
    let length: u64 = page.tracks.iter().map(|t| t.duration_ms).sum::<u64>() / 60_000;
    let mut facts = vec![];
    if uri_kind(key) == "album" && !page.card.version.is_empty() {
        facts.push(page.card.version.clone());
    }
    if uri_kind(key) != "artist" {
        facts.push(format!(
            "{count} {}",
            if count == 1 { "song" } else { "songs" }
        ));
        if page.done && length > 0 {
            facts.push(if length >= 60 {
                format!("{} h {} min", length / 60, length % 60)
            } else {
                format!("{length} min")
            });
        }
    }
    facts
}

/// The button's text and width.
fn save_button_look(key: &str, saved: bool) -> (&'static str, f32) {
    match (uri_kind(key) == "artist", saved) {
        (true, true) => ("Following", 126.0),
        (true, false) => ("Follow", 108.0),
        (_, true) => ("Saved", 104.0),
        (_, false) => ("Save", 98.0),
    }
}
