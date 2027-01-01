//! The mark beside the scroll bar that shows where the playing song is.
use super::*;

impl App {
    /// Called while the rows of a list are drawn. `rows` is the place of all of them.
    pub fn place_song_mark(&mut self, ui: &Ui, tracks: &[Track], order: &[usize], rows: Rect) {
        let Some(playing) = &self.playback.track else {
            return;
        };
        let Some(row) = order.iter().position(|i| tracks[*i].uri == playing.uri) else {
            return;
        };
        let middle = rows.top() + (row as f32 + 0.5) * ROW_HEIGHT;
        self.song_mark_y = Some(middle - ui.min_rect().top());
        if self.goes_to_playing_song {
            // The slim header covers the top of the page, so the middle of the rest is lower.
            let y = middle - SLIM_HEADER_HEIGHT / 2.0;
            let place = Rect::from_center_size(pos2(rows.center().x, y), vec2(1.0, ROW_HEIGHT));
            ui.scroll_to_rect(place, Some(egui::Align::Center));
        }
    }

    /// `view` is the part of the page that can be seen, and `page_height` the height of all of it.
    pub fn song_mark(&mut self, ui: &mut Ui, key: &str, view: Rect, page_height: f32) {
        // The song may be in a part that is still loading. By then a jump would only disturb someone
        // who already scrolls or clicks.
        let may_come = self.song_mark_y.is_none()
            && self.pages.get(key).is_none_or(|page| !page.done)
            && !ui.input(|i| i.pointer.any_pressed() || i.events.iter().any(is_wheel));
        self.goes_to_playing_song &= may_come;
        let (Some(mark_y), Some(track)) = (self.song_mark_y.take(), &self.playback.track) else {
            return;
        };
        if page_height <= view.height() {
            return;
        }
        let y = egui::lerp(view.y_range(), mark_y / page_height);
        let id = Id::unique("song-mark");
        let place = Rect::from_center_size(pos2(view.right() - 10.0, y), Vec2::splat(20.0));
        let response = ui
            .interact(place, id, Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text(format!("Playing: {}", track.name));
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Button, true, "Go to the playing song")
        });
        let hover = ui
            .ctx()
            .animate_bool_with_time(id, response.hovered(), 0.12);
        let mark = Rect::from_min_max(
            pos2(view.right() - egui::lerp(14.0..=19.0, hover), y - 2.0),
            pos2(view.right() - 2.0, y + 2.0),
        );
        ui.painter().rect_filled(mark.expand(2.0), 4.0, bg());
        ui.painter().rect_filled(mark, 2.0, ACCENT);
        if response.clicked() {
            self.goes_to_playing_song = true;
            ui.ctx().request_repaint();
        }
    }
}

fn is_wheel(event: &egui::Event) -> bool {
    matches!(event, egui::Event::MouseWheel { .. })
}
