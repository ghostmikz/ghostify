//! The questions in the middle of the window.
use super::*;

pub enum Dialog {
    New(Vec<String>),
    Rename(Card),
    Drop(Card),
    Shortcuts,
}

impl App {
    pub fn show_dialog(&mut self, ctx: &egui::Context) {
        let Some((dialog, mut text)) = self.dialog.take() else {
            return;
        };
        let (title, button) = match &dialog {
            Dialog::New(_) => ("New playlist".to_owned(), "Create"),
            Dialog::Rename(_) => ("Rename playlist".to_owned(), "Save"),
            Dialog::Drop(card) => {
                if self.is_own_playlist(card) {
                    (format!("Delete {}?", card.name), "Delete")
                } else {
                    (format!("Remove {}?", card.name), "Remove")
                }
            }
            Dialog::Shortcuts => (String::new(), ""),
        };
        let frame = egui::Frame::new()
            .fill(card_fill())
            .corner_radius(20)
            .stroke(Stroke::new(1.0, border()));
        let modal =
            egui::Modal::new(Id::unique("dialog"))
                .frame(frame)
                .show(ctx, |ui| match dialog {
                    Dialog::Shortcuts => self.shortcuts_body(ui),
                    _ => self.dialog_body(ui, &dialog, &title, button, &mut text),
                });
        let open = modal.inner;
        if open && !modal.should_close() {
            self.dialog = Some((dialog, text));
        }
    }

    /// Returns whether the dialog stays open.
    fn dialog_body(
        &mut self,
        ui: &mut Ui,
        dialog: &Dialog,
        title: &str,
        confirm_label: &str,
        name: &mut String,
    ) -> bool {
        let (card, _) = ui.allocate_exact_size(vec2(400.0, 176.0), Sense::hover());
        text_line(
            ui,
            card.min + vec2(24.0, 36.0),
            Align2::LEFT_CENTER,
            352.0,
            title,
            bold(19.0),
            fg(),
        );
        let mut confirmed = false;
        if let Dialog::Drop(playlist) = dialog {
            let explanation = if self.is_own_playlist(playlist) {
                "Spotify keeps deleted playlists for 90 days. You can bring one back on \
                 spotify.com under Recover playlists."
            } else {
                "It leaves your library. You can add it again in Spotify."
            };
            let galley = ui
                .painter()
                .layout(explanation.into(), regular(13.5), mild(), 352.0);
            ui.painter()
                .galley(card.min + vec2(24.0, 60.0), galley, fg());
        } else {
            let area = Rect::from_min_size(card.min + vec2(24.0, 62.0), vec2(352.0, 44.0));
            let field = self.text_field(ui, area, name, "Name", false);
            confirmed = field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            if !confirmed {
                field.request_focus();
            }
        }
        let button_size = vec2(170.0, 40.0);
        let y = card.bottom() - 60.0;
        let cancel_area = Rect::from_min_size(pos2(card.left() + 24.0, y), button_size);
        let confirm_area = Rect::from_min_size(pos2(card.right() - 194.0, y), button_size);
        let cancelled = self
            .pill(ui, "cancel", cancel_area, None, "Cancel", false)
            .clicked();
        confirmed |= self
            .pill(ui, "confirm", confirm_area, None, confirm_label, true)
            .clicked();

        let name = name.trim().to_owned();
        let needs_name = !matches!(dialog, Dialog::Drop(_));
        if !confirmed || needs_name && name.is_empty() {
            return !cancelled;
        }
        match dialog {
            Dialog::New(uris) => self.send(Ask::NewPlaylist {
                name,
                uris: uris.clone(),
            }),
            Dialog::Rename(card) => self.send(Ask::RenamePlaylist {
                uri: card.uri.clone(),
                name,
            }),
            Dialog::Drop(card) => {
                self.playlists.retain(|p| p.uri != card.uri);
                if self.page() == card.uri {
                    self.open_page("home");
                }
                self.send(Ask::UnfollowPlaylist(card.uri.clone()));
            }
            Dialog::Shortcuts => {}
        }
        false
    }
}
