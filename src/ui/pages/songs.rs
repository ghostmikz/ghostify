//! Lists of songs.
use super::*;

pub const ROW_HEIGHT: f32 = 54.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sort {
    Title,
    Artist,
    Album,
    Time,
}

pub struct RowOrder {
    pub key: String,
    pub filter: String,
    pub sort: Option<(Sort, bool)>,
    pub rows: Vec<usize>,
}

/// Where the parts of a song's row begin. The time ends at its place instead.
struct SongColumns {
    names: f32,
    album: f32,
    time: f32,
    album_shown: f32,
}

impl App {
    pub fn take_off_page(&mut self, key: &str, page: &mut Content, rows: &[usize]) {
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

    pub fn page_songs(&mut self, ui: &mut Ui, key: &str, page: &Content) {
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

    pub fn handle_row_keys(&mut self, ui: &Ui, key: &str, tracks: &[Track], order: &[usize]) {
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
    pub fn draw_rows(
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

    pub fn can_remove(&self, key: &str) -> bool {
        key == "liked"
            || self
                .playlists
                .iter()
                .any(|p| p.uri == key && self.is_own_playlist(p))
    }

    pub fn remove_rows(&mut self, key: &str, rows: Vec<usize>) {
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
        let names = columns.names;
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
        self.row_details(ui, id, track, &columns, y, key == "liked");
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

    /// The album, the time and the star.
    fn row_details(
        &mut self,
        ui: &mut Ui,
        id: Id,
        track: &Track,
        columns: &SongColumns,
        y: f32,
        on_liked_page: bool,
    ) {
        let time = columns.time;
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
        if self.liked.get(&track.uri) == Some(&true) && !on_liked_page {
            self.icons.paint(
                ui.painter(),
                Icon::StarFilled,
                pos2(time - 50.0, y),
                12.0,
                dim(),
            );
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
