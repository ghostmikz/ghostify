//! Albums, artists and playlists as cards.
use super::*;

pub const TILE_RADIUS: f32 = 14.0;
pub const TILE_GAP: f32 = 18.0;

/// Where the cards of a page go.
struct CardGrid {
    /// A fraction between two layouts.
    columns: f32,
    /// From one card to the next.
    step: Vec2,
}

impl CardGrid {
    pub fn place(&self, card: usize) -> Vec2 {
        let place = |columns: f32| {
            let columns = columns as usize;
            vec2((card % columns) as f32, (card / columns) as f32) * self.step
        };
        let (fewer, more) = (place(self.columns.floor()), place(self.columns.ceil()));
        fewer + (more - fewer) * self.columns.fract()
    }

    pub fn rows(&self, cards: usize) -> f32 {
        let rows = |columns: f32| cards.div_ceil(columns as usize) as f32;
        let (fewer, more) = (rows(self.columns.floor()), rows(self.columns.ceil()));
        egui::lerp(fewer..=more, self.columns.fract())
    }

    /// Returns how much further to scroll, so that the same cards stay on the screen when the window
    /// gets another size.
    fn keep_place(&self, ui: &Ui, id: Id, cards: usize, top: f32, page_width: f32) -> f32 {
        let screen_top = ui.clip_rect().top();
        let hidden = |card: usize| (screen_top - top - self.place(card).y) / self.step.y;
        let kept = ui
            .data(|d| d.get_temp::<Option<ScrollAnchor>>(id))
            .flatten();
        let is_moving = self.columns.fract() > 0.0
            || kept.is_some_and(|k| (k.page_width, k.columns) != (page_width, self.columns));
        let mut moved = 0.0;
        let anchor = if is_moving {
            kept.map(|kept| {
                moved = (kept.hidden - hidden(kept.card)) * self.step.y;
                ScrollAnchor {
                    page_width,
                    columns: self.columns,
                    ..kept
                }
            })
        } else {
            let row = ((screen_top - top) / self.step.y).round().max(0.0);
            let card = row as usize * self.columns as usize;
            (screen_top > top && card < cards).then(|| ScrollAnchor {
                card,
                hidden: hidden(card),
                page_width,
                columns: self.columns,
            })
        };
        ui.data_mut(|d| d.insert_temp(id, anchor));
        moved
    }
}

/// The card at the top of the screen, which stays there while the others move.
#[derive(Clone, Copy)]
struct ScrollAnchor {
    card: usize,
    /// How much of it is above the screen, as a part of its height.
    hidden: f32,
    page_width: f32,
    columns: f32,
}

impl App {
    pub fn shelf(&mut self, ui: &mut Ui, name: &str, cards: &[Card], all: bool) {
        let head = section_title(ui, name);
        let wide = head.width() - PAGE_PADDING * 2.0;
        let columns = shelf_columns(wide);
        let id = Id::unique(("shelf", self.page().to_owned(), name));
        // A fraction while the cards move to their places in another number of columns.
        let shown_columns =
            ui.ctx()
                .animate_value_with_time(id.with("columns"), columns as f32, REFLOW_TIME);
        let size = (wide + TILE_GAP) / shown_columns - TILE_GAP;
        let grid = CardGrid {
            columns: shown_columns,
            step: vec2(size + TILE_GAP, size + 58.0),
        };
        let at = if all {
            0
        } else {
            self.shelf_buttons(ui, id, head, cards.len().div_ceil(columns))
        };
        let rows = if all { grid.rows(cards.len()) } else { 1.0 };
        let row_rect = allocate_space(ui, rows * grid.step.y);
        let slide = if all {
            0.0
        } else {
            ui.ctx()
                .animate_value_with_time(id.with("slide"), at as f32, 0.22)
                * (wide + TILE_GAP)
        };
        let higher = if all {
            grid.keep_place(ui, id.with("anchor"), cards.len(), row_rect.top(), wide)
        } else {
            0.0
        };
        // The scrolling shows in the next frame, so this one draws the cards higher.
        self.scroll_further += higher;
        let clip = ui.clip_rect();
        let window = Rect::from_min_max(
            pos2(row_rect.left() + PAGE_PADDING - 1.0, clip.top()),
            pos2(row_rect.right() - PAGE_PADDING + 1.0, clip.bottom()),
        );
        ui.scope(|ui| {
            ui.set_clip_rect(window.intersect(clip));
            for (i, card) in cards.iter().enumerate() {
                let place = if all {
                    grid.place(i)
                } else {
                    vec2(i as f32 * grid.step.x - slide, 0.0)
                };
                let min = row_rect.min + vec2(PAGE_PADDING, -higher) + place;
                let rect = Rect::from_min_size(min, vec2(size, grid.step.y - 8.0));
                if !ui.is_rect_visible(rect) {
                    continue;
                }
                self.draw_arriving(ui, i, rect, |app, ui, rect| {
                    app.card_tile(ui, id.with(&card.uri), rect, card);
                });
            }
        });
    }

    /// The buttons that turn a shelf's pages. Returns which page to show.
    fn shelf_buttons(&mut self, ui: &mut Ui, id: Id, head: Rect, pages: usize) -> usize {
        let mut at = ui
            .data(|d| d.get_temp::<usize>(id))
            .unwrap_or(0)
            .min(pages.saturating_sub(1));
        if pages > 1 {
            let y = head.bottom() - 22.0;
            if at > 0
                && self
                    .icon_button(
                        ui,
                        id.with("l"),
                        Icon::Back,
                        pos2(head.right() - PAGE_PADDING - 44.0, y),
                        17.0,
                        dim(),
                        "Back",
                    )
                    .clicked()
            {
                at -= 1;
            }
            if at + 1 < pages
                && self
                    .icon_button(
                        ui,
                        id.with("r"),
                        Icon::Right,
                        pos2(head.right() - PAGE_PADDING - 10.0, y),
                        17.0,
                        dim(),
                        "More",
                    )
                    .clicked()
            {
                at += 1;
            }
            ui.data_mut(|d| d.insert_temp(id, at));
        }
        at
    }

    fn card_menu(&mut self, ui: &mut Ui, card: &Card) {
        let artist = uri_kind(&card.uri) == "artist";
        ui.set_min_width(150.0);
        if ui.button("Play").clicked() {
            self.play_all(&card.uri, false);
            ui.close();
        }
        if ui.button("Shuffle").clicked() {
            self.play_all(&card.uri, true);
            ui.close();
        }
        self.radio_menu_item(ui, &card.uri, &card.name);
        if let Some(saved) = self.is_saved(&card.uri) {
            let text = match (artist, saved) {
                (true, true) => "Stop following",
                (true, false) => "Follow",
                (_, true) => "Remove from library",
                (_, false) => "Save to library",
            };
            if ui.button(text).clicked() {
                self.set_card_saved(card, !saved);
                ui.close();
            }
        }
        if ui.button("Copy link").clicked() {
            ui.ctx().copy_text(format!(
                "https://open.spotify.com/{}/{}",
                uri_kind(&card.uri),
                crate::model::uri_id(&card.uri)
            ));
            self.toast("Copied");
            ui.close();
        }
    }

    fn card_tile(&mut self, ui: &mut Ui, id: Id, rect: Rect, card: &Card) {
        let response = ui
            .interact(rect, id, Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &card.name));
        let art = Rect::from_min_size(rect.min, Vec2::splat(rect.width()));
        let artist = uri_kind(&card.uri) == "artist";
        let radius = if artist {
            art.width() / 2.0
        } else {
            TILE_RADIUS
        };
        self.cover(ui, art, &card.art.medium, radius);
        let hover =
            ui.ctx()
                .animate_bool_with_time(id.with("h"), response.contains_pointer(), 0.14);
        if hover > 0.0 {
            ui.painter()
                .rect_filled(art, radius, Color32::from_black_alpha((90.0 * hover) as u8));
        }
        let (align, x) = if artist {
            (Align2::CENTER_CENTER, rect.center().x)
        } else {
            (Align2::LEFT_CENTER, rect.left())
        };
        text_line(
            ui,
            pos2(x, art.bottom() + 17.0),
            align,
            rect.width(),
            &card.name,
            semibold(14.0),
            fg(),
        );
        text_line(
            ui,
            pos2(x, art.bottom() + 36.0),
            align,
            rect.width(),
            &card.subtitle,
            regular(12.5),
            dim(),
        );
        if response.secondary_clicked() {
            self.request_saved_state(&card.uri);
        }
        response.context_menu(|ui| self.card_menu(ui, card));
        let _cover = on_cover(true);
        if response.contains_pointer()
            && self
                .round_button(
                    ui,
                    id.with("play"),
                    Icon::Play,
                    if artist {
                        art.center()
                    } else {
                        art.right_bottom() - vec2(30.0, 30.0)
                    },
                    20.0,
                    Color32::from_rgb(62, 62, 66),
                    "Play",
                )
                .clicked()
        {
            self.play_all(&card.uri, false);
        } else if response.clicked() {
            self.start_cover_flight(card, art);
            self.open_page(&card.uri);
        }
    }
}

/// How many cards fit beside each other.
pub fn shelf_columns(width: f32) -> usize {
    ((width + TILE_GAP) / 186.0).floor().max(2.0) as usize
}
