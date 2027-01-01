//! The big cards at the top of Home.
use super::*;

pub const PICK_GAP: f32 = 18.0;

/// One of the big cards at the top of Home.
pub struct Pick<'a> {
    pub small: &'a str,
    pub big: &'a str,
    pub about: &'a str,
    pub uri: &'a str,
    pub art: &'a str,
}

impl App {
    pub fn top_picks(&mut self, ui: &mut Ui, page: &Content) {
        section_title(ui, "Top Picks for You");
        let picks = find_picks(page);
        let page_width = ui.available_width();
        let columns = ui.ctx().animate_value_with_time(
            Id::unique("pick-columns"),
            pick_columns(page_width).min(picks.len()) as f32,
            REFLOW_TIME,
        );
        let size = pick_size(page_width, columns);
        let row_rect = allocate_space(ui, size.y + 10.0);
        let shade = self.cached_texture(ui.ctx(), "shade", || {
            egui::ColorImage::new(
                [1, 64],
                (0..64)
                    .map(|y| {
                        Color32::from_black_alpha(
                            (((y as f32 / 63.0 - 0.3).max(0.0) / 0.7).powf(0.8) * 225.0) as u8,
                        )
                    })
                    .collect(),
            )
        });
        ui.scope(|ui| {
            // A card without a place slides out here.
            let mut visible = ui.clip_rect();
            visible.max.x = visible.max.x.min(row_rect.right() - PAGE_PADDING + 1.0);
            ui.set_clip_rect(visible);
            for (i, pick) in picks.iter().take(columns.ceil() as usize).enumerate() {
                let rect = Rect::from_min_size(
                    row_rect.min + vec2(PAGE_PADDING + i as f32 * (size.x + PICK_GAP), 0.0),
                    size,
                );
                self.draw_arriving(ui, i, rect, |app, ui, rect| {
                    app.top_pick(ui, i, rect, pick, shade);
                });
            }
        });
    }

    fn top_pick(&mut self, ui: &mut Ui, i: usize, rect: Rect, pick: &Pick, shade: egui::TextureId) {
        let Pick {
            small,
            big,
            about,
            uri,
            art,
        } = pick;
        let response = ui
            .interact(rect, Id::unique(("pick", i)), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, big));
        let over = response.contains_pointer();
        let _cover = on_cover(true);
        ui.painter().rect_filled(rect, 20.0, card_fill());
        if let Some(cover) = self.covers.get(art) {
            ui.painter().add(
                egui::epaint::RectShape::filled(rect, 20.0, fg())
                    .with_texture(cover.texture.id(), filling_part(rect.size())),
            );
        }
        paint_texture(ui, rect, 20.0, shade, fg());
        ui.painter().rect_stroke(
            rect,
            20.0,
            Stroke::new(1.0, overlay(if over { 0.28 } else { 0.08 })),
            StrokeKind::Inside,
        );
        let (x, left) = (
            rect.left() + 18.0,
            rect.width() - 36.0 - if over { 46.0 } else { 0.0 },
        );
        text_line(
            ui,
            pos2(x, rect.bottom() - 66.0),
            Align2::LEFT_CENTER,
            left,
            small,
            medium(13.0),
            overlay(0.85),
        );
        text_line(
            ui,
            pos2(x, rect.bottom() - 44.0),
            Align2::LEFT_CENTER,
            left,
            big,
            bold(20.0),
            fg(),
        );
        text_line(
            ui,
            pos2(x, rect.bottom() - 22.0),
            Align2::LEFT_CENTER,
            left,
            about,
            regular(12.5),
            overlay(0.75),
        );
        let shuffle = *uri == "liked";
        if over
            && self
                .round_button(
                    ui,
                    ("pick-play", i),
                    if shuffle { Icon::Shuffle } else { Icon::Play },
                    rect.max - vec2(36.0, 38.0),
                    21.0,
                    Color32::from_rgb(62, 62, 66),
                    "Play",
                )
                .clicked()
        {
            self.play_all(uri, shuffle);
        } else if response.clicked() {
            self.open_page(uri);
        }
    }
}

fn find_picks(page: &Content) -> Vec<Pick<'_>> {
    let mut picks = vec![Pick {
        small: "Shuffle",
        big: "Liked Songs",
        about: "Your whole collection, in a random order.",
        uri: "liked",
        art: &page.tracks[0].art.large,
    }];
    if let Some(track) = page
        .tracks
        .iter()
        .find(|t| t.album.uri != page.tracks[0].album.uri)
    {
        picks.push(Pick {
            small: "Most played this month",
            big: &track.album.name,
            about: "The album you keep coming back to.",
            uri: &track.album.uri,
            art: &track.art.large,
        });
    }
    if let Some(card) = &page.forgotten {
        picks.push(Pick {
            small: "Not played lately",
            big: &card.name,
            about: "Favourites you haven't heard in a while.",
            uri: &card.uri,
            art: &card.art.large,
        });
    }
    if let Some(card) = page
        .shelves
        .iter()
        .find(|(n, _)| n == "Your Artists")
        .and_then(|(_, c)| c.first())
    {
        picks.push(Pick {
            small: "An artist you love",
            big: &card.name,
            about: "Their most popular songs.",
            uri: &card.uri,
            art: &card.art.large,
        });
    }
    if let Some(card) = page
        .shelves
        .iter()
        .find(|(n, _)| n == "Recently Played")
        .and_then(|(_, c)| c.iter().find(|c| picks.iter().all(|p| p.uri != c.uri)))
    {
        picks.push(Pick {
            small: "Pick up where you left off",
            big: &card.name,
            about: "You played this lately.",
            uri: &card.uri,
            art: &card.art.large,
        });
    }
    picks
}

/// How many cards fit beside each other.
pub fn pick_columns(page_width: f32) -> usize {
    match page_width {
        ..540.0 => 2,
        ..=1020.0 => 3,
        _ => 4,
    }
}

pub fn pick_size(page_width: f32, columns: f32) -> Vec2 {
    let width = (page_width - PAGE_PADDING * 2.0 + PICK_GAP) / columns - PICK_GAP;
    vec2(width, (width * 0.92).clamp(200.0, 300.0))
}
