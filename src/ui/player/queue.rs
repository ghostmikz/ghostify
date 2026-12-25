//! The list of what plays next.
use super::*;

const QUEUE_STEP: f32 = 54.0;

impl App {
    pub fn queue_panel(&mut self, ui: &mut Ui, area: Rect) {
        let round = self.corner_radius(ui.ctx());
        ui.painter().rect_filled(
            area,
            CornerRadius {
                ne: round,
                se: if self.player_open { round } else { 0 },
                ..CornerRadius::ZERO
            },
            surface(),
        );
        let x = area.left() + 18.0;
        let list = Rect::from_min_max(
            pos2(area.left() + 8.0, area.top() + TOP_BAR_HEIGHT),
            area.max - vec2(2.0, 0.0),
        );
        ui.scope_builder(
            egui::UiBuilder::new().max_rect(list).id_salt("queue"),
            |ui| {
                ui.set_clip_rect(list.intersect(area));
                egui::ScrollArea::vertical()
                    .auto_shrink(false)
                    .show(ui, |ui| {
                        let own = self.hand_queued.clone();
                        if !own.is_empty() {
                            self.own_queue(ui, area, &own);
                        }
                        self.upcoming_songs(ui, x);
                    });
            },
        );
    }

    /// The songs the user queued. They can be dragged into another order.
    fn own_queue(&mut self, ui: &mut Ui, area: Rect, own: &[Track]) {
        let row_rect = queue_heading(ui, area.left() + 18.0, "Your queue");
        if self
            .pill(
                ui,
                "clear-queue",
                Rect::from_center_size(
                    pos2(area.right() - 48.0, row_rect.center().y + 3.0),
                    vec2(62.0, 28.0),
                ),
                None,
                "Clear",
                false,
            )
            .clicked()
        {
            self.send(Ask::SetQueue(vec![]));
        }
        let row_rect = pages::allocate_space(ui, own.len() as f32 * QUEUE_STEP + 8.0);
        let pointer = ui.input(|i| i.pointer.latest_pos());
        // Other rows make room for the dragged one.
        let target = self
            .dragged_queue_row
            .and(pointer)
            .map(|p| (((p.y - row_rect.top()) / QUEUE_STEP).max(0.0) as usize).min(own.len() - 1));
        let mut dropped = None;
        for (i, track) in own.iter().enumerate() {
            let slot = match (self.dragged_queue_row, target) {
                (Some(from), Some(to)) if i > from && i <= to => i - 1,
                (Some(from), Some(to)) if i < from && i >= to => i + 1,
                _ => i,
            };
            let slot = ui.ctx().animate_value_with_time(
                Id::unique(("own-slot", &track.uri, i)),
                slot as f32,
                if self.dragged_queue_row.is_some() {
                    0.12
                } else {
                    0.0
                },
            );
            let held = self.dragged_queue_row == Some(i);
            let y = if held {
                pointer.map_or(0.0, |p| p.y - row_rect.top() - QUEUE_STEP / 2.0)
            } else {
                slot * QUEUE_STEP
            };
            let rect = Rect::from_min_size(
                row_rect.min + vec2(0.0, y),
                vec2(QUEUE_PANEL_WIDTH - 18.0, QUEUE_STEP - 4.0),
            );
            if self.own_queue_row(ui, rect, own, i) {
                dropped = Some((i, target.unwrap_or(i)));
            }
        }
        if let Some((from, to)) = dropped {
            let mut moved = own.to_vec();
            let track = moved.remove(from);
            moved.insert(to, track);
            self.dragged_queue_row = None;
            self.hand_queued = moved.clone();
            self.send(Ask::SetQueue(moved));
        }
    }

    /// Returns whether the row was dropped.
    fn own_queue_row(&mut self, ui: &mut Ui, rect: Rect, own: &[Track], i: usize) -> bool {
        let track = &own[i];
        let held = self.dragged_queue_row == Some(i);
        let response = ui
            .interact(rect, Id::unique(("own", i)), Sense::click_and_drag())
            .on_hover_cursor(CursorIcon::Grab);
        if response.drag_started() {
            self.dragged_queue_row = Some(i);
        }
        if held {
            ui.painter().rect_filled(rect, 11.0, card_high());
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        }
        let over = response.contains_pointer() && self.dragged_queue_row.is_none();
        self.queue_row(ui, rect, track, over);
        if over
            && self
                .icon_button(
                    ui,
                    ("unqueue", i),
                    Icon::Close,
                    rect.right_center() - vec2(20.0, 0.0),
                    12.0,
                    dim(),
                    "Remove",
                )
                .clicked()
        {
            let mut left = own.to_vec();
            left.remove(i);
            self.send(Ask::SetQueue(left));
        }
        response.context_menu(|ui| {
            self.track_menu(ui, "", std::slice::from_ref(track));
        });
        held && response.drag_stopped()
    }

    fn upcoming_songs(&mut self, ui: &mut Ui, x: f32) {
        let source = self.playback_source();
        queue_heading(
            ui,
            x,
            &source.map_or("Next up".to_owned(), |s| format!("Next from {s}")),
        );
        if self.queue.is_empty() {
            let row_rect = pages::allocate_space(ui, 40.0);
            text_line(
                ui,
                pos2(x, row_rect.top() + 12.0),
                Align2::LEFT_CENTER,
                QUEUE_PANEL_WIDTH - 40.0,
                if self.route.is_some() {
                    "Only shown when playing on this computer."
                } else {
                    "Nothing after this."
                },
                regular(13.0),
                dim(),
            );
            return;
        }
        let row_rect = pages::allocate_space(ui, self.queue.len() as f32 * QUEUE_STEP + 8.0);
        for (i, track) in self.queue.clone().iter().enumerate() {
            let rect = Rect::from_min_size(
                row_rect.min + vec2(0.0, i as f32 * QUEUE_STEP),
                vec2(QUEUE_PANEL_WIDTH - 18.0, QUEUE_STEP - 4.0),
            );
            if !ui.is_rect_visible(rect) {
                continue;
            }
            let response = ui.interact(rect, Id::unique(("queue", i)), Sense::click());
            self.queue_row(ui, rect, track, false);
            if response.hovered() {
                ui.painter().rect_filled(rect, 11.0, overlay(0.05));
            }
            response.context_menu(|ui| {
                self.track_menu(ui, "", std::slice::from_ref(track));
            });
        }
    }

    fn queue_row(&mut self, ui: &mut Ui, rect: Rect, track: &Track, over: bool) {
        if over {
            ui.painter().rect_filled(rect, 11.0, overlay(0.07));
        }
        let art = Rect::from_center_size(rect.left_center() + vec2(30.0, 0.0), Vec2::splat(40.0));
        self.cover(ui, art, &track.art.small, 8.0);
        let width = rect.width() - 112.0;
        text_line(
            ui,
            pos2(art.right() + 11.0, rect.center().y - 9.0),
            Align2::LEFT_CENTER,
            width,
            &track.name,
            medium(13.5),
            fg(),
        );
        text_line(
            ui,
            pos2(art.right() + 11.0, rect.center().y + 9.5),
            Align2::LEFT_CENTER,
            width,
            &track.artist_names(),
            regular(12.5),
            dim(),
        );
        if !over {
            text_line(
                ui,
                rect.right_center() - vec2(10.0, 0.0),
                Align2::RIGHT_CENTER,
                50.0,
                &format_time(track.duration_ms),
                regular(12.0),
                dim(),
            );
        }
    }
}

fn queue_heading(ui: &mut Ui, x: f32, text: &str) -> Rect {
    let row_rect = pages::allocate_space(ui, 44.0);
    text_line(
        ui,
        pos2(x, row_rect.center().y + 3.0),
        Align2::LEFT_CENTER,
        QUEUE_PANEL_WIDTH - 36.0,
        text,
        bold(17.0),
        fg(),
    );
    row_rect
}
