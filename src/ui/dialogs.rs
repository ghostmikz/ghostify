//! The questions in the middle of the window.
use super::*;

const SMALL_DIALOG: Vec2 = vec2(400.0, 176.0);
pub const DIALOG_MARGIN: f32 = 24.0;

pub enum Dialog {
    /// Makes a playlist of these songs.
    New {
        uris: Vec<String>,
        name: String,
    },
    Edit(PlaylistForm),
    Drop(Card),
    Shortcuts,
    Share(Share),
    Update(Update),
}

impl App {
    pub fn show_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut dialog) = self.dialog.take() else {
            return;
        };
        let frame = egui::Frame::new()
            .fill(card_fill())
            .corner_radius(20)
            .stroke(Stroke::new(1.0, border()));
        let modal = egui::Modal::new(Id::unique("dialog"))
            .frame(frame)
            .show(ctx, |ui| match &mut dialog {
                Dialog::New { uris, name } => self.new_playlist_body(ui, uris, name),
                Dialog::Edit(form) => self.edit_playlist_body(ui, form),
                Dialog::Drop(playlist) => self.drop_playlist_body(ui, playlist),
                Dialog::Shortcuts => self.shortcuts_body(ui),
                Dialog::Share(share) => self.share_body(ui, share),
                Dialog::Update(update) => self.update_body(ui, update),
            });
        let stays_open = modal.inner;
        if stays_open && !modal.should_close() {
            self.dialog = Some(dialog);
        }
    }

    /// Returns whether the dialog stays open.
    fn new_playlist_body(&mut self, ui: &mut Ui, uris: &[String], name: &mut String) -> bool {
        let (area, _) = ui.allocate_exact_size(SMALL_DIALOG, Sense::hover());
        dialog_title(ui, area, "New playlist");
        let width = area.width() - DIALOG_MARGIN * 2.0;
        let place = Rect::from_min_size(area.min + vec2(DIALOG_MARGIN, 62.0), vec2(width, 44.0));
        let field = self.text_field(ui, place, name, "Name", false);
        let is_entered = field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        if !is_entered {
            field.request_focus();
        }
        let (cancelled, confirmed) = self.dialog_buttons(ui, area, ["Cancel", "Create"]);
        let name = name.trim();
        if !(confirmed || is_entered) || name.is_empty() {
            return !cancelled;
        }
        self.send(Ask::NewPlaylist {
            name: name.to_owned(),
            uris: uris.to_vec(),
        });
        false
    }

    /// Returns whether the dialog stays open.
    fn drop_playlist_body(&mut self, ui: &mut Ui, playlist: &Card) -> bool {
        let (verb, explanation) = if self.is_own_playlist(playlist) {
            (
                "Delete",
                "Spotify keeps deleted playlists for 90 days. You can bring one back on \
                 spotify.com under Recover playlists.",
            )
        } else {
            (
                "Remove",
                "It leaves your library. You can add it again in Spotify.",
            )
        };
        let (area, _) = ui.allocate_exact_size(SMALL_DIALOG, Sense::hover());
        dialog_title(ui, area, &format!("{verb} {}?", playlist.name));
        let width = area.width() - DIALOG_MARGIN * 2.0;
        let text = ui
            .painter()
            .layout(explanation.into(), regular(13.5), mild(), width);
        let at = area.min + vec2(DIALOG_MARGIN, 60.0);
        ui.painter().galley(at, text, fg());
        let (cancelled, confirmed) = self.dialog_buttons(ui, area, ["Cancel", verb]);
        if confirmed {
            self.playlists.retain(|p| p.uri != playlist.uri);
            if self.page() == playlist.uri {
                self.open_page("home");
            }
            self.send(Ask::UnfollowPlaylist(playlist.uri.clone()));
        }
        !(cancelled || confirmed)
    }

    /// The two at the bottom. Returns whether each was clicked.
    pub fn dialog_buttons(&mut self, ui: &mut Ui, area: Rect, labels: [&str; 2]) -> (bool, bool) {
        let size = vec2((area.width() - DIALOG_MARGIN * 2.0 - 12.0) / 2.0, 40.0);
        let y = area.bottom() - 60.0;
        let left = Rect::from_min_size(pos2(area.left() + DIALOG_MARGIN, y), size);
        let right = Rect::from_min_size(pos2(area.right() - DIALOG_MARGIN - size.x, y), size);
        let [cancel, confirm] = labels;
        let cancelled = self.pill(ui, "cancel", left, None, cancel, false);
        let confirmed = self.pill(ui, "confirm", right, None, confirm, true);
        (cancelled.clicked(), confirmed.clicked())
    }
}

pub fn dialog_title(ui: &Ui, area: Rect, title: &str) {
    text_line(
        ui,
        area.min + vec2(DIALOG_MARGIN, 36.0),
        Align2::LEFT_CENTER,
        area.width() - DIALOG_MARGIN * 2.0,
        title,
        bold(19.0),
        fg(),
    );
}
