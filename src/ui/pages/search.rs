//! Search results.
use super::*;

/// How many songs a search shows above the artists and albums.
const BEST_RESULTS: usize = 8;
/// More results load when the end of the page is this close to the window.
const LOAD_AHEAD: f32 = 600.0;

impl App {
    /// The best songs, then everything else, then the remaining songs for as long as the user scrolls.
    pub fn search_results(&mut self, ui: &mut Ui, key: &str, page: &Content) {
        if page.tracks.is_empty() && page.shelves.is_empty() {
            nothing_here(ui);
            return;
        }
        let order: Vec<usize> = (0..page.tracks.len()).collect();
        let best = order.len().min(BEST_RESULTS);
        self.row_order = None;
        self.can_reorder = false;
        self.handle_row_keys(ui, key, &page.tracks, &order);
        if best > 0 {
            section_title(ui, "Songs");
            self.draw_rows(ui, key, &page.tracks, &order, 0..best);
        }
        for (name, cards) in &page.shelves {
            self.shelf(ui, name, cards, false);
        }
        if order.len() > best {
            section_title(ui, "More songs");
            self.draw_rows(ui, key, &page.tracks, &order, best..order.len());
        }
        if let Some(from) = page.more_from {
            self.more_results_footer(ui, key, from);
        }
    }

    fn more_results_footer(&mut self, ui: &mut Ui, key: &str, from: usize) {
        let rect = allocate_space(ui, 56.0);
        let state = self.more_results.get(key).copied();
        if state == Some(MoreResults::Failed) {
            let button = Rect::from_center_size(rect.center(), vec2(110.0, 34.0));
            if self
                .pill(ui, "more-again", button, None, "Try again", false)
                .clicked()
            {
                self.more_results.remove(key);
            }
            return;
        }
        text_line(
            ui,
            rect.center(),
            Align2::CENTER_CENTER,
            300.0,
            "Loading more",
            regular(13.0),
            dim(),
        );
        if state.is_none() && rect.top() < ui.clip_rect().bottom() + LOAD_AHEAD {
            self.more_results
                .insert(key.to_owned(), MoreResults::Loading);
            self.send(Ask::LoadMoreResults(key.to_owned(), from));
        }
    }
}
