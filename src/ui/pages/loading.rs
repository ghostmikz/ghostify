//! What a page shows until it has loaded: what is known of it already, and grey shapes for the rest.
use super::*;

/// How long the shapes breathe. They stop so that a page that never loads uses no battery.
const BREATHING_SECONDS: f32 = 10.0;
const BREATH_SECONDS: f32 = 2.5;
/// Parts of the room there is, so that the lines look like names.
const NAME_WIDTHS: [f32; 7] = [0.38, 0.24, 0.46, 0.3, 0.52, 0.27, 0.41];

impl App {
    pub fn loading_page(&mut self, ui: &mut Ui, key: &str) {
        if let Some(why) = self.sign_in_delay.clone() {
            return sign_in_note(ui, &why);
        }
        let color = self.shape_color(ui.ctx());
        match key {
            "home" => {
                pick_shapes(ui, color);
                shelf_shapes(ui, color);
            }
            "library" => {
                shelf_shapes(ui, color);
                shelf_shapes(ui, color);
            }
            _ if key.starts_with("replay:") => {
                let card = top_song_card(ui);
                ui.painter().rect_filled(card, 22.0, color);
                shelf_shapes(ui, color);
            }
            _ if key.starts_with("search:") => {
                section_title(ui, "Songs");
                song_shapes(ui, color, false, BEST_RESULTS);
                shelf_shapes(ui, color);
            }
            _ => self.loading_songs(ui, key, color),
        }
    }

    /// A playlist, an album or an artist.
    fn loading_songs(&mut self, ui: &mut Ui, key: &str, color: Color32) {
        let (heading, mut most) = song_heading(key);
        if let Some(card) = self.known_card(key) {
            if card.count > 0 {
                most = most.min(card.count as usize);
            }
            self.known_header(ui, key, card);
        } else {
            header_shapes(ui, color, uri_kind(key) == "artist");
        }
        if heading.is_empty() {
            self.column_headers(ui, key);
        } else {
            section_title(ui, heading);
        }
        song_shapes(ui, color, uri_kind(key) == "album", most);
    }

    /// The header of a page without its songs.
    pub fn known_header(&mut self, ui: &mut Ui, key: &str, card: Card) {
        let page = Content {
            card,
            ..Default::default()
        };
        self.header(ui, key, &page);
    }

    /// The card of a page that hasn't loaded, from wherever it can be clicked.
    pub fn known_card(&self, key: &str) -> Option<Card> {
        if key == "liked" {
            return Some(Card::liked_songs());
        }
        let on_pages = self.pages.values().flat_map(|page| {
            let shelves = page.shelves.iter().flat_map(|(_, cards)| cards);
            shelves.chain(&page.forgotten)
        });
        let mut cards = self.playlists.iter().chain(on_pages);
        cards.find(|card| card.uri == key).cloned()
    }

    fn shape_color(&mut self, ctx: &egui::Context) -> Color32 {
        let waited = self.page_transition.1.elapsed().as_secs_f32();
        if waited > BREATHING_SECONDS {
            return overlay(0.14);
        }
        self.request_next_frame(ctx, FrameRate::Quarter);
        let breath = (waited / BREATH_SECONDS * std::f32::consts::TAU).cos();
        overlay(egui::lerp(0.08..=0.14, breath * 0.5 + 0.5))
    }

    /// Draws the nth row or card. They come in one after the other on a page that the user has
    /// waited for.
    pub fn draw_arriving(
        &mut self,
        ui: &mut Ui,
        n: usize,
        rect: Rect,
        draw: impl FnOnce(&mut Self, &mut Ui, Rect),
    ) {
        let come = self.arrival(ui.ctx(), n);
        let opacity = ui.opacity();
        ui.multiply_opacity(come);
        draw(self, ui, rect.translate(vec2(0.0, (1.0 - come) * 8.0)));
        ui.set_opacity(opacity);
    }

    /// From 0, not there yet, to 1.
    pub fn arrival(&self, ctx: &egui::Context, n: usize) -> f32 {
        let Some(at) = self.page_came_at else {
            return 1.0;
        };
        let t = (at.elapsed().as_secs_f32() - n.min(12) as f32 * 0.03) / 0.28;
        if t < 1.0 {
            ctx.request_repaint();
        }
        ease_out(t)
    }
}

fn sign_in_note(ui: &mut Ui, why: &str) {
    let rect = allocate_space(ui, 260.0);
    for (y, text) in [(-12.0, why), (12.0, "Ghostify keeps trying by itself.")] {
        text_line(
            ui,
            rect.center() + vec2(0.0, y),
            Align2::CENTER_CENTER,
            rect.width() - 80.0,
            text,
            medium(15.0),
            dim(),
        );
    }
}

/// A line in the place of a text. `at` is the middle of its left end.
fn line_shape(ui: &Ui, at: Pos2, width: f32, height: f32, color: Color32) {
    let rect = Rect::from_min_size(at - vec2(0.0, height / 2.0), vec2(width, height));
    ui.painter().rect_filled(rect, height / 2.0, color);
}

fn header_shapes(ui: &mut Ui, color: Color32, is_artist: bool) {
    let corner = ui.cursor().min;
    let art = header_cover_rect(corner, ui.available_width());
    let space = allocate_space(ui, art.height() + 40.0);
    let growth = header_growth(space.width());
    let radius = if is_artist {
        art.width() / 2.0
    } else {
        HEADER_RADIUS
    };
    ui.painter().rect_filled(art, radius, color);
    let x = art.right() + egui::lerp(20.0..=30.0, growth);
    let room = space.right() - PAGE_PADDING - x;
    for (small_y, full_y, width, height) in [
        (14.0, 50.0, 280.0, egui::lerp(18.0..=30.0, growth)),
        (38.0, 90.0, 96.0, 13.0),
        (58.0, 116.0, 170.0, 12.0),
    ] {
        let y = art.top() + egui::lerp(small_y..=full_y, growth);
        line_shape(ui, pos2(x, y), room.min(width), height, color);
    }
    let y = art.bottom() - egui::lerp(HEADER_BUTTON_HEIGHT / 2.0..=25.0, growth);
    line_shape(ui, pos2(x, y), 116.0, HEADER_BUTTON_HEIGHT, color);
}

/// As many rows as the window has room for, unless the page has fewer.
fn song_shapes(ui: &mut Ui, color: Color32, album: bool, most: usize) {
    let room = ui.ctx().content_rect().height();
    let rows = ((room / ROW_HEIGHT) as usize).min(most);
    for row in 0..rows {
        let rect = allocate_space(ui, ROW_HEIGHT).shrink2(vec2(PAGE_PADDING - 8.0, 0.0));
        let y = rect.center().y;
        let columns = song_columns(ui.ctx(), rect.left(), rect.right(), album);
        let [name, artist, title] =
            [0, 3, 5].map(|shift| NAME_WIDTHS[(row + shift) % NAME_WIDTHS.len()]);
        if !album {
            let art = Rect::from_center_size(pos2(columns.names - 33.0, y), Vec2::splat(42.0));
            ui.painter().rect_filled(art, 9.0, color);
        }
        let names = columns.album - 16.0 - columns.names;
        let at = pos2(columns.names, y);
        line_shape(ui, at - vec2(0.0, 9.0), names * name, 12.0, color);
        line_shape(ui, at + vec2(0.0, 9.0), names * artist * 0.7, 10.0, color);
        if columns.album_shown > 0.0 {
            let room = columns.time - 66.0 - columns.album;
            let color = fade(color, columns.album_shown);
            line_shape(ui, pos2(columns.album, y), room * title, 11.0, color);
        }
        line_shape(ui, pos2(columns.time - 28.0, y), 28.0, 10.0, color);
    }
}

fn pick_shapes(ui: &mut Ui, color: Color32) {
    section_title(ui, "Top Picks for You");
    let page_width = ui.available_width();
    let columns = pick_columns(page_width);
    let size = pick_size(page_width, columns as f32);
    let row = allocate_space(ui, size.y + 10.0);
    for column in 0..columns {
        let x = PAGE_PADDING + column as f32 * (size.x + PICK_GAP);
        let card = Rect::from_min_size(row.min + vec2(x, 0.0), size);
        ui.painter().rect_filled(card, 20.0, color);
    }
}

fn shelf_shapes(ui: &mut Ui, color: Color32) {
    let head = section_title(ui, "");
    let left = head.left() + PAGE_PADDING;
    line_shape(ui, pos2(left, head.bottom() - 22.0), 170.0, 17.0, color);
    let wide = head.width() - PAGE_PADDING * 2.0;
    let columns = shelf_columns(wide);
    let size = (wide + TILE_GAP) / columns as f32 - TILE_GAP;
    let row = allocate_space(ui, size + 58.0);
    for column in 0..columns {
        let corner = pos2(left + column as f32 * (size + TILE_GAP), row.top());
        let art = Rect::from_min_size(corner, Vec2::splat(size));
        ui.painter().rect_filled(art, TILE_RADIUS, color);
        let below = art.left_bottom();
        line_shape(ui, below + vec2(0.0, 17.0), size * 0.7, 12.0, color);
        line_shape(ui, below + vec2(0.0, 36.0), size * 0.48, 10.0, color);
    }
}
