//! The short messages at the bottom, some with a button.
use super::*;

pub struct Toast {
    pub text: String,
    shown_at: Instant,
    pub button: Option<ToastButton>,
}

impl Toast {
    pub fn seconds(&self) -> f32 {
        if self.button.is_some() { 8.0 } else { 3.4 }
    }
}

pub enum ToastButton {
    /// Puts removed songs back in their list.
    Undo { key: String, songs: Vec<PlacedSong> },
    /// Adds songs to a playlist that already has them.
    AddAnyway { playlist: Card, uris: Vec<String> },
}

impl ToastButton {
    fn text(&self) -> &'static str {
        match self {
            Self::Undo { .. } => "Undo",
            Self::AddAnyway { .. } => "Add anyway",
        }
    }

    fn width(&self) -> f32 {
        match self {
            Self::Undo { .. } => 58.0,
            Self::AddAnyway { .. } => 104.0,
        }
    }

    pub fn is_undo(&self) -> bool {
        matches!(self, Self::Undo { .. })
    }
}

impl App {
    pub fn toast(&mut self, text: impl Into<String>) {
        self.show_toast(text.into(), None);
    }

    fn show_toast(&mut self, text: String, button: Option<ToastButton>) {
        // Every removal keeps its own undo.
        self.toasts
            .retain(|t| t.text != text || t.button.as_ref().is_some_and(ToastButton::is_undo));
        self.toasts.push(Toast {
            text,
            shown_at: Instant::now(),
            button,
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
        self.show_toast(text, Some(ToastButton::Undo { key, songs }));
    }

    pub fn offer_to_add_anyway(&mut self, playlist: Card, uris: Vec<String>) {
        let text = match uris.len() {
            1 => format!("Already in {}", playlist.name),
            count => format!("All {count} songs are already in {}", playlist.name),
        };
        self.show_toast(text, Some(ToastButton::AddAnyway { playlist, uris }));
    }

    pub fn press_toast_button(&mut self, toast: usize) {
        match self.toasts.remove(toast).button {
            Some(ToastButton::Undo { key, songs }) => {
                if key == "liked" {
                    let uris = songs.iter().map(|(_, song)| song.uri.clone());
                    self.liked.extend(uris.map(|uri| (uri, true)));
                }
                self.send(Ask::RestoreSongs { key, songs });
            }
            Some(ToastButton::AddAnyway { playlist, uris }) => self.send(Ask::AddToPlaylist {
                playlist,
                uris,
                allow_copies: true,
            }),
            None => {}
        }
    }

    pub fn toasts(&mut self, ui: &Ui, window: Rect) {
        const FADE_SECONDS: f32 = 0.3;
        self.toasts
            .retain(|t| t.shown_at.elapsed().as_secs_f32() < t.seconds());
        let ctx = ui.ctx();
        let layer = egui::LayerId::new(egui::Order::Tooltip, Id::unique("toasts"));
        let painter = ctx.layer_painter(layer);
        let mut y = window.bottom() - PLAYER_BAR_HEIGHT - 18.0;
        let mut pressed = None;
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
            let button_width = toast.button.as_ref().map_or(0.0, ToastButton::width);
            let rect = Rect::from_center_size(
                pos2(
                    window.center().x,
                    y - galley.size().y / 2.0 + (1.0 - t) * 8.0,
                ),
                galley.size() + vec2(28.0 + button_width, 18.0),
            );
            painter.rect(
                rect,
                rect.height() / 2.0,
                fade(card_high(), t),
                Stroke::new(1.0, overlay(0.08 * t)),
                StrokeKind::Inside,
            );
            painter.galley(rect.min + vec2(14.0, 9.0), galley, fg());
            if let Some(button) = &toast.button {
                let corner = pos2(rect.right() - button_width - 4.0, rect.top());
                let area = Rect::from_min_max(corner, rect.max);
                if toast_button(ctx, &painter, area, button.text(), i, t) {
                    pressed = Some(i);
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
        if let Some(toast) = pressed {
            self.press_toast_button(toast);
        }
    }
}

fn toast_button(
    ctx: &egui::Context,
    painter: &egui::Painter,
    rect: Rect,
    text: &str,
    toast: usize,
    opacity: f32,
) -> bool {
    let response = egui::Area::new(Id::unique(("toast button", toast)))
        .order(egui::Order::Tooltip)
        .fixed_pos(rect.min)
        .constrain(false)
        .show(ctx, |ui| {
            ui.allocate_response(rect.size(), Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand)
        })
        .inner;
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, text));
    let color = if response.hovered() { fg() } else { ACCENT };
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        text,
        semibold(13.5),
        fade(color, opacity),
    );
    response.clicked()
}
