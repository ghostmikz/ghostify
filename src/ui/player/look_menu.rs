//! Choosing between the cover, a record and a poster.
use super::*;

/// The height a window needs before the menu of records fits in it.
const RECORD_MENU_SPACE: f32 = 340.0;

impl App {
    pub fn look_button(&mut self, ui: &mut Ui, id: &str, at: Pos2, size: f32) {
        let window = ui.ctx().content_rect().size();
        let has_menu = self.settings.look == Look::Vinyl && window.y > RECORD_MENU_SPACE;
        let label = if has_menu {
            "Look: Vinyl. Right-click for more records.".to_owned()
        } else {
            format!("Look: {}", self.settings.look.name())
        };
        let button = self.icon_button(ui, id, Icon::Disc, at, size, white(0.72), &label);
        if has_menu {
            // The mini player only has room for four in a row.
            let width = if window.x > 480.0 { 432.0 } else { 216.0 };
            egui::Popup::context_menu(&button)
                .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                .show(|ui| self.record_menu(ui, width));
        }
        if button.clicked() {
            let at = Look::ALL
                .iter()
                .position(|v| *v == self.settings.look)
                .unwrap_or(0);
            self.settings.look = Look::ALL[(at + 1) % Look::ALL.len()];
            self.arm_position = record::ARM_AT_REST;
            self.save_settings();
        }
    }

    fn record_menu(&mut self, ui: &mut Ui, width: f32) {
        let _menu = on_cover(false);
        let (rect, _) = ui.allocate_exact_size(vec2(width, 34.0), Sense::hover());
        self.wax_color_choice(ui, rect);
        ui.add_space(6.0);
        let size = vec2(width, record::swatches_height(width));
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
        self.finish_swatches(ui, rect);
    }

    pub fn wax_color_choice(&mut self, ui: &mut Ui, area: Rect) {
        let at = WaxColor::ALL
            .iter()
            .position(|v| *v == self.settings.wax_color)
            .unwrap_or(0);
        if let Some(i) = self.segmented_control(
            ui,
            "wax-color",
            area,
            &WaxColor::ALL.map(WaxColor::name),
            at,
        ) {
            self.settings.wax_color = WaxColor::ALL[i];
            self.save_settings();
        }
    }
}
