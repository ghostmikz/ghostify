//! The short messages at the bottom, some with an undo button.
use super::*;

pub struct Toast {
    pub text: String,
    shown_at: Instant,
    pub undo: Option<Removal>,
}

impl Toast {
    pub fn seconds(&self) -> f32 {
        if self.undo.is_some() { 8.0 } else { 3.4 }
    }
}

/// Songs that can still be put back in their list.
pub struct Removal {
    key: String,
    songs: Vec<PlacedSong>,
}

impl App {
    pub fn toast(&mut self, text: impl Into<String>) {
        self.show_toast(text.into(), None);
    }

    fn show_toast(&mut self, text: String, undo: Option<Removal>) {
        self.toasts.retain(|t| t.text != text || t.undo.is_some());
        self.toasts.push(Toast {
            text,
            shown_at: Instant::now(),
            undo,
        });
        if self.toasts.len() > 3 {
            self.toasts.remove(0);
        }
    }

    pub fn offer_undo(&mut self, key: String, songs: Vec<PlacedSong>) {
        let text = match songs.len() {
            1 => "Song removed".to_owned(),
            count => format!("{count} songs removed"),
        };
        self.show_toast(text, Some(Removal { key, songs }));
    }

    pub fn undo_removal(&mut self, toast: usize) {
        let Some(Removal { key, songs }) = self.toasts.remove(toast).undo else {
            return;
        };
        if key == "liked" {
            self.liked
                .extend(songs.iter().map(|(_, song)| (song.uri.clone(), true)));
        }
        self.send(Ask::RestoreSongs { key, songs });
    }

    pub fn toasts(&mut self, ui: &Ui, window: Rect) {
        const FADE_SECONDS: f32 = 0.3;
        self.toasts
            .retain(|t| t.shown_at.elapsed().as_secs_f32() < t.seconds());
        let ctx = ui.ctx();
        let layer = egui::LayerId::new(egui::Order::Tooltip, Id::unique("toasts"));
        let painter = ctx.layer_painter(layer);
        let mut y = window.bottom() - PLAYER_BAR_HEIGHT - 18.0;
        let mut undone = None;
        for (i, toast) in self.toasts.iter().enumerate().rev() {
            let age = toast.shown_at.elapsed().as_secs_f32();
            let fades_at = toast.seconds() - FADE_SECONDS;
            let t = ease_out(age / 0.2) * (1.0 - ease_out((age - fades_at) / FADE_SECONDS));
            let galley = painter.layout(
                toast.text.clone(),
                medium(13.5),
                overlay(t),
                window.width() - 140.0,
            );
            let undo_width = if toast.undo.is_some() { 58.0 } else { 0.0 };
            let rect = Rect::from_center_size(
                pos2(
                    window.center().x,
                    y - galley.size().y / 2.0 + (1.0 - t) * 8.0,
                ),
                galley.size() + vec2(28.0 + undo_width, 18.0),
            );
            painter.rect(
                rect,
                rect.height() / 2.0,
                fade(card_high(), t),
                Stroke::new(1.0, overlay(0.08 * t)),
                StrokeKind::Inside,
            );
            painter.galley(rect.min + vec2(14.0, 9.0), galley, fg());
            if toast.undo.is_some() {
                let button =
                    Rect::from_min_max(pos2(rect.right() - undo_width - 4.0, rect.top()), rect.max);
                if undo_button(ctx, &painter, button, i, t) {
                    undone = Some(i);
                }
            }
            y -= rect.height() + 8.0;
            let is_fading = age < 0.2 || age >= fades_at;
            ctx.request_repaint_after(if is_fading {
                Duration::ZERO
            } else {
                Duration::from_secs_f32(fades_at - age)
            });
        }
        if let Some(toast) = undone {
            self.undo_removal(toast);
        }
    }
}

fn undo_button(
    ctx: &egui::Context,
    painter: &egui::Painter,
    rect: Rect,
    toast: usize,
    opacity: f32,
) -> bool {
    let response = egui::Area::new(Id::unique(("undo", toast)))
        .order(egui::Order::Tooltip)
        .fixed_pos(rect.min)
        .constrain(false)
        .show(ctx, |ui| {
            ui.allocate_response(rect.size(), Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand)
        })
        .inner;
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Undo"));
    let color = if response.hovered() { fg() } else { ACCENT };
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        "Undo",
        semibold(13.5),
        fade(color, opacity),
    );
    response.clicked()
}
