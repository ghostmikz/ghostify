//! The Settings page.
use super::*;

const TOGGLE_WIDTH: f32 = 38.0;
/// Of a setting with three or four choices, or a slider.
const CHOICE_WIDTH: f32 = 280.0;
const SETTING_BUTTON_WIDTH: f32 = 110.0;

impl App {
    fn login_setting(&mut self, ui: &mut Ui) {
        let rect = setting_row(
            ui,
            "Open when you log in",
            &if self.settings.tray {
                format!("Starts quietly, as an icon in the {TRAY_PLACE}.")
            } else {
                "Opens the window when your computer starts.".into()
            },
            TOGGLE_WIDTH,
        );
        if !self.toggle(
            ui,
            "login",
            pos2(rect.right() - 19.0, rect.center().y),
            self.opens_at_login,
            "Open when you log in",
        ) {
            return;
        }
        let changed = if self.opens_at_login {
            self.autostart.turn_off()
        } else {
            self.autostart.turn_on()
        };
        match changed {
            Ok(()) => self.opens_at_login ^= true,
            Err(error) => {
                log::warn!("Couldn't change the startup apps: {error}");
                self.toast("Couldn't change that.");
            }
        }
    }

    pub fn settings_page(&mut self, ui: &mut Ui) {
        page_title(ui, "Settings");
        let before = self.settings.clone();
        self.playback_settings(ui);
        self.player_settings(ui);
        self.window_settings(ui);
        self.connection_settings(ui);
        let rect = allocate_space(ui, 70.0);
        text_line(
            ui,
            rect.center(),
            Align2::CENTER_CENTER,
            rect.width(),
            concat!("ghostify ", env!("CARGO_PKG_VERSION")),
            regular(12.5),
            faint(),
        );
        if self.settings != before {
            self.save_settings();
        }
    }

    fn playback_settings(&mut self, ui: &mut Ui) {
        section_title(ui, "Playback");
        let qualities = [None, Some(2), Some(3), Some(4), Some(5)];
        let rect = setting_row(
            ui,
            "Sound quality",
            "Changing it restarts the player for a moment. Lossless needs a plan that includes it.",
            400.0,
        );
        let at = qualities
            .iter()
            .position(|q| *q == self.settings.quality)
            .unwrap_or(0);
        if let Some(i) = self.segmented_control(
            ui,
            "quality",
            rect,
            &["Auto", "Normal", "High", "Very high", "Lossless"],
            at,
        ) {
            self.settings.quality = qualities[i];
        }
        let rect = setting_row(
            ui,
            "Keep playing",
            "When the music runs out, go on with similar songs.",
            TOGGLE_WIDTH,
        );
        if self.toggle(
            ui,
            "keep-playing",
            pos2(rect.right() - 19.0, rect.center().y),
            self.settings.keep_playing,
            "Keep playing",
        ) {
            self.settings.keep_playing ^= true;
        }
        let rect = setting_row(
            ui,
            "Same loudness for every song",
            "Quiet and loud songs play at about the same level.",
            TOGGLE_WIDTH,
        );
        if self.toggle(
            ui,
            "normalize",
            pos2(rect.right() - 19.0, rect.center().y),
            self.settings.normalize,
            "Same loudness for every song",
        ) {
            self.settings.normalize ^= true;
        }
    }

    fn player_settings(&mut self, ui: &mut Ui) {
        section_title(ui, "Player");
        let rect = setting_row(
            ui,
            "Visualizer",
            "Moves with the music in the big player and the mini player.",
            CHOICE_WIDTH,
        );
        let at = Visualizer::ALL
            .iter()
            .position(|v| *v == self.settings.visualizer)
            .unwrap_or(0);
        if let Some(i) = self.segmented_control(
            ui,
            "visualizer",
            rect,
            &Visualizer::ALL.map(Visualizer::name),
            at,
        ) {
            self.settings.visualizer = Visualizer::ALL[i];
        }
        if self.settings.visualizer != Visualizer::Off {
            let rect = setting_row(ui, "Visualizer blur", "Makes it softer.", CHOICE_WIDTH);
            self.blur_slider(ui, rect);
        }
        let rect = setting_row(
            ui,
            "Look",
            "How the big player shows the cover.",
            CHOICE_WIDTH,
        );
        let at = Look::ALL
            .iter()
            .position(|v| *v == self.settings.look)
            .unwrap_or(0);
        if let Some(i) = self.segmented_control(ui, "look", rect, &Look::ALL.map(Look::name), at) {
            self.settings.look = Look::ALL[i];
        }
        if self.settings.look == Look::Vinyl {
            self.record_settings(ui);
        }
        self.lyrics_timing_setting(ui);
    }

    fn lyrics_timing_setting(&mut self, ui: &mut Ui) {
        let rect = setting_row(
            ui,
            "Lyrics timing",
            "For every song. If the words come too early on a Bluetooth speaker, move them later.",
            132.0,
        );
        let y = rect.center().y;
        if self
            .round_button(
                ui,
                "earlier",
                Icon::Min,
                pos2(rect.right() - 118.0, y),
                13.0,
                card_high(),
                "Earlier",
            )
            .clicked()
        {
            self.settings.lyrics_offset_ms -= 100;
        }
        text_line(
            ui,
            pos2(rect.right() - 66.0, y),
            Align2::CENTER_CENTER,
            80.0,
            &format!("{:+.1} s", self.settings.lyrics_offset_ms as f32 / 1000.0),
            medium(14.0),
            fg(),
        );
        if self
            .round_button(
                ui,
                "later",
                Icon::Plus,
                pos2(rect.right() - 14.0, y),
                13.0,
                card_high(),
                "Later",
            )
            .clicked()
        {
            self.settings.lyrics_offset_ms += 100;
        }
        self.settings.lyrics_offset_ms = self.settings.lyrics_offset_ms.clamp(-5000, 5000);
    }

    fn window_settings(&mut self, ui: &mut Ui) {
        section_title(ui, "Window");
        let rect = setting_row(
            ui,
            "Theme",
            "System follows your desktop. Players keep the cover's colours either way.",
            CHOICE_WIDTH,
        );
        let at = Theme::ALL
            .iter()
            .position(|v| *v == self.settings.theme)
            .unwrap_or(0);
        if let Some(i) = self.segmented_control(ui, "theme", rect, &Theme::ALL.map(Theme::name), at)
        {
            self.settings.theme = Theme::ALL[i];
        }
        let rect = setting_row(
            ui,
            "Keep playing when closed",
            &format!(
                "Closing the window leaves the music on, with an icon in the {TRAY_PLACE}. \
                 {COMMAND_KEY}+Q quits."
            ),
            TOGGLE_WIDTH,
        );
        if self.toggle(
            ui,
            "tray",
            pos2(rect.right() - 19.0, rect.center().y),
            self.settings.tray,
            "Keep playing when closed",
        ) {
            self.settings.tray ^= true;
        }
        self.login_setting(ui);
        let about = "Asks GitHub once an hour, and tells you what's new.";
        let rect = setting_row(ui, "Look for new versions", about, TOGGLE_WIDTH);
        let at = pos2(rect.right() - 19.0, rect.center().y);
        let is_on = self.settings.look_for_updates;
        if self.toggle(ui, "updates", at, is_on, "Look for new versions") {
            self.settings.look_for_updates ^= true;
        }
        let about = "Press ? to see them from any page.";
        let rect = setting_row(ui, "Keyboard shortcuts", about, SETTING_BUTTON_WIDTH);
        if self
            .pill(ui, "shortcuts", rect, None, "Show", false)
            .clicked()
        {
            self.open_shortcuts(ui.ctx());
        }
    }

    fn connection_settings(&mut self, ui: &mut Ui) {
        section_title(ui, "Connections");
        let state = match &self.status {
            Status::NeedsKey => "Needs a key.".into(),
            Status::Downloading(p) => format!("Downloading, {:.0}%.", p * 100.0),
            Status::Starting => "Starting.".into(),
            Status::Pairing(_) => "Waiting for you to connect it in Spotify.".into(),
            Status::Ready => "Connected.".into(),
            Status::Restarting => "Restarting.".into(),
            Status::Failed(why) => why.clone(),
        };
        let rect = setting_row(ui, "Spotify Soloist", &state, SETTING_BUTTON_WIDTH);
        if self
            .pill(ui, "new-key", rect, None, "Change key", false)
            .clicked()
        {
            self.setup_hidden = false;
            self.changing_key = true;
        }
        let who = self
            .account
            .as_ref()
            .map(|a| a.name.clone())
            .unwrap_or_default();
        let rect = setting_row(ui, "Spotify account", &who, SETTING_BUTTON_WIDTH);
        if self
            .pill(ui, "out", rect, None, "Sign out", false)
            .clicked()
        {
            self.settings.recent_searches.clear();
            self.save_settings();
            self.send(Ask::SignOut);
        }
    }

    fn record_settings(&mut self, ui: &mut Ui) {
        let rect = setting_row(
            ui,
            "Record colour",
            "Black, or made from the album's cover.",
            CHOICE_WIDTH,
        );
        self.wax_color_choice(ui, rect);

        let inner = ui.available_width() - PAGE_PADDING * 2.0 - 40.0;
        let rect = allocate_space(ui, record::swatches_height(inner) + 68.0);
        let card = Rect::from_min_max(
            rect.min + vec2(PAGE_PADDING, 0.0),
            rect.max - vec2(PAGE_PADDING, 6.0),
        );
        ui.painter().rect_filled(card, 16.0, row_fill());
        let title = format!("Finish: {}", self.settings.finish.name());
        text_line(
            ui,
            card.min + vec2(20.0, 24.0),
            Align2::LEFT_CENTER,
            inner,
            &title,
            medium(13.5),
            fg(),
        );
        let area = Rect::from_min_size(card.min + vec2(20.0, 44.0), vec2(inner, 0.0));
        self.finish_swatches(ui, area);
    }
}

/// Returns the area for the row's control, which goes below the text when there is no room beside
/// it.
fn setting_row(ui: &mut Ui, name: &str, about: &str, control: f32) -> Rect {
    const CONTROL_HEIGHT: f32 = 32.0;
    let inner = ui.available_width() - PAGE_PADDING * 2.0 - 40.0;
    let beside = inner - control - 20.0;
    let stacked = beside < 230.0;
    let text_width = if stacked {
        inner
    } else {
        beside.min((inner * 0.44).max(300.0))
    };
    let galley = ui
        .painter()
        .layout(about.to_owned(), regular(12.0), dim(), text_width);
    let text_height = 21.0 + galley.size().y;
    let stacking =
        ui.ctx()
            .animate_bool_with_time(Id::unique(("stacked", name)), stacked, REFLOW_TIME);
    let below = (CONTROL_HEIGHT + 12.0) * stacking;
    let height = (text_height + below + 24.0).max(66.0);

    let rect = allocate_space(ui, height + 6.0);
    let card = Rect::from_min_size(
        rect.min + vec2(PAGE_PADDING, 0.0),
        vec2(inner + 40.0, height),
    );
    ui.painter().rect_filled(card, 16.0, row_fill());
    let text = card.min + vec2(20.0, (height - text_height - below) / 2.0);
    text_line(
        ui,
        text + vec2(0.0, 9.0),
        Align2::LEFT_CENTER,
        text_width,
        name,
        medium(13.5),
        fg(),
    );
    ui.painter().galley(text + vec2(0.0, 21.0), galley, dim());
    let size = vec2(control.min(inner), CONTROL_HEIGHT);
    let right = pos2(card.right() - 20.0, card.center().y);
    let beside = Align2::RIGHT_CENTER.anchor_size(right, size);
    let under = Rect::from_min_size(text + vec2(0.0, text_height + 12.0), size);
    lerp_rect(beside, under, stacking)
}
