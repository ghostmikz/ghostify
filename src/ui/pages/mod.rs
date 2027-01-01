//! Home, search, the library, playlists, albums, artists and settings.
mod cards;
mod header;
mod replay;
mod search;
mod settings;
mod song_menu;
mod songs;
mod top_bar;
mod top_picks;

use super::*;
use crate::platform::{COMMAND_KEY, TRAY_PLACE};
pub use cards::TILE_RADIUS;
pub use header::HEADER_RADIUS;
use header::*;
#[cfg(test)]
pub use songs::matching_rows;
pub use songs::{RowOrder, Sort};

const PAGE_PADDING: f32 = 30.0;

impl App {
    pub fn show_page(&mut self, ui: &mut Ui, area: Rect) {
        let key = self.page().to_owned();
        let key = if key == "search" && !self.query.trim().is_empty() {
            format!("search:{}", self.query.trim())
        } else {
            key
        };
        self.paint_page_tint(ui, &key, area);
        let full_body = Rect::from_min_max(
            area.min + vec2(0.0, TOP_BAR_HEIGHT),
            area.max - vec2(2.0, 0.0),
        );
        // The queue may cover a part.
        let clip = full_body.intersect(ui.clip_rect());
        if self.page_transition.0 != self.page() {
            self.page_transition = (self.page().to_owned(), Instant::now());
        }
        let come = ease_out(self.page_transition.1.elapsed().as_secs_f32() / 0.24);
        if come < 1.0 {
            ui.ctx().request_repaint();
        }
        let body = full_body.translate(vec2(0.0, (1.0 - come) * 18.0));
        ui.scope_builder(egui::UiBuilder::new().max_rect(body).id_salt(&key), |ui| {
            ui.set_clip_rect(clip);
            ui.set_opacity(come);
            let mut scroll_area = egui::ScrollArea::vertical()
                .id_salt(&key)
                .auto_shrink(false);
            if let Some((page, offset)) = self.next_scroll.take()
                && page == key
            {
                scroll_area = scroll_area.vertical_scroll_offset(offset);
            }
            let scrolled = scroll_area.show(ui, |ui| {
                ui.set_width(body.width());
                match key.as_str() {
                    "settings" => self.settings_page(ui),
                    "search" => {
                        let rect = allocate_space(ui, 220.0);
                        text_line(
                            ui,
                            rect.center(),
                            Align2::CENTER_CENTER,
                            rect.width(),
                            "Find songs, artists, albums and playlists.",
                            regular(15.0),
                            dim(),
                        );
                    }
                    k if k.starts_with("replay:") => self.replay_page(ui, &key),
                    _ => self.content(ui, &key),
                }
                allocate_space(ui, 28.0);
            });
            let further = std::mem::take(&mut self.scroll_further);
            if further != 0.0 {
                let furthest = (scrolled.content_size.y - scrolled.inner_rect.height()).max(0.0);
                let offset = scrolled.state.clamped_offset().y + further;
                self.next_scroll = Some((key.clone(), offset.clamp(0.0, furthest)));
                ui.ctx().request_repaint();
            }
        });
        let has_results = key.starts_with("search:")
            && self
                .pages
                .get(&key)
                .is_some_and(|page| !page.tracks.is_empty() || !page.shelves.is_empty());
        if has_results
            && ui.rect_contains_pointer(clip)
            && ui.input(|i| i.pointer.primary_clicked())
        {
            self.remember_search();
        }
        ui.scope(|ui| {
            ui.set_clip_rect(clip);
            self.paint_cover_flight(
                ui,
                &key,
                header_cover_rect(full_body.min, full_body.width()),
            );
        });
        self.top_bar(ui, area);
    }

    /// The colour of the cover, fading out below the top of the page.
    fn paint_page_tint(&mut self, ui: &Ui, key: &str, area: Rect) {
        if let Some(cover) = self
            .pages
            .get(key)
            .map(|p| p.card.art.large.clone())
            .and_then(|u| self.covers.get(&u))
        {
            let mut mesh = egui::Mesh::default();
            let top = Rect::from_min_size(area.min, vec2(area.width(), 380.0));
            let (above, below) = (
                mix_colors(bg(), cover.tint, if is_light() { 0.4 } else { 0.72 }),
                bg(),
            );
            mesh.colored_vertex(top.left_top(), above);
            mesh.colored_vertex(top.right_top(), above);
            mesh.colored_vertex(top.left_bottom(), below);
            mesh.colored_vertex(top.right_bottom(), below);
            mesh.add_triangle(0, 1, 2);
            mesh.add_triangle(1, 2, 3);
            ui.painter()
                .with_clip_rect(area.shrink2(vec2(1.0, 1.0)).intersect(ui.clip_rect()))
                .add(mesh);
        }
    }

    fn loading_note(&self, ui: &mut Ui) {
        let rect = allocate_space(ui, 260.0);
        let line = |y: f32, text: &str| {
            text_line(
                ui,
                rect.center() + vec2(0.0, y),
                Align2::CENTER_CENTER,
                rect.width() - 80.0,
                text,
                medium(15.0),
                dim(),
            );
        };
        if let Some(why) = &self.sign_in_delay {
            line(-12.0, why);
            line(12.0, "Ghostify keeps trying by itself.");
        } else {
            line(0.0, "Loading");
        }
    }

    /// The end of a list that isn't complete yet. Returns its place, and whether the user wants to try
    /// again after a failure.
    fn loading_more_row(&mut self, ui: &mut Ui, key: &str) -> (Rect, bool) {
        let rect = allocate_space(ui, 56.0);
        if self.more_results.get(key) != Some(&MoreResults::Failed) {
            text_line(
                ui,
                rect.center(),
                Align2::CENTER_CENTER,
                300.0,
                "Loading more",
                regular(13.0),
                dim(),
            );
            return (rect, false);
        }
        let button = Rect::from_center_size(rect.center(), vec2(110.0, 34.0));
        let is_clicked = self
            .pill(ui, "more-again", button, None, "Try again", false)
            .clicked();
        if is_clicked {
            self.more_results.remove(key);
        }
        (rect, is_clicked)
    }

    pub fn content(&mut self, ui: &mut Ui, key: &str) {
        let Some(page) = self.pages.remove(key) else {
            self.loading_note(ui);
            return;
        };
        // Taken out of the map while drawing to avoid copying its songs every frame.
        self.page_body(ui, key, &page);
        let mut page = page;
        if let Some((_, rows)) = self.removed_rows.take_if(|(k, _)| k == key) {
            self.take_off_page(key, &mut page, &rows);
        }
        self.pages.entry(key.to_owned()).or_insert(page);
    }

    fn page_body(&mut self, ui: &mut Ui, key: &str, page: &Content) {
        if key == "home" {
            page_title(ui, "Listen Now");
        }
        if key == "library" {
            page_title(ui, "Library");
        }
        if let Some(error) = &page.error {
            self.page_error(ui, key, error);
            return;
        }
        if key.starts_with("search:") {
            self.search_results(ui, key, page);
            return;
        }
        if !page.card.name.is_empty() {
            self.header(ui, key, page);
        }
        if key == "home" && !page.tracks.is_empty() {
            self.top_picks(ui, page);
        }
        if key == "home" {
            self.home_shelves(ui, page);
        }
        if !page.tracks.is_empty() {
            self.page_songs(ui, key, page);
        }
        if key != "home" {
            for (name, cards) in &page.shelves {
                self.shelf(ui, name, cards, key == "library");
            }
        }
        if page.done && page.tracks.is_empty() && page.shelves.is_empty() {
            nothing_here(ui);
        }
    }

    /// New Releases come in later than the rest of Home, so they have a page of their own.
    fn home_shelves(&mut self, ui: &mut Ui, page: &Content) {
        let releases = self.pages.remove(NEW_RELEASES);
        let has_recent = page
            .shelves
            .first()
            .is_some_and(|(name, _)| name == "Recently Played");
        let (recent, others) = page.shelves.split_at(usize::from(has_recent));
        let new = releases.iter().flat_map(|r| &r.shelves);
        for (name, cards) in recent.iter().chain(new).chain(others) {
            self.shelf(ui, name, cards, false);
        }
        if let Some(releases) = releases {
            self.pages.entry(NEW_RELEASES.into()).or_insert(releases);
        }
    }

    fn page_error(&mut self, ui: &mut Ui, key: &str, error: &str) {
        let rect = allocate_space(ui, 150.0);
        let known = self
            .playlists
            .iter()
            .find(|c| c.uri == key)
            .map(|c| c.name.clone());
        if let Some(name) = &known {
            text_line(
                ui,
                rect.center_top() + vec2(0.0, 44.0),
                Align2::CENTER_CENTER,
                rect.width() - 80.0,
                name,
                bold(22.0),
                fg(),
            );
        }
        text_line(
            ui,
            rect.center() + vec2(0.0, 14.0),
            Align2::CENTER_CENTER,
            rect.width() - 80.0,
            error,
            medium(14.5),
            dim(),
        );
        let rect = allocate_space(ui, 44.0);
        if known.is_some() {
            if self
                .pill(
                    ui,
                    "play-anyway",
                    Rect::from_center_size(rect.center() - vec2(58.0, 0.0), vec2(108.0, 34.0)),
                    Some(Icon::Play),
                    "Play",
                    true,
                )
                .clicked()
            {
                self.play_all(key, false);
            }
            if self
                .pill(
                    ui,
                    "shuffle-anyway",
                    Rect::from_center_size(rect.center() + vec2(58.0, 0.0), vec2(108.0, 34.0)),
                    Some(Icon::Shuffle),
                    "Shuffle",
                    false,
                )
                .clicked()
            {
                self.play_all(key, true);
            }
        } else if self
            .pill(
                ui,
                "again",
                Rect::from_center_size(rect.center(), vec2(110.0, 34.0)),
                None,
                "Try again",
                false,
            )
            .clicked()
        {
            self.send(Ask::Load(key.to_owned()));
        }
    }
}

pub fn allocate_space(ui: &mut Ui, height: f32) -> Rect {
    ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover())
        .0
}

fn nothing_here(ui: &mut Ui) {
    let rect = allocate_space(ui, 160.0);
    text_line(
        ui,
        rect.center(),
        Align2::CENTER_CENTER,
        rect.width(),
        "Nothing here yet.",
        medium(15.0),
        dim(),
    );
}

fn page_title(ui: &mut Ui, text: &str) {
    let rect = allocate_space(ui, 56.0);
    text_line(
        ui,
        pos2(rect.left() + PAGE_PADDING, rect.center().y - 2.0),
        Align2::LEFT_CENTER,
        rect.width(),
        text,
        heavy(34.0),
        fg(),
    );
}

fn section_title(ui: &mut Ui, text: &str) -> Rect {
    let rect = allocate_space(ui, 56.0);
    text_line(
        ui,
        pos2(rect.left() + PAGE_PADDING, rect.bottom() - 22.0),
        Align2::LEFT_CENTER,
        rect.width() - PAGE_PADDING * 2.0 - 80.0,
        text,
        bold(21.0),
        fg(),
    );
    rect
}
