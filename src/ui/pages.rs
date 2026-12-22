//! Home, search, the library, playlists, albums, artists and settings.
use super::*;

const ROW: f32 = 46.0;
const PAD: f32 = 28.0;

impl App {
    pub fn show_page(&mut self, ui: &mut Ui, area: Rect) {
        let key = self.page().to_owned();
        let key = if key == "search" && !self.query.trim().is_empty() { format!("search:{}", self.query.trim()) } else { key };
        // Pages of a cover take its colour, fading into black.
        if let Some(cover) = self.pages.get(&key).map(|p| p.card.art.large.clone()).and_then(|u| self.covers.get(&u)) {
            let mut mesh = egui::Mesh::default();
            let top = Rect::from_min_size(area.min, vec2(area.width(), 320.0));
            let (a, b) = (mix(BLACK, cover.tint, 0.5), BLACK);
            mesh.colored_vertex(top.left_top(), a); mesh.colored_vertex(top.right_top(), a);
            mesh.colored_vertex(top.left_bottom(), b); mesh.colored_vertex(top.right_bottom(), b);
            mesh.add_triangle(0, 1, 2); mesh.add_triangle(1, 2, 3);
            ui.painter().with_clip_rect(area.shrink2(vec2(1.0, 1.0))).add(mesh);
        }
        let body = Rect::from_min_max(area.min + vec2(0.0, TOP), area.max - vec2(2.0, 0.0));
        ui.scope_builder(egui::UiBuilder::new().max_rect(body).id_salt(&key), |ui| {
            ui.set_clip_rect(body);
            egui::ScrollArea::vertical().id_salt(&key).auto_shrink(false).show(ui, |ui| {
                ui.set_width(body.width());
                match key.as_str() {
                    "settings" => self.settings_page(ui),
                    "search" => { let r = space(ui, 220.0); line(ui, r.center(), Align2::CENTER_CENTER, r.width(), "Find songs, artists, albums and playlists.", regular(15.0), SECOND); }
                    _ => self.content(ui, &key),
                }
                space(ui, 28.0);
            });
        });
        self.top_bar(ui, area);
    }

    /// Back, forward and search, always in the same place.
    fn top_bar(&mut self, ui: &mut Ui, area: Rect) {
        let y = area.top() + 26.0;
        let x = area.left() + PAD;
        let ink = |on: bool| if on { TEXT } else { Color32::from_gray(70) };
        if self.icon_button(ui, "back", Icon::Back, pos2(x + 6.0, y), 16.0, ink(self.trail.len() > 1), "Back").clicked() { self.back(); }
        if self.icon_button(ui, "forward", Icon::Right, pos2(x + 38.0, y), 16.0, ink(!self.ahead.is_empty()), "Forward").clicked() { self.forward(); }
        let rect = Rect::from_center_size(pos2(0.0, y), vec2((area.width() - PAD - 210.0).clamp(120.0, 380.0), 34.0));
        let rect = rect.translate(vec2(x + 66.0 - rect.left(), 0.0));
        ui.painter().rect_filled(rect, 8.0, white(0.09));
        self.icons.paint(ui.painter(), Icon::Search, pos2(rect.left() + 18.0, y), 15.0, SECOND);
        let mut query = std::mem::take(&mut self.query);
        let edit = egui::TextEdit::singleline(&mut query).id(Id::unique("search")).hint_text(egui::RichText::new("Search").color(SECOND))
            .font(regular(13.5)).frame(egui::Frame::NONE).align(egui::Align2::LEFT_CENTER);
        let response = ui.place(Rect::from_min_max(rect.min + vec2(34.0, 0.0), rect.max - vec2(34.0, 0.0)), edit);
        self.query = query;
        if std::mem::take(&mut self.focus_search) { response.request_focus(); }
        if response.has_focus() { ui.painter().rect_stroke(rect, 8.0, Stroke::new(1.0, white(0.25)), StrokeKind::Inside); }
        if response.changed() { self.typed = Some(Instant::now()); }
        let entered = response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        if (response.changed() || entered) && !self.query.trim().is_empty() && self.page() != "search" { self.go("search"); }
        if !self.query.is_empty() && self.icon_button(ui, "clear", Icon::Close, pos2(rect.right() - 17.0, y), 12.0, SECOND, "Clear").clicked() {
            self.query.clear();
            self.focus_search = true;
        }
        // Waits for a pause in the typing, so each letter isn't a request.
        if let Some(at) = self.typed {
            let left = Duration::from_millis(320).saturating_sub(at.elapsed());
            if left.is_zero() || entered {
                self.typed = None;
                let key = format!("search:{}", self.query.trim());
                if key.len() > 7 && !self.pages.contains_key(&key) { self.refresh(&key); }
            } else { ui.ctx().request_repaint_after(left); }
        }
    }

    fn content(&mut self, ui: &mut Ui, key: &str) {
        let Some(page) = self.pages.remove(key) else {
            let r = space(ui, 260.0);
            line(ui, r.center(), Align2::CENTER_CENTER, r.width(), "Loading", medium(15.0), SECOND);
            return;
        };
        // Lent out while drawing, so the page's songs needn't be copied each frame.
        self.page_body(ui, key, &page);
        self.pages.entry(key.to_owned()).or_insert(page);
    }
    fn page_body(&mut self, ui: &mut Ui, key: &str, page: &Content) {
        let list = matches!(kind(key), "playlist" | "album") || key == "liked";
        if key == "home" { title(ui, "Listen Now"); }
        if key == "library" { title(ui, "Library"); }
        if let Some(error) = &page.error {
            let r = space(ui, 150.0);
            let known = self.playlists.iter().find(|c| c.uri == key).map(|c| c.name.clone());
            if let Some(name) = &known { line(ui, r.center_top() + vec2(0.0, 44.0), Align2::CENTER_CENTER, r.width() - 80.0, name, bold(22.0), TEXT); }
            line(ui, r.center() + vec2(0.0, 14.0), Align2::CENTER_CENTER, r.width() - 80.0, error, medium(14.5), SECOND);
            let r = space(ui, 44.0);
            if known.is_some() {
                if self.pill(ui, "play-anyway", Rect::from_center_size(r.center() - vec2(58.0, 0.0), vec2(108.0, 34.0)), Some(Icon::Play), "Play", true).clicked() { self.play_all(key, false); }
                if self.pill(ui, "shuffle-anyway", Rect::from_center_size(r.center() + vec2(58.0, 0.0), vec2(108.0, 34.0)), Some(Icon::Shuffle), "Shuffle", false).clicked() { self.play_all(key, true); }
            } else if self.pill(ui, "again", Rect::from_center_size(r.center(), vec2(110.0, 34.0)), None, "Try again", false).clicked() { self.ask(Ask::Load(key.to_owned())); }
            return;
        }
        if !page.card.name.is_empty() { self.header(ui, key, page); }
        if key == "home" && !page.tracks.is_empty() { self.top_picks(ui, page); }
        if key == "home" { for (name, cards) in &page.shelves { self.shelf(ui, name, cards, false); } }
        if !page.tracks.is_empty() {
            let (heading, most) = match key {
                "home" => ("On Repeat", 10),
                k if k.starts_with("search:") => ("Songs", 8),
                k if kind(k) == "artist" => ("Popular", 10),
                _ => ("", usize::MAX),
            };
            if !heading.is_empty() { section(ui, heading); }
            if list { self.columns(ui, key); }
            let words: Vec<String> = self.filter.to_lowercase().split_whitespace().map(str::to_owned).collect();
            if list && !words.is_empty() {
                let found: Vec<usize> = page.tracks.iter().enumerate().filter(|(_, t)| {
                    let all = format!("{} {} {}", t.name, t.artist_line(), t.album.name).to_lowercase();
                    words.iter().all(|w| all.contains(w))
                }).map(|(i, _)| i).collect();
                self.rows(ui, key, &page.tracks, found.len(), |i| found[i]);
            } else { self.rows(ui, key, &page.tracks, page.tracks.len().min(most), |i| i); }
            if !page.done { let r = space(ui, 50.0); line(ui, r.center(), Align2::CENTER_CENTER, 300.0, "Loading more", regular(13.0), SECOND); }
        }
        if key != "home" { for (name, cards) in &page.shelves { self.shelf(ui, name, cards, key == "library"); } }
        if page.done && page.tracks.is_empty() && page.shelves.is_empty() {
            let r = space(ui, 160.0);
            line(ui, r.center(), Align2::CENTER_CENTER, r.width(), "Nothing here yet.", medium(15.0), SECOND);
        }
    }

    fn header(&mut self, ui: &mut Ui, key: &str, page: &Content) {
        let r = space(ui, 200.0);
        let art = Rect::from_min_size(r.min + vec2(PAD, 10.0), Vec2::splat(168.0));
        let radius = if kind(key) == "artist" { 84.0 } else { 8.0 };
        if key == "liked" {
            ui.painter().rect_filled(art, radius, ACCENT);
            self.icons.paint(ui.painter(), Icon::StarFilled, art.center(), 76.0, TEXT);
        } else {
            ui.painter().add(egui::Shadow { offset: [0, 10], blur: 34, spread: 0, color: Color32::from_black_alpha(120) }.as_shape(art, radius as u8));
            self.cover(ui, art, &page.card.art.large, radius);
        }
        let x = art.right() + 24.0;
        let width = r.right() - x - PAD;
        let count = page.card.count.max(page.tracks.len() as u32);
        let length: u64 = page.tracks.iter().map(|t| t.duration_ms).sum::<u64>() / 60_000;
        let mut facts = vec![];
        if kind(key) == "album" && !page.card.version.is_empty() { facts.push(page.card.version.clone()); }
        if kind(key) != "artist" {
            facts.push(format!("{count} {}", if count == 1 { "song" } else { "songs" }));
            if page.done && length > 0 { facts.push(if length >= 60 { format!("{} h {} min", length / 60, length % 60) } else { format!("{length} min") }); }
        }
        let size = if page.card.name.chars().count() > 26 { 23.0 } else { 30.0 };
        line(ui, pos2(x, art.top() + 40.0), Align2::LEFT_CENTER, width, &page.card.name, heavy(size), TEXT);
        if kind(key) != "artist" {
            if kind(key) == "album" && let Some(artist) = page.tracks.first().and_then(|t| t.artists.first()) {
                if link(ui, Id::unique("album-artist"), pos2(x, art.top() + 64.0), width, &page.card.subtitle, regular(14.5), SECOND).clicked() { self.go(&artist.uri.clone()); }
            } else { line(ui, pos2(x, art.top() + 73.0), Align2::LEFT_CENTER, width, &page.card.subtitle, regular(14.5), SECOND); }
            line(ui, pos2(x, art.top() + 96.0), Align2::LEFT_CENTER, width, &facts.join("  ·  "), regular(13.0), SECOND);
        }
        let y = art.bottom() - 36.0;
        if self.pill(ui, "play", Rect::from_min_size(pos2(x, y), vec2(92.0, 34.0)), Some(Icon::Play), "Play", true).clicked() { self.play_all(key, false); }
        if self.pill(ui, "shuffle", Rect::from_min_size(pos2(x + 100.0, y), vec2(100.0, 34.0)), Some(Icon::Shuffle), "Shuffle", false).clicked() { self.play_all(key, true); }
        if kind(key) != "artist" && page.tracks.len() > 12 && width > 340.0 {
            let rect = Rect::from_min_size(pos2(x + 208.0, y), vec2((width - 208.0).min(200.0), 34.0));
            let mut filter = std::mem::take(&mut self.filter);
            ui.painter().rect_filled(rect, 8.0, white(0.08));
            self.icons.paint(ui.painter(), Icon::Search, pos2(rect.left() + 17.0, rect.center().y), 14.0, SECOND);
            ui.place(Rect::from_min_max(rect.min + vec2(32.0, 0.0), rect.max - vec2(12.0, 0.0)), egui::TextEdit::singleline(&mut filter).id(Id::unique(("filter", key)))
                .hint_text(egui::RichText::new("Find in list").color(SECOND)).font(regular(13.0)).frame(egui::Frame::NONE).align(egui::Align2::LEFT_CENTER));
            self.filter = filter;
        }
    }

    fn top_picks(&mut self, ui: &mut Ui, page: &Content) {
        section(ui, "Top Picks for You");
        let r = space(ui, 84.0);
        let mut picks = vec![("Your collection", "Liked Songs", "liked".to_owned(), page.tracks[0].art.large.clone())];
        if let Some(track) = page.tracks.iter().find(|t| t.album.uri != page.tracks[0].album.uri) {
            picks.push(("Most played this month", track.album.name.as_str(), track.album.uri.clone(), track.art.large.clone()));
        }
        if let Some(card) = page.shelves.iter().find(|(n, _)| n == "Your Artists").and_then(|(_, c)| c.first()) {
            picks.push(("An artist you love", card.name.as_str(), card.uri.clone(), card.art.large.clone()));
        }
        let gap = 14.0;
        let width = (r.width() - PAD * 2.0 - gap * (picks.len() - 1) as f32) / picks.len() as f32;
        for (i, (small, big, uri, art)) in picks.into_iter().enumerate() {
            let rect = Rect::from_min_size(r.min + vec2(PAD + i as f32 * (width + gap), 0.0), vec2(width, 72.0));
            let response = ui.interact(rect, Id::unique(("pick", i)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, big));
            let over = response.contains_pointer();
            ui.painter().rect_filled(rect, 8.0, if over { CARD_HIGH } else { CARD });
            let cover = Rect::from_min_size(rect.min, Vec2::splat(72.0));
            ui.painter().rect_filled(cover, CornerRadius { nw: 8, sw: 8, ne: 0, se: 0 }, CARD_HIGH);
            if let Some(cover_art) = self.covers.get(&art) { textured(ui, cover, CornerRadius { nw: 8, sw: 8, ne: 0, se: 0 }, cover_art.texture.id(), TEXT); }
            let left = width - 72.0 - 28.0 - if over { 36.0 } else { 0.0 };
            line(ui, pos2(cover.right() + 14.0, rect.center().y - 10.0), Align2::LEFT_CENTER, left, small, regular(12.0), SECOND);
            line(ui, pos2(cover.right() + 14.0, rect.center().y + 9.0), Align2::LEFT_CENTER, left, big, semibold(14.5), TEXT);
            let shuffle = uri == "liked";
            if over && self.round_button(ui, ("pick-play", i), if shuffle { Icon::Shuffle } else { Icon::Play }, pos2(rect.right() - 28.0, rect.center().y), 16.0, SELECTED, "Play").clicked() { self.play_all(&uri, shuffle); }
            else if response.clicked() { self.go(&uri); }
        }
    }

    fn shelf(&mut self, ui: &mut Ui, name: &str, cards: &[Card], all: bool) {
        let head = section(ui, name);
        let wide = head.width() - PAD * 2.0;
        let columns = ((wide + 18.0) / 168.0).floor().max(2.0) as usize;
        let size = (wide - 18.0 * (columns - 1) as f32) / columns as f32;
        let height = size + 54.0;
        let id = Id::unique(("shelf", self.page().to_owned(), name));
        let pages = cards.len().div_ceil(columns);
        let mut at = ui.data(|d| d.get_temp::<usize>(id)).unwrap_or(0).min(pages.saturating_sub(1));
        if !all && pages > 1 {
            let y = head.bottom() - 18.0;
            if at > 0 && self.icon_button(ui, id.with("l"), Icon::Back, pos2(head.right() - PAD - 44.0, y), 17.0, SECOND, "Back").clicked() { at -= 1; }
            if at + 1 < pages && self.icon_button(ui, id.with("r"), Icon::Right, pos2(head.right() - PAD - 10.0, y), 17.0, SECOND, "More").clicked() { at += 1; }
            ui.data_mut(|d| d.insert_temp(id, at));
        }
        let rows = if all { pages } else { 1 };
        let r = space(ui, rows as f32 * height);
        let slide = if all { 0.0 } else { ui.ctx().animate_value_with_time(id.with("slide"), at as f32, 0.22) * (wide + 18.0) };
        let clip = ui.clip_rect();
        let window = Rect::from_min_max(pos2(r.left() + PAD - 1.0, clip.top()), pos2(r.right() - PAD + 1.0, clip.bottom()));
        ui.scope(|ui| {
            ui.set_clip_rect(window.intersect(clip));
            for (i, card) in cards.iter().enumerate() {
                let (row, column) = if all { (i / columns, i % columns) } else { (0, i) };
                let min = pos2(r.left() + PAD + column as f32 * (size + 18.0) - slide, r.top() + row as f32 * height);
                let rect = Rect::from_min_size(min, vec2(size, height - 8.0));
                if !ui.is_rect_visible(rect) { continue; }
                self.tile(ui, id.with(&card.uri), rect, card);
            }
        });
    }
    fn tile(&mut self, ui: &mut Ui, id: Id, rect: Rect, card: &Card) {
        let response = ui.interact(rect, id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &card.name));
        let art = Rect::from_min_size(rect.min, Vec2::splat(rect.width()));
        let artist = kind(&card.uri) == "artist";
        let radius = if artist { art.width() / 2.0 } else { 7.0 };
        self.cover(ui, art, &card.art.medium, radius);
        let hover = ui.ctx().animate_bool_with_time(id.with("h"), response.contains_pointer(), 0.14);
        if hover > 0.0 { ui.painter().rect_filled(art, radius, Color32::from_black_alpha((90.0 * hover) as u8)); }
        let (align, x) = if artist { (Align2::CENTER_CENTER, rect.center().x) } else { (Align2::LEFT_CENTER, rect.left()) };
        line(ui, pos2(x, art.bottom() + 15.0), align, rect.width(), &card.name, medium(13.0), TEXT);
        line(ui, pos2(x, art.bottom() + 32.0), align, rect.width(), &card.subtitle, regular(12.0), SECOND);
        if response.contains_pointer() && self.round_button(ui, id.with("play"), Icon::Play, if artist { art.center() } else { art.right_bottom() - vec2(26.0, 26.0) }, 17.0, Color32::from_rgb(62, 62, 66), "Play").clicked() { self.play_all(&card.uri, false); }
        else if response.clicked() { self.go(&card.uri); }
    }

    /// Where a song row's parts go: number, cover, names, album, time.
    fn places(left: f32, right: f32, album: bool) -> (f32, f32, f32) {
        let names = left + 40.0 + if album { 0.0 } else { 46.0 };
        let time = right - 40.0;
        let second = if album || right - left < 620.0 { time - 50.0 } else { names + (time - 50.0 - names) * 0.55 };
        (names, second, time)
    }
    fn columns(&mut self, ui: &mut Ui, key: &str) {
        let r = space(ui, 32.0);
        let (left, right) = (r.left() + PAD - 8.0, r.right() - PAD + 8.0);
        let album = kind(key) == "album";
        let (names, second, time) = Self::places(left, right, album);
        let y = r.center().y - 2.0;
        line(ui, pos2(left + 20.0, y), Align2::CENTER_CENTER, 30.0, "#", regular(12.0), SECOND);
        line(ui, pos2(if album { names } else { names - 46.0 }, y), Align2::LEFT_CENTER, 200.0, "Title", regular(12.0), SECOND);
        if second < time - 51.0 { line(ui, pos2(second, y), Align2::LEFT_CENTER, 200.0, "Album", regular(12.0), SECOND); }
        line(ui, pos2(time, y), Align2::RIGHT_CENTER, 60.0, "Time", regular(12.0), SECOND);
        ui.painter().hline(left..=right, r.bottom() - 3.0, Stroke::new(1.0, white(0.1)));
    }
    pub fn rows(&mut self, ui: &mut Ui, key: &str, tracks: &[Track], count: usize, index: impl Fn(usize) -> usize) {
        let r = space(ui, count as f32 * ROW + 8.0);
        let clip = ui.clip_rect();
        let first = ((clip.top() - r.top()) / ROW).max(0.0) as usize;
        let last = (((clip.bottom() - r.top()) / ROW).max(0.0) as usize + 1).min(count);
        for i in first..last {
            let at = index(i);
            let rect = Rect::from_min_size(pos2(r.left() + PAD - 8.0, r.top() + i as f32 * ROW), vec2(r.width() - PAD * 2.0 + 16.0, ROW));
            self.row(ui, key, tracks, at, rect);
        }
    }
    fn row(&mut self, ui: &mut Ui, key: &str, tracks: &[Track], at: usize, rect: Rect) {
        let track = &tracks[at];
        let id = Id::unique(("row", key, at));
        let response = ui.interact(rect, id, Sense::click());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{}, {}", track.name, track.artist_line())));
        let over = response.contains_pointer();
        let picked = self.picked.as_ref().is_some_and(|(k, i)| k == key && *i == at);
        if over || picked { ui.painter().rect_filled(rect, 6.0, white(if picked { 0.13 } else { 0.06 })); }
        let current = self.now.track.as_ref().is_some_and(|t| t.uri == track.uri);
        let y = rect.center().y;
        let album = kind(key) == "album";
        let (names, second, time) = Self::places(rect.left(), rect.right(), album);
        let mut started = false;
        let number = pos2(rect.left() + 20.0, y);
        if over {
            let icon = if current && self.now.playing { Icon::Pause } else { Icon::Play };
            if self.icon_button(ui, id.with("play"), icon, number, 14.0, TEXT, "Play").clicked() {
                if current { self.play_pause(); } else { started = true; }
            }
        } else if current { self.icons.paint(ui.painter(), Icon::Wave, number, 16.0, ACCENT); }
        else { line(ui, number, Align2::CENTER_CENTER, 34.0, &(at + 1).to_string(), regular(12.5), SECOND); }
        if !album { self.cover(ui, Rect::from_center_size(pos2(names - 29.0, y), Vec2::splat(34.0)), &track.art.small, 4.0); }
        let end = second - 16.0;
        line(ui, pos2(names, y - 8.0), Align2::LEFT_CENTER, end - names, &track.name, regular(13.5), if current { ACCENT } else { TEXT });
        let mut x = names;
        for (i, artist) in track.artists.iter().take(4).enumerate() {
            if end - x < 24.0 { break; }
            if i > 0 { x = line(ui, pos2(x, y + 1.0), Align2::LEFT_TOP, end - x, ", ", regular(12.0), SECOND).right(); }
            let shown = link(ui, id.with(("artist", i)), pos2(x, y + 1.0), (end - x).max(8.0), &artist.name, regular(12.0), SECOND);
            x = shown.rect.right();
            if shown.clicked() { self.go(&artist.uri); }
        }
        if second < time - 51.0 && link(ui, id.with("album"), pos2(second, y - 8.0), time - 66.0 - second, &track.album.name, regular(13.0), SECOND).clicked() { self.go(&track.album.uri); }
        line(ui, pos2(time, y), Align2::RIGHT_CENTER, 60.0, &clock(track.duration_ms), regular(12.5), SECOND);
        if self.liked.get(&track.uri) == Some(&true) && key != "liked" { self.icons.paint(ui.painter(), Icon::StarFilled, pos2(time - 50.0, y), 12.0, SECOND); }
        if over || egui::Popup::is_id_open(ui.ctx(), id.with("menu")) {
            let more = self.icon_button(ui, id.with("more"), Icon::More, pos2(rect.right() - 18.0, y), 16.0, SECOND, "More");
            egui::Popup::menu(&more).id(id.with("menu")).show(|ui| self.track_menu(ui, track));
        }
        if response.clicked() || response.secondary_clicked() { self.picked = Some((key.to_owned(), at)); }
        let entered = picked && !ui.ctx().egui_wants_keyboard_input() && ui.input(|i| i.key_pressed(Key::Enter));
        response.context_menu(|ui| self.track_menu(ui, track));
        if response.double_clicked() || started || entered { self.play_from(key, tracks, at); }
    }
    pub fn track_menu(&mut self, ui: &mut Ui, track: &Track) {
        ui.set_min_width(190.0);
        if ui.button("Add to queue").clicked() {
            self.cmd(Cmd::Enqueue(track.uri.clone()));
            self.toast("Added to the queue");
            ui.close();
        }
        let liked = self.liked.get(&track.uri).copied().unwrap_or(false);
        if ui.button(if liked { "Remove from Liked Songs" } else { "Add to Liked Songs" }).clicked() { self.like(&track.uri); ui.close(); }
        ui.menu_button("Add to playlist", |ui| {
            egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                let mine = self.account.as_ref().map(|a| a.name.clone()).unwrap_or_default();
                for playlist in self.playlists.clone().iter().filter(|p| p.subtitle == mine) {
                    if ui.button(&playlist.name).clicked() {
                        self.ask(Ask::AddToPlaylist { playlist: playlist.clone(), track: track.clone() });
                        ui.close();
                    }
                }
            });
        });
        if !track.album.uri.is_empty() && ui.button("Go to album").clicked() { self.go(&track.album.uri); ui.close(); }
        if let Some(artist) = track.artists.first() && ui.button("Go to artist").clicked() { self.go(&artist.uri); ui.close(); }
        if ui.button("Copy link").clicked() {
            ui.ctx().copy_text(format!("https://open.spotify.com/{}/{}", kind(&track.uri), id(&track.uri)));
            self.toast("Link copied");
            ui.close();
        }
    }

    fn settings_page(&mut self, ui: &mut Ui) {
        title(ui, "Settings");
        let before = self.settings.clone();
        section(ui, "Playback");
        let qualities = [None, Some(2), Some(3), Some(4), Some(5)];
        let r = setting(ui, "Sound quality", "Changing it restarts the player for a moment. Lossless needs a plan that includes it.");
        let at = qualities.iter().position(|q| *q == self.settings.quality).unwrap_or(0);
        if let Some(i) = self.choice(ui, "quality", control(r, 400.0), &["Auto", "Normal", "High", "Very high", "Lossless"], at) { self.settings.quality = qualities[i]; }
        let r = setting(ui, "Same loudness for every song", "Quiet and loud songs play at about the same level.");
        if self.toggle(ui, "normalize", pos2(r.right() - 19.0, r.center().y), self.settings.normalize, "Same loudness for every song") { self.settings.normalize ^= true; }
        section(ui, "Player");
        let r = setting(ui, "Visualizer", "Moves with the music in the big player and the mini player.");
        let at = Visualizer::ALL.iter().position(|v| *v == self.settings.visualizer).unwrap_or(0);
        if let Some(i) = self.choice(ui, "visualizer", control(r, 280.0), &Visualizer::ALL.map(Visualizer::name), at) { self.settings.visualizer = Visualizer::ALL[i]; }
        let r = setting(ui, "Lyrics timing", "If the words come too early on a Bluetooth speaker, move them later.");
        let y = r.center().y;
        if self.round_button(ui, "earlier", Icon::Min, pos2(r.right() - 118.0, y), 13.0, CARD_HIGH, "Earlier").clicked() { self.settings.lyrics_offset_ms -= 100; }
        line(ui, pos2(r.right() - 66.0, y), Align2::CENTER_CENTER, 80.0, &format!("{:+.1} s", self.settings.lyrics_offset_ms as f32 / 1000.0), medium(14.0), TEXT);
        if self.round_button(ui, "later", Icon::Plus, pos2(r.right() - 14.0, y), 13.0, CARD_HIGH, "Later").clicked() { self.settings.lyrics_offset_ms += 100; }
        self.settings.lyrics_offset_ms = self.settings.lyrics_offset_ms.clamp(-5000, 5000);
        section(ui, "Connections");
        let state = match &self.status {
            Status::NeedsKey => "Needs a key.".into(),
            Status::Downloading(p) => format!("Downloading, {:.0}%.", p * 100.0),
            Status::Starting => "Starting.".into(),
            Status::Pairing(_) => "Waiting for you to connect it in Spotify.".into(),
            Status::Ready => "Connected.".into(),
            Status::Restarting => "Restarting.".into(),
            Status::Failed(why) => why.clone(),
        };
        let r = setting(ui, "Spotify Soloist", &state);
        if self.pill(ui, "new-key", control(r, 110.0), None, "Change key", false).clicked() {
            self.setup_hidden = false;
            self.changing_key = true;
        }
        let who = self.account.as_ref().map(|a| a.name.clone()).unwrap_or_default();
        let r = setting(ui, "Spotify account", &who);
        if self.pill(ui, "out", control(r, 110.0), None, "Sign out", false).clicked() { self.ask(Ask::SignOut); }
        let r = space(ui, 70.0);
        line(ui, r.center(), Align2::CENTER_CENTER, r.width(), concat!("ghostly ", env!("CARGO_PKG_VERSION")), regular(12.5), FAINT);
        if self.settings != before { self.save(); }
    }
}

pub fn space(ui: &mut Ui, height: f32) -> Rect {
    ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover()).0
}
fn title(ui: &mut Ui, text: &str) {
    let r = space(ui, 46.0);
    line(ui, pos2(r.left() + PAD, r.center().y - 2.0), Align2::LEFT_CENTER, r.width(), text, heavy(26.0), TEXT);
}
fn section(ui: &mut Ui, text: &str) -> Rect {
    let r = space(ui, 48.0);
    line(ui, pos2(r.left() + PAD, r.bottom() - 18.0), Align2::LEFT_CENTER, r.width() - PAD * 2.0 - 80.0, text, bold(16.0), TEXT);
    r
}
/// A row of the settings page; returns the space its control may use.
fn setting(ui: &mut Ui, name: &str, about: &str) -> Rect {
    let r = space(ui, 72.0);
    let card = Rect::from_min_max(r.min + vec2(PAD, 0.0), r.max - vec2(PAD, 6.0));
    ui.painter().rect_filled(card, 8.0, SURFACE);
    let width = card.width() - 40.0;
    line(ui, pos2(card.left() + 20.0, card.center().y - if about_rows(ui, about, width) > 1 { 17.0 } else { 9.0 }), Align2::LEFT_CENTER, width * 0.5, name, medium(13.5), TEXT);
    let galley = ui.painter().layout(about.to_owned(), regular(12.0), SECOND, (width * 0.44).max(200.0));
    let y = if galley.rows.len() > 1 { card.center().y - 6.0 } else { card.center().y + 3.0 };
    ui.painter().galley(pos2(card.left() + 20.0, y), galley, SECOND);
    card.shrink2(vec2(20.0, 0.0))
}
fn about_rows(ui: &Ui, about: &str, width: f32) -> usize {
    ui.painter().layout(about.to_owned(), regular(12.0), SECOND, (width * 0.44).max(200.0)).rows.len()
}
fn control(r: Rect, width: f32) -> Rect {
    let width = width.min(r.width() * 0.54);
    Rect::from_center_size(pos2(r.right() - width / 2.0, r.center().y), vec2(width, 32.0))
}
