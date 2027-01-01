//! The Replay page.
use super::*;

impl App {
    pub fn replay_page(&mut self, ui: &mut Ui, key: &str) {
        const SPANS: [(&str, &str); 3] = [
            ("4 weeks", "replay:short_term"),
            ("6 months", "replay:medium_term"),
            ("1 year", "replay:long_term"),
        ];
        let rect = allocate_space(ui, 62.0);
        text_line(
            ui,
            pos2(rect.left() + PAGE_PADDING, rect.center().y - 4.0),
            Align2::LEFT_CENTER,
            300.0,
            "Replay",
            heavy(34.0),
            fg(),
        );
        let at = SPANS.iter().position(|(_, k)| *k == key).unwrap_or(0);
        const STRIP: Vec2 = vec2(285.0, 38.0);
        let below = ui.ctx().animate_bool_with_time(
            Id::unique("span-below"),
            rect.width() < COMFORTABLE_PAGE_WIDTH,
            REFLOW_TIME,
        );
        allocate_space(ui, (STRIP.y + 8.0) * below);
        let corner = pos2(
            rect.right() - PAGE_PADDING - STRIP.x,
            rect.center().y - 21.0,
        )
        .lerp(rect.left_bottom() + vec2(PAGE_PADDING, 0.0), below);
        let strip = Rect::from_min_size(corner, STRIP);
        if let Some(i) = self.segmented_control(ui, "span", strip, &SPANS.map(|s| s.0), at) {
            // All time ranges share one step in the back history.
            self.back_stack.pop();
            self.open_page(SPANS[i].1);
        }
        let Some(page) = self.pages.remove(key) else {
            self.loading_page(ui, key);
            return;
        };
        if page.error.is_some() {
            self.page_body(ui, key, &page);
        } else if let Some(first) = page.tracks.first() {
            self.replay_top_song(ui, &page.tracks, first);
            for (name, cards) in &page.shelves {
                self.shelf(ui, name, cards, false);
            }
            section_title(ui, "Top Songs");
            self.track_rows(
                ui,
                key,
                &page.tracks,
                &(0..page.tracks.len()).collect::<Vec<_>>(),
            );
        } else {
            let rect = allocate_space(ui, 200.0);
            text_line(
                ui,
                rect.center(),
                Align2::CENTER_CENTER,
                rect.width(),
                "Spotify hasn't counted enough plays yet.",
                medium(15.0),
                dim(),
            );
        }
        self.pages.entry(key.to_owned()).or_insert(page);
    }

    fn replay_top_song(&mut self, ui: &mut Ui, tracks: &[Track], first: &Track) {
        let card = top_song_card(ui);
        let tint = self
            .covers
            .get(&first.art.large)
            .map_or(card_fill(), |c| c.tint);
        let _cover = on_cover(true);
        ui.painter()
            .rect_filled(card, 22.0, mix_colors(Color32::BLACK, tint, 0.85));
        let art = Rect::from_min_size(
            card.min + vec2(20.0, 20.0),
            Vec2::splat(card.height() - 40.0),
        );
        ui.painter().add(
            egui::Shadow {
                offset: [0, 10],
                blur: 30,
                spread: 0,
                color: Color32::from_black_alpha(110),
            }
            .as_shape(art, 14),
        );
        self.cover(ui, art, &first.art.large, 14.0);
        let (x, width) = (art.right() + 28.0, card.right() - art.right() - 56.0);
        text_line(
            ui,
            pos2(x, card.top() + 48.0),
            Align2::LEFT_CENTER,
            width,
            "Your number one song",
            semibold(14.0),
            overlay(0.75),
        );
        text_line(
            ui,
            pos2(x, card.top() + 82.0),
            Align2::LEFT_CENTER,
            width,
            &first.name,
            heavy(34.0),
            fg(),
        );
        text_line(
            ui,
            pos2(x, card.top() + 114.0),
            Align2::LEFT_CENTER,
            width,
            &first.artist_names(),
            medium(16.0),
            overlay(0.75),
        );
        if self
            .pill(
                ui,
                "replay-play",
                Rect::from_min_size(pos2(x, card.bottom() - 62.0), vec2(140.0, 42.0)),
                Some(Icon::Play),
                "Play all",
                true,
            )
            .clicked()
        {
            self.play_tracks(tracks.to_vec());
        }
    }
}

pub fn top_song_card(ui: &mut Ui) -> Rect {
    let rect = allocate_space(ui, 232.0);
    Rect::from_min_max(
        rect.min + vec2(PAGE_PADDING, 6.0),
        rect.max - vec2(PAGE_PADDING, 12.0),
    )
}
