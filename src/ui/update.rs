//! Telling the user about a newer version.
use super::*;

const LOOK_EVERY: Duration = Duration::from_secs(60 * 60);
/// Starting up has more important things to do.
const FIRST_LOOK_AFTER: Duration = Duration::from_secs(5);
const WIDTH: f32 = 460.0;
const NOTICE_HEIGHT: f32 = 54.0;

/// When to ask, and the newest version if it is newer than this one.
#[derive(Default)]
pub struct Updates {
    pub found: Option<Update>,
    pub next_look_at: Option<Instant>,
}

impl App {
    pub fn look_for_update(&mut self, ctx: &egui::Context) {
        if !self.settings.look_for_updates {
            self.updates = Updates::default();
            return;
        }
        let now = Instant::now();
        let due = *self
            .updates
            .next_look_at
            .get_or_insert(now + FIRST_LOOK_AFTER);
        if due <= now {
            self.updates.next_look_at = Some(now + LOOK_EVERY);
            self.send(Ask::LookForUpdate);
        } else {
            ctx.request_repaint_after(due - now);
        }
    }

    /// The version to tell the user about.
    fn offered_update(&self) -> Option<&Update> {
        let found = self.updates.found.as_ref()?;
        (found.version != self.settings.skipped_update).then_some(found)
    }

    /// Goes to the bottom of the sidebar. Returns the space that is left above it.
    pub fn update_notice(&mut self, ui: &mut Ui, area: Rect, names: f32) -> Rect {
        let Some(update) = self.offered_update().cloned() else {
            return area;
        };
        let top = area.bottom() - NOTICE_HEIGHT - 8.0;
        let rect = Rect::from_min_max(
            pos2(area.left() + 10.0, top),
            pos2(area.right() - 8.0, area.bottom() - 8.0),
        );
        let title = format!("Ghostify {}", update.version);
        let label = format!("{title} is out");
        let mut response = ui
            .interact(rect, Id::unique("update"), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        if names < 1.0 {
            response = response.on_hover_text(&label);
        }
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
        let strength = if response.hovered() { 0.14 } else { 0.08 };
        ui.painter().rect_filled(rect, 14.0, overlay(strength));
        let y = rect.center().y;
        let slim = area.center().x;
        let badge = pos2(egui::lerp(slim..=rect.left() + 28.0, names), y);
        ui.painter().circle_filled(badge, 16.0, ACCENT);
        self.icons
            .paint(ui.painter(), Icon::Up, badge, 16.0, Color32::WHITE);
        if names > 0.0 {
            let x = rect.left() + 56.0;
            let width = rect.right() - x - 8.0;
            for (text, offset, font, color) in [
                (title.as_str(), -8.5, medium(13.5), fg()),
                ("See what's new", 9.0, regular(12.0), dim()),
            ] {
                let at = pos2(x, y + offset);
                let color = fade(color, names);
                text_line(ui, at, Align2::LEFT_CENTER, width, text, font, color);
            }
        }
        if response.clicked() {
            self.dialog = Some(Dialog::Update(update));
        }
        Rect::from_min_max(area.min, pos2(area.right(), top - 6.0))
    }

    /// Returns whether the dialog stays open.
    pub fn update_body(&mut self, ui: &mut Ui, update: &Update) -> bool {
        const TITLE_HEIGHT: f32 = 62.0;
        const BUTTONS_HEIGHT: f32 = 84.0;
        ui.set_width(WIDTH);
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        let (top, _) = ui.allocate_exact_size(vec2(WIDTH, TITLE_HEIGHT), Sense::hover());
        dialog_title(ui, top, &format!("Ghostify {} is out", update.version));
        let space = ui.ctx().content_rect().height() - TITLE_HEIGHT - BUTTONS_HEIGHT - 80.0;
        egui::ScrollArea::vertical()
            .max_height(space.clamp(80.0, 340.0))
            .show(ui, |ui| list_changes(ui, update));
        let (bottom, _) = ui.allocate_exact_size(vec2(WIDTH, BUTTONS_HEIGHT), Sense::hover());
        let (skipped, wanted) = self.dialog_buttons(ui, bottom, ["Skip this version", "Download"]);
        if skipped {
            self.settings.skipped_update = update.version.clone();
            self.save_settings();
        }
        if wanted {
            crate::spotify::open_in_browser(&update.page);
        }
        !(skipped || wanted)
    }
}

fn list_changes(ui: &mut Ui, update: &Update) {
    if update.changes.is_empty() {
        let text = "The download page says what's new.";
        paragraph(ui, text, 0.0, regular(13.5), mild());
    }
    for (heading, changes) in &update.changes {
        paragraph(ui, heading, 0.0, semibold(14.5), fg());
        for change in changes {
            let place = paragraph(ui, change, 16.0, regular(13.5), mild());
            let dot = place + vec2(-10.0, 9.0);
            ui.painter().circle_filled(dot, 2.0, dim());
        }
        ui.add_space(8.0);
    }
}

/// Returns where the text starts.
fn paragraph(ui: &mut Ui, text: &str, indent: f32, font: egui::FontId, color: Color32) -> Pos2 {
    let width = WIDTH - 48.0 - indent;
    let galley = ui.painter().layout(text.to_owned(), font, color, width);
    let size = vec2(WIDTH, galley.size().y + 7.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let at = rect.min + vec2(24.0 + indent, 0.0);
    ui.painter().galley(at, galley, color);
    at
}
