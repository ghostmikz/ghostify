//! Moving from page to page.
use super::*;

impl App {
    pub fn page(&self) -> &str {
        self.back_stack.last().map(String::as_str).unwrap_or("home")
    }

    pub fn open_page(&mut self, key: &str) {
        if key.is_empty() {
            return;
        }
        if key == "settings" {
            self.opens_at_login = self.autostart.is_on();
        }
        self.player_open = false;
        if self.page() != key || self.back_stack.is_empty() {
            self.back_stack.push(key.to_owned());
            if self.back_stack.len() > 60 {
                self.back_stack.remove(0);
            }
            self.forward_stack.clear();
            self.reset_page_view();
        }
        self.reload_page(key);
    }

    /// The page scrolls to the song as soon as that part of it has loaded.
    pub fn open_page_at_playing_song(&mut self, key: &str) {
        self.open_page(key);
        self.filter.clear();
        self.goes_to_playing_song = true;
    }

    pub fn reload_page(&mut self, key: &str) {
        if matches!(key, "settings" | "search") {
            return;
        }
        // Retry pages that failed.
        if self.pages.get(key).is_some_and(|p| p.error.is_some()) {
            self.pages.remove(key);
        }
        if self.pages.len() > 40 {
            let search = format!("search:{}", self.query.trim());
            let kept = ["home", NEW_RELEASES, "library"];
            let trail = &self.back_stack[self.back_stack.len().saturating_sub(12)..];
            self.pages
                .retain(|k, _| trail.contains(k) || kept.contains(&k.as_str()) || *k == search);
        }
        if self.account.is_some() {
            self.send(Ask::Load(key.to_owned()));
        }
        self.request_saved_state(key);
    }

    pub fn go_back(&mut self) {
        if self.player_open {
            self.player_open = false;
        } else if self.back_stack.len() > 1 {
            self.forward_stack.extend(self.back_stack.pop());
            self.reset_page_view();
            let key = self.page().to_owned();
            if !self.pages.contains_key(&key) {
                self.reload_page(&key);
            }
        }
    }

    pub fn go_forward(&mut self) {
        if let Some(key) = self.forward_stack.pop() {
            if !self.pages.contains_key(&key) {
                self.reload_page(&key);
            }
            self.back_stack.push(key);
            self.reset_page_view();
        }
    }

    /// The names one after the other. Each opens its own artist.
    pub fn artist_links(
        &mut self,
        ui: &mut Ui,
        id: Id,
        at: Pos2,
        width: f32,
        artists: &[Named],
        font: egui::FontId,
        color: Color32,
    ) {
        const SMALLEST_NAME: f32 = 24.0;
        let end = at.x + width;
        let mut x = at.x;
        for (i, artist) in artists.iter().enumerate() {
            let left = end - x;
            if i > 0 && left < SMALLEST_NAME {
                break;
            }
            if i > 0 {
                let (at, font) = (pos2(x, at.y), font.clone());
                x = text_line(ui, at, Align2::LEFT_TOP, left, ", ", font, color).right();
            }
            let (id, at) = (id.with(("artist", i)), pos2(x, at.y));
            let width = (end - x).max(8.0);
            let link = text_link(ui, id, at, width, &artist.name, font.clone(), color);
            x = link.rect.right();
            if link.clicked() {
                self.open_page(&artist.uri);
            }
        }
    }

    fn reset_page_view(&mut self) {
        self.goes_to_playing_song = false;
        self.filter.clear();
        self.sort = None;
        self.selection = Default::default();
    }
}
