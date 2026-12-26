//! Changing a playlist's name, description and cover.
use super::*;
use crate::core::{NewCover, PlaylistEdit};

const WIDTH: f32 = 520.0;
const COVER_SIDE: f32 = 132.0;
/// Spotify doesn't take more.
const LONGEST_DESCRIPTION: usize = 300;

pub struct PlaylistForm {
    card: Card,
    name: String,
    description: String,
    cover: Option<(Vec<u8>, egui::TextureHandle)>,
    /// The name gets the focus once.
    is_new: bool,
}

impl PlaylistForm {
    pub fn new(card: &Card) -> Self {
        Self {
            name: card.name.clone(),
            description: card.description.clone(),
            card: card.clone(),
            cover: None,
            is_new: true,
        }
    }

    /// Only what was changed, so that nothing newer on Spotify gets overwritten.
    fn take_edit(&mut self) -> PlaylistEdit {
        let name = self.name.trim();
        let description = self.description.trim();
        PlaylistEdit {
            name: (name != self.card.name).then(|| name.to_owned()),
            description: (description != self.card.description).then(|| description.to_owned()),
            cover: self.cover.take().map(|(jpeg, _)| jpeg),
        }
    }
}

impl App {
    pub fn receive_cover(&mut self, ctx: &egui::Context, playlist: &str, cover: Option<NewCover>) {
        let Some(cover) = cover else {
            return self.toast("Couldn't open that picture.");
        };
        if let Some(Dialog::Edit(form)) = &mut self.dialog
            && form.card.uri == playlist
        {
            let pixels = egui::ColorImage::from_rgb([cover.side; 2], &cover.pixels);
            let texture = ctx.load_texture("new-cover", pixels, egui::TextureOptions::LINEAR);
            form.cover = Some((cover.jpeg, texture));
        }
    }

    /// Returns whether the dialog stays open.
    pub fn edit_playlist_body(&mut self, ui: &mut Ui, form: &mut PlaylistForm) -> bool {
        let height = 62.0 + COVER_SIDE + 124.0;
        let (area, _) = ui.allocate_exact_size(vec2(WIDTH, height), Sense::hover());
        dialog_title(ui, area, "Edit playlist");
        let corner = area.min + vec2(DIALOG_MARGIN, 62.0);
        self.new_cover_button(ui, corner, form);

        let left = corner.x + COVER_SIDE + 20.0;
        let fields = Rect::from_min_max(
            pos2(left, corner.y),
            pos2(area.right() - DIALOG_MARGIN, corner.y + COVER_SIDE),
        );
        let name_area = Rect::from_min_size(fields.min, vec2(fields.width(), 44.0));
        let name = self.text_field(ui, name_area, &mut form.name, "Name", false);
        if std::mem::take(&mut form.is_new) {
            name.request_focus();
        }
        let is_entered = name.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        let about = Rect::from_min_max(fields.min + vec2(0.0, 54.0), fields.max);
        description_field(ui, about, &mut form.description);

        let (cancelled, confirmed) = self.dialog_buttons(ui, area, ["Cancel", "Save"]);
        if !(confirmed || is_entered) || form.name.trim().is_empty() {
            return !cancelled;
        }
        let edit = form.take_edit();
        if edit != PlaylistEdit::default() {
            self.send(Ask::EditPlaylist {
                uri: form.card.uri.clone(),
                edit,
            });
        }
        false
    }

    fn new_cover_button(&mut self, ui: &mut Ui, corner: Pos2, form: &PlaylistForm) {
        let art = Rect::from_min_size(corner, Vec2::splat(COVER_SIDE));
        match &form.cover {
            Some((_, texture)) => paint_texture(ui, art, 14.0, texture.id(), white(1.0)),
            None => self.cover(ui, art, &form.card.art.medium, 14.0),
        }
        ui.painter()
            .rect_stroke(art, 14.0, Stroke::new(1.0, border()), StrokeKind::Inside);
        let picture = ui
            .interact(art, ui.scope_id().with("cover"), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        let label = "Change cover";
        picture.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
        let id = ui.scope_id().with("change-cover");
        let at = pos2(art.left() + 24.0, art.bottom() + 8.0);
        let link = text_link(ui, id, at, COVER_SIDE, label, medium(13.0), mild());
        if (picture.clicked() || link.clicked())
            && let Some(core) = &self.core
        {
            core.pick_cover(form.card.uri.clone());
        }
    }
}

fn description_field(ui: &mut Ui, rect: Rect, text: &mut String) {
    ui.painter().rect(
        rect,
        14.0,
        card_high(),
        Stroke::new(1.0, border()),
        StrokeKind::Inside,
    );
    let inside = rect.shrink2(vec2(14.0, 10.0));
    let builder = egui::UiBuilder::new()
        .max_rect(inside)
        .id_salt("description");
    ui.scope_builder(builder, |ui| {
        ui.set_clip_rect(rect.shrink(1.0).intersect(ui.clip_rect()));
        egui::ScrollArea::vertical().show(ui, |ui| {
            let field = egui::TextEdit::multiline(text)
                .hint_text(egui::RichText::new("Description").color(dim()))
                .font(regular(13.5))
                .frame(egui::Frame::NONE)
                .char_limit(LONGEST_DESCRIPTION)
                .return_key(None)
                .desired_rows(3)
                .desired_width(inside.width());
            // Spotify only takes a single paragraph.
            if ui.add(field).changed() && text.contains(['\n', '\r']) {
                *text = text.replace("\r\n", " ").replace(['\n', '\r'], " ");
            }
        });
    });
}
