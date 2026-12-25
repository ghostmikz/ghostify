//! Home, search, the library, playlists, albums, artists and settings.
use super::*;
use crate::platform::{COMMAND_KEY, TRAY_PLACE};

const ROW_HEIGHT: f32 = 54.0;
const PAGE_PADDING: f32 = 30.0;
/// How many songs a search shows above the artists and albums.
const BEST_RESULTS: usize = 8;
/// More results load when the end of the page is this close to the window.
const LOAD_AHEAD: f32 = 600.0;
const HEADER_COVER_SIZE: f32 = 208.0;
const SMALL_HEADER_COVER_SIZE: f32 = 120.0;
const HEADER_BUTTON_HEIGHT: f32 = 42.0;
const HEADER_GAP: f32 = 10.0;
const TOGGLE_WIDTH: f32 = 38.0;
/// Of a setting with three or four choices, or a slider.
const CHOICE_WIDTH: f32 = 280.0;
const SETTING_BUTTON_WIDTH: f32 = 110.0;
pub const HEADER_RADIUS: f32 = 16.0;
pub const TILE_RADIUS: f32 = 14.0;
const TILE_GAP: f32 = 18.0;

enum RecentAction {
    Search,
    Forget,
}

/// One of the big cards at the top of Home.
struct Pick<'a> {
    small: &'a str,
    big: &'a str,
    about: &'a str,
    uri: &'a str,
    art: &'a str,
}

/// From 0, the smallest header, to 1, the full one.
fn header_growth(page_width: f32) -> f32 {
    egui::remap_clamp(page_width, 400.0..=COMFORTABLE_PAGE_WIDTH, 0.0..=1.0)
}
fn header_cover_rect(page_corner: Pos2, page_width: f32) -> Rect {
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

/// Where the parts of a song's row begin. The time ends at its place instead.
struct SongColumns {
    names: f32,
    album: f32,
    time: f32,
    album_shown: f32,
}
/// Where the cards of a page go.
struct CardGrid {
    /// A fraction between two layouts.
    columns: f32,
    /// From one card to the next.
    step: Vec2,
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
impl CardGrid {
    fn place(&self, card: usize) -> Vec2 {
        let place = |columns: f32| {
            let columns = columns as usize;
            vec2((card % columns) as f32, (card / columns) as f32) * self.step
        };
        let (fewer, more) = (place(self.columns.floor()), place(self.columns.ceil()));
        fewer + (more - fewer) * self.columns.fract()
    }
    fn rows(&self, cards: usize) -> f32 {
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
    /// The color of the cover, fading out below the top of the page.
    fn paint_page_tint(&mut self, ui: &Ui, key: &str, area: Rect) {
        if let Some(cover) = self
            .pages
            .get(key)
            .map(|p| p.card.art.large.clone())
            .and_then(|u| self.covers.get(&u))
        {
            let mut mesh = egui::Mesh::default();
            let top = Rect::from_min_size(area.min, vec2(area.width(), 380.0));
            let (a, b) = (
                mix_colors(bg(), cover.tint, if is_light() { 0.4 } else { 0.72 }),
                bg(),
            );
            mesh.colored_vertex(top.left_top(), a);
            mesh.colored_vertex(top.right_top(), a);
            mesh.colored_vertex(top.left_bottom(), b);
            mesh.colored_vertex(top.right_bottom(), b);
            mesh.add_triangle(0, 1, 2);
            mesh.add_triangle(1, 2, 3);
            ui.painter()
                .with_clip_rect(area.shrink2(vec2(1.0, 1.0)).intersect(ui.clip_rect()))
                .add(mesh);
        }
    }

    /// Called when a result is clicked or Enter is pressed, so half-typed words aren't kept.
    pub fn remember_search(&mut self) {
        const MAX_RECENT_SEARCHES: usize = 8;
        let words = self.query.trim().to_owned();
        if words.is_empty() || parse_link(&words).is_some() {
            return;
        }
        let recent = &mut self.settings.recent_searches;
        if recent.first() == Some(&words) {
            return;
        }
        recent.retain(|old| old.to_lowercase() != words.to_lowercase());
        recent.insert(0, words);
        recent.truncate(MAX_RECENT_SEARCHES);
        self.save_settings();
    }
    fn recent_searches_menu(&mut self, field: &egui::Response, has_focus: bool) {
        let can_open = self.query.is_empty() && !self.settings.recent_searches.is_empty();
        if !can_open {
            self.recents_open = false;
            return;
        }
        self.recents_open |= has_focus;
        let mut picked = None;
        let mut forgotten = None;
        let mut is_cleared = false;
        let menu = egui::Popup::from_response(field)
            .id(Id::unique("recent-searches"))
            .open(self.recents_open)
            .close_behavior(egui::PopupCloseBehavior::IgnoreClicks)
            .width(field.rect.width())
            .gap(6.0)
            .show(|ui| {
                let title = allocate_space(ui, 26.0);
                text_line(
                    ui,
                    title.left_center() + vec2(8.0, 0.0),
                    Align2::LEFT_CENTER,
                    200.0,
                    "Recent searches",
                    medium(12.5),
                    dim(),
                );
                for (i, words) in self.settings.recent_searches.clone().iter().enumerate() {
                    let rect = allocate_space(ui, 34.0);
                    match self.recent_search_row(ui, rect, i, words) {
                        Some(RecentAction::Search) => picked = Some(words.clone()),
                        Some(RecentAction::Forget) => forgotten = Some(i),
                        None => {}
                    }
                }
                is_cleared = ui.button("Clear all").clicked();
            });
        // Pressing the mouse takes the focus from the box before the click arrives here.
        let is_over = menu.is_some_and(|m| m.response.contains_pointer());
        if !has_focus && !is_over {
            self.recents_open = false;
        }
        if let Some(words) = picked {
            self.recents_open = false;
            self.query = words;
            self.remember_search();
            self.query_changed_at = None;
            self.open_page("search");
            self.reload_page(&format!("search:{}", self.query));
        } else if is_cleared {
            self.settings.recent_searches.clear();
            self.save_settings();
        } else if let Some(i) = forgotten {
            self.settings.recent_searches.remove(i);
            self.save_settings();
        }
    }
    fn recent_search_row(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        i: usize,
        words: &str,
    ) -> Option<RecentAction> {
        let response = ui
            .interact(rect, ui.scope_id().with(("recent", i)), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, words));
        if response.contains_pointer() {
            ui.painter().rect_filled(rect, 8.0, overlay(0.08));
        }
        let y = rect.center().y;
        self.icons.paint(
            ui.painter(),
            Icon::Clock,
            pos2(rect.left() + 18.0, y),
            14.0,
            dim(),
        );
        text_line(
            ui,
            pos2(rect.left() + 36.0, y),
            Align2::LEFT_CENTER,
            rect.width() - 76.0,
            words,
            regular(13.5),
            fg(),
        );
        let at = pos2(rect.right() - 17.0, y);
        let forget = self.icon_button(ui, ("forget", i), Icon::Close, at, 11.0, dim(), "Remove");
        if forget.clicked() {
            Some(RecentAction::Forget)
        } else if response.clicked() {
            Some(RecentAction::Search)
        } else {
            None
        }
    }
    fn top_bar(&mut self, ui: &mut Ui, area: Rect) {
        let y = area.top() + 26.0;
        let x = area.left() + PAGE_PADDING;
        self.history_buttons(ui, pos2(x, y));
        let rect = Rect::from_center_size(
            pos2(0.0, y),
            vec2(
                (area.width() - PAGE_PADDING - 210.0).clamp(120.0, 420.0),
                36.0,
            ),
        );
        let rect = rect.translate(vec2(x + 66.0 - rect.left(), 0.0));
        ui.painter().rect_filled(rect, 18.0, overlay(0.11));
        self.icons.paint(
            ui.painter(),
            Icon::Search,
            pos2(rect.left() + 20.0, y),
            16.0,
            dim(),
        );
        let mut query = std::mem::take(&mut self.query);
        let edit = egui::TextEdit::singleline(&mut query)
            .id(Id::unique("search"))
            .hint_text(egui::RichText::new("Search").color(dim()))
            .font(regular(13.5))
            .frame(egui::Frame::NONE)
            .align(egui::Align2::LEFT_CENTER);
        let response = ui.place(
            Rect::from_min_max(rect.min + vec2(38.0, 0.0), rect.max - vec2(34.0, 0.0)),
            edit,
        );
        self.query = query;
        if std::mem::take(&mut self.focus_search) {
            response.request_focus();
        }
        if response.has_focus() {
            ui.painter().rect_stroke(
                rect,
                18.0,
                Stroke::new(1.0, overlay(0.25)),
                StrokeKind::Inside,
            );
        }
        if response.changed() {
            self.query_changed_at = Some(Instant::now());
            // A song has no page of its own, so its link stays in the box like a search.
            if let Some(key) = parse_link(&self.query).filter(|key| uri_kind(key) != "track") {
                self.query.clear();
                response.surrender_focus();
                self.open_page(&key);
            }
        }
        let entered = response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        if entered {
            self.remember_search();
        }
        let has_focus = response.has_focus() || self.demo_hover;
        let field = ui.interact(rect, Id::unique("search-field"), Sense::hover());
        self.recent_searches_menu(&field, has_focus);
        if (response.changed() || entered)
            && !self.query.trim().is_empty()
            && self.page() != "search"
        {
            self.open_page("search");
        }
        if !self.query.is_empty()
            && self
                .icon_button(
                    ui,
                    "clear",
                    Icon::Close,
                    pos2(rect.right() - 17.0, y),
                    12.0,
                    dim(),
                    "Clear",
                )
                .clicked()
        {
            self.query.clear();
            self.focus_search = true;
        }
        self.search_when_typed(ui, entered);
    }
    fn history_buttons(&mut self, ui: &mut Ui, at: Pos2) {
        let ink = |on: bool| if on { fg() } else { faint() };
        if self
            .icon_button(
                ui,
                "back",
                Icon::Back,
                at + vec2(6.0, 0.0),
                16.0,
                ink(self.back_stack.len() > 1),
                "Back",
            )
            .clicked()
        {
            self.go_back();
        }
        if self
            .icon_button(
                ui,
                "forward",
                Icon::Right,
                at + vec2(38.0, 0.0),
                16.0,
                ink(!self.forward_stack.is_empty()),
                "Forward",
            )
            .clicked()
        {
            self.go_forward();
        }
    }
    /// Waits for a pause in typing, to avoid a request per letter.
    fn search_when_typed(&mut self, ui: &Ui, entered: bool) {
        if let Some(at) = self.query_changed_at {
            let left = Duration::from_millis(320).saturating_sub(at.elapsed());
            if left.is_zero() || entered {
                self.query_changed_at = None;
                let key = format!("search:{}", self.query.trim());
                if key.len() > 7 && !self.pages.contains_key(&key) {
                    self.reload_page(&key);
                }
            } else {
                ui.ctx().request_repaint_after(left);
            }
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
    fn content(&mut self, ui: &mut Ui, key: &str) {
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
    fn take_off_page(&mut self, key: &str, page: &mut Content, rows: &[usize]) {
        if key != "liked" && !page.done {
            // Another copy of the song could be further down, where it isn't known yet.
            return self.toast("Wait until the whole playlist has loaded");
        }
        let (songs, rest): (Vec<PlacedSong>, Vec<PlacedSong>) = std::mem::take(&mut page.tracks)
            .into_iter()
            .enumerate()
            .partition(|(i, _)| rows.contains(i));
        let removed: HashSet<&str> = songs.iter().map(|(_, song)| song.uri.as_str()).collect();
        let copies_left = rest
            .iter()
            .filter(|(_, song)| removed.contains(song.uri.as_str()))
            .cloned()
            .collect();
        page.tracks = rest.into_iter().map(|(_, song)| song).collect();
        page.card.count = page.card.count.saturating_sub(songs.len() as u32);
        self.row_order = None;
        self.send_removal(key, songs, copies_left);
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
            for (name, cards) in &page.shelves {
                self.shelf(ui, name, cards, false);
            }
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
    fn page_songs(&mut self, ui: &mut Ui, key: &str, page: &Content) {
        let list = matches!(uri_kind(key), "playlist" | "album") || key == "liked";
        let (heading, most) = match key {
            "home" => ("On Repeat", 10),
            k if uri_kind(k) == "artist" => ("Popular", 10),
            _ => ("", usize::MAX),
        };
        if !heading.is_empty() {
            section_title(ui, heading);
        }
        if list {
            self.column_headers(ui, key);
        }
        let words: Vec<String> = self
            .filter
            .to_lowercase()
            .split_whitespace()
            .map(str::to_owned)
            .collect();
        // Reordering needs the full, unsorted list.
        self.can_reorder = list
            && words.is_empty()
            && self.sort.is_none()
            && page.done
            && !self.reorder_pending
            && page.tracks.len() == page.card.count as usize
            && self
                .playlists
                .iter()
                .any(|p| p.uri == key && self.is_own_playlist(p));
        if list && (!words.is_empty() || self.sort.is_some()) {
            let order = self
                .row_order
                .take()
                .filter(|o| o.key == key && o.filter == self.filter && o.sort == self.sort)
                .unwrap_or_else(|| RowOrder {
                    key: key.to_owned(),
                    filter: self.filter.clone(),
                    sort: self.sort,
                    rows: matching_rows(&page.tracks, &words, self.sort),
                });
            self.track_rows(ui, key, &page.tracks, &order.rows);
            self.row_order = Some(order);
        } else {
            self.row_order = None;
            self.track_rows(
                ui,
                key,
                &page.tracks,
                &(0..page.tracks.len().min(most)).collect::<Vec<_>>(),
            );
        }
        if !page.done {
            let rect = allocate_space(ui, 50.0);
            text_line(
                ui,
                rect.center(),
                Align2::CENTER_CENTER,
                300.0,
                "Loading more",
                regular(13.0),
                dim(),
            );
        }
    }
    /// The best songs, then everything else, then the remaining songs for as long as the user scrolls.
    fn search_results(&mut self, ui: &mut Ui, key: &str, page: &Content) {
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

    fn header(&mut self, ui: &mut Ui, key: &str, page: &Content) {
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
            if uri_kind(key) == "album"
                && let Some(artist) = page.tracks.first().and_then(|t| t.artists.first())
            {
                if text_link(
                    ui,
                    Id::unique("album-artist"),
                    pos2(x, album_artist_y),
                    width,
                    &page.card.subtitle,
                    subtitle_font,
                    overlay(0.75),
                )
                .clicked()
                {
                    self.open_page(&artist.uri.clone());
                }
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

    fn top_picks(&mut self, ui: &mut Ui, page: &Content) {
        section_title(ui, "Top Picks for You");
        let picks = find_picks(page);
        let page_width = ui.available_width();
        let fitting = match page_width {
            ..540.0 => 2,
            ..=1020.0 => 3,
            _ => 4,
        };
        let columns = ui.ctx().animate_value_with_time(
            Id::unique("pick-columns"),
            fitting.min(picks.len()) as f32,
            REFLOW_TIME,
        );
        let gap = 18.0;
        let width = (page_width - PAGE_PADDING * 2.0 + gap) / columns - gap;
        let height = (width * 0.92).clamp(200.0, 300.0);
        let row_rect = allocate_space(ui, height + 10.0);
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
                    row_rect.min + vec2(PAGE_PADDING + i as f32 * (width + gap), 0.0),
                    vec2(width, height),
                );
                self.top_pick(ui, i, rect, pick, shade);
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
            let ratio = rect.width() / rect.height();
            let (u, v) = if ratio < 1.0 {
                (ratio / 2.0, 0.5)
            } else {
                (0.5, 0.5 / ratio)
            };
            ui.painter().add(
                egui::epaint::RectShape::filled(rect, 20.0, fg()).with_texture(
                    cover.texture.id(),
                    Rect::from_min_max(pos2(0.5 - u, 0.5 - v), pos2(0.5 + u, 0.5 + v)),
                ),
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

    fn shelf(&mut self, ui: &mut Ui, name: &str, cards: &[Card], all: bool) {
        let head = section_title(ui, name);
        let wide = head.width() - PAGE_PADDING * 2.0;
        let columns = ((wide + TILE_GAP) / 186.0).floor().max(2.0) as usize;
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
                self.card_tile(ui, id.with(&card.uri), rect, card);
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

    fn song_columns(ctx: &egui::Context, left: f32, right: f32, album: bool) -> SongColumns {
        let names = left + 42.0 + if album { 0.0 } else { 54.0 };
        let time = right - 40.0;
        let names_end = time - 50.0;
        let album_shown = if album {
            0.0
        } else {
            let has_room = right - left >= 620.0;
            ctx.animate_bool_with_time(Id::unique("album-column"), has_room, REFLOW_TIME)
        };
        SongColumns {
            names,
            album: egui::lerp(names_end..=egui::lerp(names..=names_end, 0.55), album_shown),
            time,
            album_shown,
        }
    }
    fn column_headers(&mut self, ui: &mut Ui, key: &str) {
        let rect = allocate_space(ui, 32.0);
        let (left, right) = (
            rect.left() + PAGE_PADDING - 8.0,
            rect.right() - PAGE_PADDING + 8.0,
        );
        let album = uri_kind(key) == "album";
        let columns = Self::song_columns(ui.ctx(), left, right, album);
        let (names, time) = (columns.names, columns.time);
        let y = rect.center().y - 2.0;
        text_line(
            ui,
            pos2(left + 20.0, y),
            Align2::CENTER_CENTER,
            30.0,
            "#",
            medium(12.5),
            dim(),
        );
        let title = if album { names } else { names - 54.0 };
        self.column_header(ui, title, y, false, "Title", Sort::Title);
        self.column_header(ui, title + 62.0, y, false, "Artist", Sort::Artist);
        if columns.album_shown > 0.0 {
            ui.scope(|ui| {
                ui.multiply_opacity(columns.album_shown);
                self.column_header(ui, columns.album, y, false, "Album", Sort::Album);
            });
        }
        self.column_header(ui, time, y, true, "Time", Sort::Time);
        ui.painter().hline(
            left..=right,
            rect.bottom() - 3.0,
            Stroke::new(1.0, overlay(0.1)),
        );
    }
    /// Clicking cycles through ascending, descending and unsorted.
    fn column_header(&mut self, ui: &mut Ui, x: f32, y: f32, end: bool, name: &str, by: Sort) {
        let now = self.sort.filter(|(s, _)| *s == by).map(|(_, up)| up);
        let text = match now {
            Some(true) => format!("{name} ↑"),
            Some(false) => format!("{name} ↓"),
            None => name.to_owned(),
        };
        let font = if now.is_some() {
            semibold(12.5)
        } else {
            medium(12.5)
        };
        let width = ui
            .painter()
            .layout_no_wrap(text.clone(), font.clone(), dim())
            .size()
            .x;
        let at = pos2(if end { x - width } else { x }, y - 8.0);
        if text_link(
            ui,
            Id::unique(("column", name)),
            at,
            width + 4.0,
            &text,
            font,
            if now.is_some() { fg() } else { dim() },
        )
        .on_hover_text("Sort")
        .clicked()
        {
            self.sort = match now {
                None => Some((by, true)),
                Some(true) => Some((by, false)),
                Some(false) => None,
            };
            self.selection = Default::default();
        }
    }
    /// `order` maps each row to an index in `tracks`.
    pub fn track_rows(&mut self, ui: &mut Ui, key: &str, tracks: &[Track], order: &[usize]) {
        self.handle_row_keys(ui, key, tracks, order);
        let row_rect = self.draw_rows(ui, key, tracks, order, 0..order.len());
        self.show_reorder_slot(ui, key, row_rect, order.len());
    }
    fn handle_row_keys(&mut self, ui: &Ui, key: &str, tracks: &[Track], order: &[usize]) {
        if self.selection.0 == key
            && self.dialog.is_none()
            && !self.player_open
            && !ui.ctx().text_edit_focused()
        {
            let (all, enter, gone) = ui.input(|i| {
                (
                    i.modifiers.command && i.key_pressed(Key::A),
                    i.key_pressed(Key::Enter),
                    i.key_pressed(Key::Delete),
                )
            });
            // Enter presses the button that has the focus.
            let enter = enter && ui.memory(|m| m.focused().is_none());
            if all {
                self.selection.1 = order.iter().copied().collect();
            }
            if enter && let Some(row) = order.iter().position(|i| self.selection.1.contains(i)) {
                self.play_row(key, tracks, order, row);
            }
            if gone && self.can_remove(key) && !self.selection.1.is_empty() {
                let rows = self.selection.1.iter().copied().collect();
                self.remove_rows(key, rows);
            }
        }
    }
    /// Draws some of the rows in `order`, skipping those outside the window.
    fn draw_rows(
        &mut self,
        ui: &mut Ui,
        key: &str,
        tracks: &[Track],
        order: &[usize],
        rows: Range<usize>,
    ) -> Rect {
        let row_rect = allocate_space(ui, rows.len() as f32 * ROW_HEIGHT + 8.0);
        let clip = ui.clip_rect();
        let first = ((clip.top() - row_rect.top()) / ROW_HEIGHT).max(0.0) as usize;
        let last =
            (((clip.bottom() - row_rect.top()) / ROW_HEIGHT).max(0.0) as usize + 1).min(rows.len());
        for row in first..last {
            let rect = Rect::from_min_size(
                pos2(
                    row_rect.left() + PAGE_PADDING - 8.0,
                    row_rect.top() + row as f32 * ROW_HEIGHT,
                ),
                vec2(row_rect.width() - PAGE_PADDING * 2.0 + 16.0, ROW_HEIGHT),
            );
            self.track_row(ui, key, tracks, order, rows.start + row, rect);
        }
        row_rect
    }
    fn show_reorder_slot(&mut self, ui: &mut Ui, key: &str, row_rect: Rect, row_count: usize) {
        let clip = ui.clip_rect();
        if self.can_reorder
            && self.dragged.as_ref().is_some_and(|h| h.key == key)
            && let Some(hand) = self.drag_pointer(ui.ctx())
            && clip.x_range().contains(hand.x)
            && hand.y < clip.bottom()
        {
            scroll_near_edge(ui, clip, hand);
            let slot =
                (((hand.y - row_rect.top()) / ROW_HEIGHT).round().max(0.0) as usize).min(row_count);
            self.drop_target = Some(DropTarget::Place(slot));
            let y = row_rect.top() + slot as f32 * ROW_HEIGHT;
            let (left, right) = (
                row_rect.left() + PAGE_PADDING - 4.0,
                row_rect.right() - PAGE_PADDING + 4.0,
            );
            ui.painter()
                .hline(left + 3.0..=right, y, Stroke::new(2.0, ACCENT));
            ui.painter()
                .circle_stroke(pos2(left, y), 3.0, Stroke::new(2.0, ACCENT));
        }
    }
    fn play_row(&mut self, key: &str, tracks: &[Track], order: &[usize], row: usize) {
        if self.sort.is_some() || key.starts_with("replay:") {
            self.play_tracks(order[row..].iter().map(|i| tracks[*i].clone()).collect());
        } else {
            self.play_from(key, tracks, order[row]);
        }
    }
    fn can_remove(&self, key: &str) -> bool {
        key == "liked"
            || self
                .playlists
                .iter()
                .any(|p| p.uri == key && self.is_own_playlist(p))
    }
    fn remove_rows(&mut self, key: &str, rows: Vec<usize>) {
        // The page is taken out of the map while drawn, so remove the songs afterwards.
        self.removed_rows = Some((key.to_owned(), rows));
        self.selection = Default::default();
    }
    fn send_removal(&mut self, key: &str, songs: Vec<PlacedSong>, copies_left: Vec<PlacedSong>) {
        if key == "liked" {
            let uris: Vec<String> = songs.iter().map(|(_, song)| song.uri.clone()).collect();
            self.liked.extend(uris.iter().map(|u| (u.clone(), false)));
            self.send(Ask::Like(uris, false));
            self.offer_undo(key.to_owned(), songs);
        } else {
            // The core offers the undo once Spotify has removed them.
            self.send(Ask::RemoveFromPlaylist {
                playlist: key.to_owned(),
                songs,
                copies_left,
            });
        }
    }
    fn track_row(
        &mut self,
        ui: &mut Ui,
        key: &str,
        tracks: &[Track],
        order: &[usize],
        row: usize,
        rect: Rect,
    ) {
        let at = order[row];
        let track = &tracks[at];
        let id = Id::unique(("row", key, at));
        let response = ui.interact(rect, id, Sense::click_and_drag());
        response.widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::Role::Button,
                true,
                format!("{}, {}", track.name, track.artist_names()),
            )
        });
        if response.drag_started_by(egui::PointerButton::Primary) {
            self.start_dragging(key, tracks, order, row);
        }
        let over = response.contains_pointer() && self.dragged.is_none();
        let picked = self.selection.0 == key && self.selection.1.contains(&at);
        if over || picked {
            ui.painter()
                .rect_filled(rect, 11.0, overlay(if picked { 0.15 } else { 0.07 }));
        }
        let current = self
            .playback
            .track
            .as_ref()
            .is_some_and(|t| t.uri == track.uri);
        let y = rect.center().y;
        let album = uri_kind(key) == "album";
        let columns = Self::song_columns(ui.ctx(), rect.left(), rect.right(), album);
        let (names, time) = (columns.names, columns.time);
        let shown_number = 1 + if key.starts_with("replay:") { row } else { at };
        let number = pos2(rect.left() + 20.0, y);
        let started = self.row_number(ui, id, number, shown_number, over, current);
        if !album {
            self.cover(
                ui,
                Rect::from_center_size(pos2(names - 33.0, y), Vec2::splat(42.0)),
                &track.art.small,
                9.0,
            );
        }
        self.row_names(ui, id, track, pos2(names, y), columns.album - 16.0, current);
        if columns.album_shown > 0.0
            && text_link(
                ui,
                id.with("album"),
                pos2(columns.album, y - 8.0),
                time - 66.0 - columns.album,
                &track.album.name,
                regular(13.5),
                fade(dim(), columns.album_shown),
            )
            .clicked()
        {
            self.open_page(&track.album.uri);
        }
        text_line(
            ui,
            pos2(time, y),
            Align2::RIGHT_CENTER,
            60.0,
            &format_time(track.duration_ms),
            regular(12.5),
            dim(),
        );
        if self.liked.get(&track.uri) == Some(&true) && key != "liked" {
            self.icons.paint(
                ui.painter(),
                Icon::StarFilled,
                pos2(time - 50.0, y),
                12.0,
                dim(),
            );
        }
        if over || egui::Popup::is_id_open(ui.ctx(), id.with("menu")) {
            let more = self.icon_button(
                ui,
                id.with("more"),
                Icon::More,
                pos2(rect.right() - 18.0, y),
                16.0,
                dim(),
                "More",
            );
            if more.clicked() && !picked {
                self.select_row(key, order, row, false, false);
            }
            egui::Popup::menu(&more)
                .id(id.with("menu"))
                .show(|ui| self.row_menu(ui, key, tracks, order, at));
        }
        if response.clicked() {
            let (ctrl, shift) = ui.input(|i| (i.modifiers.command, i.modifiers.shift));
            self.select_row(key, order, row, ctrl, shift);
        }
        if response.secondary_clicked() && !picked {
            self.select_row(key, order, row, false, false);
        }
        response.context_menu(|ui| self.row_menu(ui, key, tracks, order, at));
        let entered = response.has_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        if response.double_clicked() || started || entered {
            self.play_row(key, tracks, order, row);
        }
    }
    fn start_dragging(&mut self, key: &str, tracks: &[Track], order: &[usize], row: usize) {
        let at = order[row];
        if !(self.selection.0 == key && self.selection.1.contains(&at)) {
            self.select_row(key, order, row, false, false);
        }
        let at: Vec<usize> = order
            .iter()
            .copied()
            .filter(|i| self.selection.1.contains(i))
            .collect();
        self.dragged = Some(DraggedTracks {
            key: key.to_owned(),
            tracks: at.iter().map(|i| tracks[*i].clone()).collect(),
            at,
            still: None,
        });
    }
    /// The song's number, or the play button under the pointer. Returns whether to start the song.
    fn row_number(
        &mut self,
        ui: &mut Ui,
        id: Id,
        center: Pos2,
        number: usize,
        over: bool,
        current: bool,
    ) -> bool {
        if over {
            let icon = if current && self.playback.playing {
                Icon::Pause
            } else {
                Icon::Play
            };
            if self
                .icon_button(ui, id.with("play"), icon, center, 16.0, fg(), "Play")
                .clicked()
            {
                if !current {
                    return true;
                }
                self.play_pause();
            }
        } else if current {
            self.playing_bars(ui, center);
        } else {
            text_line(
                ui,
                center,
                Align2::CENTER_CENTER,
                34.0,
                &number.to_string(),
                medium(13.0),
                dim(),
            );
        }
        false
    }
    /// The title and the artists, from `at` to `end`.
    fn row_names(&mut self, ui: &mut Ui, id: Id, track: &Track, at: Pos2, end: f32, current: bool) {
        let Pos2 { x: names, y } = at;
        text_line(
            ui,
            pos2(names, y - 9.5),
            Align2::LEFT_CENTER,
            end - names,
            &track.name,
            medium(14.5),
            if current { ACCENT } else { fg() },
        );
        let mut x = names;
        for (i, artist) in track.artists.iter().take(4).enumerate() {
            if end - x < 24.0 {
                break;
            }
            if i > 0 {
                x = text_line(
                    ui,
                    pos2(x, y + 1.0),
                    Align2::LEFT_TOP,
                    end - x,
                    ", ",
                    regular(12.5),
                    dim(),
                )
                .right();
            }
            let shown = text_link(
                ui,
                id.with(("artist", i)),
                pos2(x, y + 1.0),
                (end - x).max(8.0),
                &artist.name,
                regular(12.5),
                dim(),
            );
            x = shown.rect.right();
            if shown.clicked() {
                self.open_page(&artist.uri);
            }
        }
    }
    fn playing_bars(&mut self, ui: &Ui, center: Pos2) {
        const LOOP: f64 = 2.4;
        let going = ui.ctx().animate_bool_with_time(
            Id::unique("playing-bars"),
            self.playback.playing,
            0.25,
        );
        let turn = (ui.input(|i| i.time) % LOOP / LOOP) as f32 * std::f32::consts::TAU;
        for (i, most) in [0.5, 0.75, 0.95, 0.7, 0.5].into_iter().enumerate() {
            let up = most * (0.62 + 0.38 * (turn + i as f32 * 1.7).sin());
            let tall = egui::lerp(2.2..=16.0, up * going);
            ui.painter().rect_filled(
                Rect::from_center_size(
                    pos2(center.x + (i as f32 - 2.0) * 3.9, center.y),
                    vec2(2.2, tall),
                ),
                1.1,
                ACCENT,
            );
        }
        if self.playback.playing {
            self.request_next_frame(ui.ctx(), FrameRate::Quarter);
        }
    }
    fn select_row(&mut self, key: &str, order: &[usize], row: usize, ctrl: bool, shift: bool) {
        if self.selection.0 != key {
            self.selection = (key.to_owned(), Default::default());
        }
        let at = order[row];
        let chosen = &mut self.selection.1;
        if shift && !chosen.is_empty() {
            let from = order
                .iter()
                .position(|i| *i == self.selection_anchor)
                .unwrap_or(row);
            if !ctrl {
                chosen.clear();
            }
            chosen.extend(&order[from.min(row)..=from.max(row)]);
            return;
        }
        if ctrl {
            if !chosen.remove(&at) {
                chosen.insert(at);
            }
        } else {
            *chosen = [at].into();
        }
        self.selection_anchor = at;
    }
    /// Acts on the whole selection, in display order, when song `at` is part of it.
    fn row_menu(&mut self, ui: &mut Ui, key: &str, tracks: &[Track], order: &[usize], at: usize) {
        let rows = if self.selection.0 == key && self.selection.1.contains(&at) {
            let is_selected = |i: &usize| self.selection.1.contains(i);
            order.iter().copied().filter(is_selected).collect()
        } else {
            vec![at]
        };
        let some: Vec<Track> = rows.iter().map(|i| tracks[*i].clone()).collect();
        if self.track_menu(ui, key, &some) {
            self.remove_rows(key, rows);
        }
    }
    fn add_to_playlist_menu(&mut self, ui: &mut Ui, uris: &[String]) {
        ui.menu_button("Add to playlist", |ui| {
            ui.set_min_width(180.0);
            if ui.button("New playlist").clicked() {
                self.dialog = Some((Dialog::New(uris.to_vec()), String::new()));
                ui.close();
            }
            ui.separator();
            egui::ScrollArea::vertical()
                .max_height(320.0)
                .show(ui, |ui| {
                    for playlist in self
                        .playlists
                        .clone()
                        .iter()
                        .filter(|p| self.is_own_playlist(p))
                    {
                        if ui.button(&playlist.name).clicked() {
                            self.send(Ask::AddToPlaylist {
                                playlist: playlist.clone(),
                                uris: uris.to_vec(),
                            });
                            ui.close();
                        }
                    }
                });
        });
    }
    /// `key` is the songs' page, or empty. Returns whether to take the songs off that page.
    pub fn track_menu(&mut self, ui: &mut Ui, key: &str, tracks: &[Track]) -> bool {
        let _menu = on_cover(false);
        ui.set_min_width(200.0);
        let Some(track) = tracks.first() else {
            return false;
        };
        let uris = || tracks.iter().map(|t| t.uri.clone()).collect::<Vec<_>>();
        if tracks.len() > 1 {
            ui.label(
                egui::RichText::new(format!("{} songs", tracks.len()))
                    .font(semibold(12.5))
                    .color(dim()),
            );
            ui.add_space(3.0);
        }
        if ui.button("Play next").clicked() {
            self.enqueue(tracks.to_vec(), true);
            ui.close();
        }
        if ui.button("Add to queue").clicked() {
            self.enqueue(tracks.to_vec(), false);
            ui.close();
        }
        if tracks.len() == 1 {
            self.radio_menu_item(ui, &track.uri, &track.name);
        }
        ui.separator();
        let liked = tracks
            .iter()
            .all(|t| self.liked.get(&t.uri).copied().unwrap_or(false));
        if key != "liked"
            && ui
                .button(if liked {
                    "Remove from Liked Songs"
                } else {
                    "Add to Liked Songs"
                })
                .clicked()
        {
            self.set_liked(uris(), !liked);
            ui.close();
        }
        self.add_to_playlist_menu(ui, &uris());
        let is_removing = self.can_remove(key)
            && ui
                .button(if key == "liked" {
                    "Remove from Liked Songs"
                } else {
                    "Remove from this playlist"
                })
                .clicked();
        if is_removing {
            ui.close();
        }
        if tracks.len() == 1 {
            ui.separator();
            if !track.album.uri.is_empty() && ui.button("Go to album").clicked() {
                self.open_page(&track.album.uri);
                ui.close();
            }
            if let Some(artist) = track.artists.first()
                && ui.button("Go to artist").clicked()
            {
                self.open_page(&artist.uri);
                ui.close();
            }
        }
        if ui
            .button(if tracks.len() == 1 {
                "Copy link"
            } else {
                "Copy links"
            })
            .clicked()
        {
            ui.ctx().copy_text(
                tracks
                    .iter()
                    .map(|t| {
                        format!(
                            "https://open.spotify.com/{}/{}",
                            uri_kind(&t.uri),
                            uri_id(&t.uri)
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n"),
            );
            self.toast("Copied");
            ui.close();
        }
        if key.is_empty() {
            ui.menu_button("Sleep timer", |ui| self.sleep_menu(ui));
        }
        is_removing
    }

    fn replay_page(&mut self, ui: &mut Ui, key: &str) {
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
            self.loading_note(ui);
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
        let rect = allocate_space(ui, 232.0);
        let card = Rect::from_min_max(
            rect.min + vec2(PAGE_PADDING, 6.0),
            rect.max - vec2(PAGE_PADDING, 12.0),
        );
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

    fn login_setting(&mut self, ui: &mut Ui) {
        let rect = setting_row(
            ui,
            "Open when you log in",
            &if self.settings.tray {
                format!("Starts quietly, as an icon in the {TRAY_PLACE}.")
            } else {
                "Opens the window when your computer starts.".into()
            },
            TOGGLE_WIDTH,
        );
        if !self.toggle(
            ui,
            "login",
            pos2(rect.right() - 19.0, rect.center().y),
            self.opens_at_login,
            "Open when you log in",
        ) {
            return;
        }
        let changed = if self.opens_at_login {
            self.autostart.turn_off()
        } else {
            self.autostart.turn_on()
        };
        match changed {
            Ok(()) => self.opens_at_login ^= true,
            Err(error) => {
                log::warn!("Couldn't change the startup apps: {error}");
                self.toast("Couldn't change that.");
            }
        }
    }
    fn settings_page(&mut self, ui: &mut Ui) {
        page_title(ui, "Settings");
        let before = self.settings.clone();
        self.playback_settings(ui);
        self.player_settings(ui);
        self.window_settings(ui);
        self.connection_settings(ui);
        let rect = allocate_space(ui, 70.0);
        text_line(
            ui,
            rect.center(),
            Align2::CENTER_CENTER,
            rect.width(),
            concat!("ghostify ", env!("CARGO_PKG_VERSION")),
            regular(12.5),
            faint(),
        );
        if self.settings != before {
            self.save_settings();
        }
    }
    fn playback_settings(&mut self, ui: &mut Ui) {
        section_title(ui, "Playback");
        let qualities = [None, Some(2), Some(3), Some(4), Some(5)];
        let rect = setting_row(
            ui,
            "Sound quality",
            "Changing it restarts the player for a moment. Lossless needs a plan that includes it.",
            400.0,
        );
        let at = qualities
            .iter()
            .position(|q| *q == self.settings.quality)
            .unwrap_or(0);
        if let Some(i) = self.segmented_control(
            ui,
            "quality",
            rect,
            &["Auto", "Normal", "High", "Very high", "Lossless"],
            at,
        ) {
            self.settings.quality = qualities[i];
        }
        let rect = setting_row(
            ui,
            "Keep playing",
            "When the music runs out, go on with similar songs.",
            TOGGLE_WIDTH,
        );
        if self.toggle(
            ui,
            "keep-playing",
            pos2(rect.right() - 19.0, rect.center().y),
            self.settings.keep_playing,
            "Keep playing",
        ) {
            self.settings.keep_playing ^= true;
        }
        let rect = setting_row(
            ui,
            "Same loudness for every song",
            "Quiet and loud songs play at about the same level.",
            TOGGLE_WIDTH,
        );
        if self.toggle(
            ui,
            "normalize",
            pos2(rect.right() - 19.0, rect.center().y),
            self.settings.normalize,
            "Same loudness for every song",
        ) {
            self.settings.normalize ^= true;
        }
    }
    fn player_settings(&mut self, ui: &mut Ui) {
        section_title(ui, "Player");
        let rect = setting_row(
            ui,
            "Visualizer",
            "Moves with the music in the big player and the mini player.",
            CHOICE_WIDTH,
        );
        let at = Visualizer::ALL
            .iter()
            .position(|v| *v == self.settings.visualizer)
            .unwrap_or(0);
        if let Some(i) = self.segmented_control(
            ui,
            "visualizer",
            rect,
            &Visualizer::ALL.map(Visualizer::name),
            at,
        ) {
            self.settings.visualizer = Visualizer::ALL[i];
        }
        if self.settings.visualizer != Visualizer::Off {
            let rect = setting_row(ui, "Visualizer blur", "Makes it softer.", CHOICE_WIDTH);
            self.blur_slider(ui, rect);
        }
        let rect = setting_row(
            ui,
            "Look",
            "How the big player shows the cover.",
            CHOICE_WIDTH,
        );
        let at = Look::ALL
            .iter()
            .position(|v| *v == self.settings.look)
            .unwrap_or(0);
        if let Some(i) = self.segmented_control(ui, "look", rect, &Look::ALL.map(Look::name), at) {
            self.settings.look = Look::ALL[i];
        }
        if self.settings.look == Look::Vinyl {
            self.record_settings(ui);
        }
        self.lyrics_timing_setting(ui);
    }
    fn lyrics_timing_setting(&mut self, ui: &mut Ui) {
        let rect = setting_row(
            ui,
            "Lyrics timing",
            "If the words come too early on a Bluetooth speaker, move them later.",
            132.0,
        );
        let y = rect.center().y;
        if self
            .round_button(
                ui,
                "earlier",
                Icon::Min,
                pos2(rect.right() - 118.0, y),
                13.0,
                card_high(),
                "Earlier",
            )
            .clicked()
        {
            self.settings.lyrics_offset_ms -= 100;
        }
        text_line(
            ui,
            pos2(rect.right() - 66.0, y),
            Align2::CENTER_CENTER,
            80.0,
            &format!("{:+.1} s", self.settings.lyrics_offset_ms as f32 / 1000.0),
            medium(14.0),
            fg(),
        );
        if self
            .round_button(
                ui,
                "later",
                Icon::Plus,
                pos2(rect.right() - 14.0, y),
                13.0,
                card_high(),
                "Later",
            )
            .clicked()
        {
            self.settings.lyrics_offset_ms += 100;
        }
        self.settings.lyrics_offset_ms = self.settings.lyrics_offset_ms.clamp(-5000, 5000);
    }
    fn window_settings(&mut self, ui: &mut Ui) {
        section_title(ui, "Window");
        let rect = setting_row(
            ui,
            "Theme",
            "System follows your desktop. Players keep the cover's colours either way.",
            CHOICE_WIDTH,
        );
        let at = Theme::ALL
            .iter()
            .position(|v| *v == self.settings.theme)
            .unwrap_or(0);
        if let Some(i) = self.segmented_control(ui, "theme", rect, &Theme::ALL.map(Theme::name), at)
        {
            self.settings.theme = Theme::ALL[i];
        }
        let rect = setting_row(
            ui,
            "Keep playing when closed",
            &format!(
                "Closing the window leaves the music on, with an icon in the {TRAY_PLACE}. \
                 {COMMAND_KEY}+Q quits."
            ),
            TOGGLE_WIDTH,
        );
        if self.toggle(
            ui,
            "tray",
            pos2(rect.right() - 19.0, rect.center().y),
            self.settings.tray,
            "Keep playing when closed",
        ) {
            self.settings.tray ^= true;
        }
        self.login_setting(ui);
        let about = "Press ? to see them from any page.";
        let rect = setting_row(ui, "Keyboard shortcuts", about, SETTING_BUTTON_WIDTH);
        if self
            .pill(ui, "shortcuts", rect, None, "Show", false)
            .clicked()
        {
            self.open_shortcuts(ui.ctx());
        }
    }
    fn connection_settings(&mut self, ui: &mut Ui) {
        section_title(ui, "Connections");
        let state = match &self.status {
            Status::NeedsKey => "Needs a key.".into(),
            Status::Downloading(p) => format!("Downloading, {:.0}%.", p * 100.0),
            Status::Starting => "Starting.".into(),
            Status::Pairing(_) => "Waiting for you to connect it in Spotify.".into(),
            Status::Ready => "Connected.".into(),
            Status::Restarting => "Restarting.".into(),
            Status::Failed(why) => why.clone(),
        };
        let rect = setting_row(ui, "Spotify Soloist", &state, SETTING_BUTTON_WIDTH);
        if self
            .pill(ui, "new-key", rect, None, "Change key", false)
            .clicked()
        {
            self.setup_hidden = false;
            self.changing_key = true;
        }
        let who = self
            .account
            .as_ref()
            .map(|a| a.name.clone())
            .unwrap_or_default();
        let rect = setting_row(ui, "Spotify account", &who, SETTING_BUTTON_WIDTH);
        if self
            .pill(ui, "out", rect, None, "Sign out", false)
            .clicked()
        {
            self.settings.recent_searches.clear();
            self.save_settings();
            self.send(Ask::SignOut);
        }
    }
    fn record_settings(&mut self, ui: &mut Ui) {
        let rect = setting_row(
            ui,
            "Record colour",
            "Black, or made from the album's cover.",
            CHOICE_WIDTH,
        );
        self.wax_color_choice(ui, rect);

        let inner = ui.available_width() - PAGE_PADDING * 2.0 - 40.0;
        let rect = allocate_space(ui, record::swatches_height(inner) + 68.0);
        let card = Rect::from_min_max(
            rect.min + vec2(PAGE_PADDING, 0.0),
            rect.max - vec2(PAGE_PADDING, 6.0),
        );
        ui.painter().rect_filled(card, 16.0, row_fill());
        let title = format!("Finish: {}", self.settings.finish.name());
        text_line(
            ui,
            card.min + vec2(20.0, 24.0),
            Align2::LEFT_CENTER,
            inner,
            &title,
            medium(13.5),
            fg(),
        );
        let area = Rect::from_min_size(card.min + vec2(20.0, 44.0), vec2(inner, 0.0));
        self.finish_swatches(ui, area);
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
pub fn matching_rows(tracks: &[Track], words: &[String], sort: Option<(Sort, bool)>) -> Vec<usize> {
    let mut rows: Vec<usize> = (0..tracks.len()).collect();
    if !words.is_empty() {
        rows.retain(|&row| {
            let track = &tracks[row];
            let text = format!(
                "{} {} {}",
                track.name,
                track.artist_names(),
                track.album.name
            )
            .to_lowercase();
            words.iter().all(|word| text.contains(word))
        });
    }
    if let Some((by, ascending)) = sort {
        sort_rows(&mut rows, tracks, by, ascending);
    }
    rows
}
fn sort_rows(rows: &mut [usize], tracks: &[Track], by: Sort, up: bool) {
    let key = |i: &usize| {
        let t = &tracks[*i];
        match by {
            Sort::Title => (t.name.to_lowercase(), 0),
            Sort::Artist => (t.artist_names().to_lowercase(), 0),
            Sort::Album => (t.album.name.to_lowercase(), 0),
            Sort::Time => (String::new(), t.duration_ms),
        }
    };
    rows.sort_by_cached_key(key);
    if !up {
        rows.reverse();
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
/// The button's text and width.
fn save_button_look(key: &str, saved: bool) -> (&'static str, f32) {
    match (uri_kind(key) == "artist", saved) {
        (true, true) => ("Following", 126.0),
        (true, false) => ("Follow", 108.0),
        (_, true) => ("Saved", 104.0),
        (_, false) => ("Save", 98.0),
    }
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
/// Returns the area for the row's control, which goes below the text when there is no room beside
/// it.
fn setting_row(ui: &mut Ui, name: &str, about: &str, control: f32) -> Rect {
    const CONTROL_HEIGHT: f32 = 32.0;
    let inner = ui.available_width() - PAGE_PADDING * 2.0 - 40.0;
    let beside = inner - control - 20.0;
    let stacked = beside < 230.0;
    let text_width = if stacked {
        inner
    } else {
        beside.min((inner * 0.44).max(300.0))
    };
    let galley = ui
        .painter()
        .layout(about.to_owned(), regular(12.0), dim(), text_width);
    let text_height = 21.0 + galley.size().y;
    let stacking =
        ui.ctx()
            .animate_bool_with_time(Id::unique(("stacked", name)), stacked, REFLOW_TIME);
    let below = (CONTROL_HEIGHT + 12.0) * stacking;
    let height = (text_height + below + 24.0).max(66.0);

    let rect = allocate_space(ui, height + 6.0);
    let card = Rect::from_min_size(
        rect.min + vec2(PAGE_PADDING, 0.0),
        vec2(inner + 40.0, height),
    );
    ui.painter().rect_filled(card, 16.0, row_fill());
    let text = card.min + vec2(20.0, (height - text_height - below) / 2.0);
    text_line(
        ui,
        text + vec2(0.0, 9.0),
        Align2::LEFT_CENTER,
        text_width,
        name,
        medium(13.5),
        fg(),
    );
    ui.painter().galley(text + vec2(0.0, 21.0), galley, dim());
    let size = vec2(control.min(inner), CONTROL_HEIGHT);
    let right = pos2(card.right() - 20.0, card.center().y);
    let beside = Align2::RIGHT_CENTER.anchor_size(right, size);
    let under = Rect::from_min_size(text + vec2(0.0, text_height + 12.0), size);
    lerp_rect(beside, under, stacking)
}
