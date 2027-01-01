//! Keyboard shortcuts.
use super::*;

impl App {
    pub fn handle_keys(&mut self, ctx: &egui::Context) {
        if ctx.input(|i| i.pointer.button_clicked(egui::PointerButton::Extra1)) {
            self.go_back();
        }
        if ctx.input(|i| i.pointer.button_clicked(egui::PointerButton::Extra2)) {
            self.go_forward();
        }
        // Volume may repeat while its key is held; everything else fires once per press.
        let pressed_once = |wanted: Key| {
            ctx.input(|i| {
                i.events.iter().any(|event| {
                    matches!(
                        event,
                        egui::Event::Key { key, pressed: true, repeat: false, .. } if *key == wanted
                    )
                })
            })
        };
        let egui::Modifiers {
            command: ctrl, alt, ..
        } = ctx.input(|i| i.modifiers);
        if pressed_once(Key::Escape) {
            if self.dialog.is_some() {
                self.dialog = None;
            } else if self.dragged.take().is_some() {
            } else if self.fullscreen {
                self.set_fullscreen(ctx, false);
            } else if !self.selection.1.is_empty() && !self.player_open {
                self.selection.1.clear();
            } else if self.player_open {
                self.player_open = false;
            }
        }
        if pressed_once(Key::F11) {
            self.set_fullscreen(ctx, !self.fullscreen);
        }
        if ctrl && pressed_once(Key::F) {
            self.player_open = false;
            self.focus_search = true;
        }
        if ctrl && pressed_once(Key::Q) {
            self.quit(ctx);
        }
        if ctrl && pressed_once(Key::Slash) {
            self.open_shortcuts(ctx);
        }
        if self.dialog.is_some() || ctx.text_edit_focused() {
            return;
        }
        if pressed_once(Key::Questionmark) {
            self.open_shortcuts(ctx);
        }
        if ctrl
            && pressed_once(Key::Z)
            && let Some(toast) = self
                .toasts
                .iter()
                .rposition(|t| t.button.as_ref().is_some_and(ToastButton::is_undo))
        {
            self.press_toast_button(toast);
        }
        if pressed_once(Key::Space) {
            self.play_pause();
        }
        // It would also press the button that has the focus. Enter does that.
        ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Space));
        if ctrl && pressed_once(Key::ArrowRight) {
            self.send_command(Cmd::Next);
        }
        if ctrl && pressed_once(Key::ArrowLeft) {
            self.send_command(Cmd::Previous);
        }
        if ctrl && ctx.input(|i| i.key_pressed(Key::ArrowUp)) {
            self.set_volume((self.playback.volume + 5).min(100), true);
        }
        if ctrl && ctx.input(|i| i.key_pressed(Key::ArrowDown)) {
            self.set_volume(self.playback.volume.saturating_sub(5), true);
        }
        if ctrl && pressed_once(Key::L) {
            self.toggle_lyrics();
        }
        if ctrl && pressed_once(Key::U) {
            self.queue_open = !self.queue_open;
        }
        if ctrl && pressed_once(Key::M) {
            self.set_mini(ctx, !self.mini || self.mini_closing_at.is_some());
        }
        if alt && pressed_once(Key::ArrowLeft) {
            self.go_back();
        }
        if alt && pressed_once(Key::ArrowRight) {
            self.go_forward();
        }
    }
}
