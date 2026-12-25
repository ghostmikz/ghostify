//! Sign-in and player setup screens.
use super::*;
use crate::spotify;
use eframe::egui::Pos2;

impl App {
    pub fn sign_in(&mut self, ui: &mut Ui, window: Rect) {
        let center = window.center();
        let mut y = center.y - 220.0;
        self.logo(ui, pos2(center.x, y + 20.0), 101.0);
        y += 96.0;
        text_line(
            ui,
            pos2(center.x, y),
            Align2::CENTER_CENTER,
            500.0,
            "Ghostify",
            heavy(34.0),
            fg(),
        );
        y += 44.0;
        if self.signing_in {
            self.waiting_for_browser(ui, pos2(center.x, y));
            return;
        }
        text_line(
            ui,
            pos2(center.x, y),
            Align2::CENTER_CENTER,
            560.0,
            "Paste the Client ID of your Spotify app.",
            medium(15.0),
            fg(),
        );
        text_line(
            ui,
            pos2(center.x, y + 23.0),
            Align2::CENTER_CENTER,
            560.0,
            "If you use Spotifast, the one you made for it works here too.",
            regular(13.5),
            dim(),
        );
        y += 66.0;
        let mut id = std::mem::take(&mut self.client_id);
        let field = self.text_field(
            ui,
            Rect::from_center_size(pos2(center.x, y), vec2(380.0, 46.0)),
            &mut id,
            "Client ID",
            false,
        );
        self.client_id = id;
        y += 60.0;
        let go = self
            .pill(
                ui,
                "sign-in",
                Rect::from_center_size(pos2(center.x, y), vec2(380.0, 46.0)),
                None,
                "Sign in with Spotify",
                true,
            )
            .clicked();
        if go || field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
            self.submit_client_id();
        }
        y += 44.0;
        if let Some(problem) = &self.sign_in_error {
            let galley = ui
                .painter()
                .layout(problem.clone(), medium(13.5), ACCENT, 460.0);
            ui.painter().galley(
                pos2(center.x - galley.size().x / 2.0, y - 8.0),
                galley,
                ACCENT,
            );
            y += 40.0;
        }
        y += 12.0;
        self.dashboard_hint(ui, pos2(center.x, y));
    }

    fn waiting_for_browser(&mut self, ui: &mut Ui, at: Pos2) {
        text_line(
            ui,
            pos2(at.x, at.y + 20.0),
            Align2::CENTER_CENTER,
            500.0,
            self.sign_in_delay
                .as_deref()
                .unwrap_or("Finish signing in in your browser."),
            medium(15.0),
            dim(),
        );
        if self
            .pill(
                ui,
                "retry",
                Rect::from_center_size(pos2(at.x, at.y + 74.0), vec2(200.0, 44.0)),
                None,
                "Start over",
                false,
            )
            .clicked()
        {
            self.signing_in = false;
            self.sign_in_delay = None;
        }
    }

    fn submit_client_id(&mut self) {
        let id = self.client_id.trim().to_lowercase();
        if spotify::is_valid_client_id(&id) {
            self.settings.client_id = id.clone();
            self.save_settings();
            self.sign_in_error = None;
            self.sign_in_delay = None;
            self.signing_in = true;
            self.send(Ask::SignIn(id));
        } else {
            self.sign_in_error =
                Some("A Client ID is 32 letters and numbers. Copy it from your app's page.".into());
        }
    }

    fn dashboard_hint(&mut self, ui: &mut Ui, at: Pos2) {
        text_line(
            ui,
            at,
            Align2::CENTER_CENTER,
            600.0,
            &format!(
                "No app yet? Create one with the redirect address {}",
                spotify::REDIRECT
            ),
            regular(12.5),
            dim(),
        );
        if self
            .pill(
                ui,
                "dashboard",
                Rect::from_center_size(pos2(at.x, at.y + 36.0), vec2(230.0, 38.0)),
                None,
                "Open Spotify's dashboard",
                false,
            )
            .clicked()
        {
            spotify::open_in_browser("https://developer.spotify.com/dashboard");
        }
    }

    pub fn player_setup(&mut self, ui: &mut Ui, area: Rect) {
        let status = if self.changing_key {
            Status::NeedsKey
        } else {
            self.status.clone()
        };
        let step = match &status {
            Status::NeedsKey => 0,
            Status::Downloading(_) => 1,
            Status::Pairing(_) => 2,
            Status::Failed(_) if self.route.is_none() => 3,
            _ => return,
        };
        if self.setup_hidden || self.core.is_none() && !self.demo_mode {
            return;
        }
        let size = vec2(460.0, if step == 0 { 236.0 } else { 206.0 });
        let card = Rect::from_center_size(area.center() - vec2(0.0, 30.0), size);
        egui::Area::new(Id::unique("setup"))
            .order(egui::Order::Middle)
            .fixed_pos(card.min)
            .show(&ui.ctx().clone(), |ui| self.setup_card(ui, card, status));
    }

    fn setup_card(&mut self, ui: &mut Ui, card: Rect, status: Status) {
        ui.allocate_rect(card, Sense::click());
        let shadow = egui::Shadow {
            offset: [0, 12],
            blur: 60,
            spread: 6,
            color: Color32::from_black_alpha(if is_light() { 60 } else { 190 }),
        };
        ui.painter().add(shadow.as_shape(card, 22));
        ui.painter().rect(
            card,
            22.0,
            card_fill(),
            Stroke::new(1.0, border()),
            StrokeKind::Inside,
        );
        let close_at = card.right_top() + vec2(-26.0, 26.0);
        if self
            .icon_button(ui, "later", Icon::Close, close_at, 15.0, dim(), "Not now")
            .clicked()
        {
            self.setup_hidden = true;
            self.changing_key = false;
        }
        let body = Rect::from_min_max(card.min + vec2(28.0, 38.0), card.max - vec2(28.0, 0.0));
        match status {
            Status::NeedsKey => self.key_step(ui, body),
            Status::Downloading(progress) => download_step(ui, body, progress),
            Status::Pairing(device) => pairing_step(ui, body, &device),
            Status::Failed(reason) => self.failed_step(ui, body, &reason),
            _ => {}
        }
    }

    fn key_step(&mut self, ui: &mut Ui, body: Rect) {
        let y = step_text(
            ui,
            body,
            "Set up the player",
            "Ghostify plays through Soloist, Spotify's own player. Get your free key from Spotify \
             and paste it here. It needs Premium.",
        ) + 16.0;
        let field = Rect::from_min_size(pos2(body.left(), y), vec2(body.width(), 44.0));
        let mut key = std::mem::take(&mut self.player_key);
        self.text_field(ui, field, &mut key, "Soloist key", true);
        self.player_key = key;

        let (left, right) = button_pair(body, y + 58.0);
        if self
            .pill(ui, "get-key", left, None, "Get a key", false)
            .clicked()
        {
            spotify::open_in_browser("https://developer.spotify.com/dashboard/soloist");
        }
        let label = if self.key_sent {
            "One moment"
        } else {
            "Continue"
        };
        let submitted = self.pill(ui, "use-key", right, None, label, true).clicked();
        let key = self.player_key.trim().to_owned();
        if submitted && !self.key_sent && !key.is_empty() {
            self.key_sent = true;
            self.send_command(Cmd::SetKey(key));
        }
    }

    fn failed_step(&mut self, ui: &mut Ui, body: Rect, reason: &str) {
        let has_spotify = crate::platform::spotify_app::is_installed();
        let advice = if has_spotify {
            "Ghostify can play through Spotify's own app until it works again."
        } else {
            "If you install Spotify's own app, Ghostify can play through that instead."
        };
        step_text(
            ui,
            body,
            "The player stopped",
            &format!("{reason} {advice}"),
        );
        let (left, right) = button_pair(body, body.bottom() - 66.0);
        if self
            .pill(ui, "again", left, None, "Try again", false)
            .clicked()
        {
            self.send_command(Cmd::Retry);
        }
        if has_spotify
            && self
                .pill(ui, "backup", right, None, "Use Spotify's app", true)
                .clicked()
        {
            self.send(Ask::OpenBackupPlayer);
            self.setup_hidden = true;
        }
    }
}

fn download_step(ui: &Ui, body: Rect, progress: f32) {
    let y = step_text(
        ui,
        body,
        "Getting the player",
        "Downloading Soloist from Spotify. This happens once.",
    ) + 34.0;
    let track = Rect::from_min_size(pos2(body.left(), y), vec2(body.width(), 8.0));
    let filled = Rect::from_min_size(track.min, vec2((body.width() * progress).max(8.0), 8.0));
    ui.painter().rect_filled(track, 4.0, overlay(0.15));
    ui.painter().rect_filled(filled, 4.0, fg());
}

fn pairing_step(ui: &Ui, body: Rect, device: &str) {
    let y = step_text(
        ui,
        body,
        "Connect it once",
        "Open the Spotify app on this computer or your phone, on the same Wi-Fi. Play any song, \
         open the list of devices, and choose:",
    ) + 18.0;
    let chip = Rect::from_min_size(pos2(body.left(), y), vec2(body.width(), 48.0));
    ui.painter().rect_filled(chip, 14.0, card_high());
    text_line(
        ui,
        chip.center(),
        Align2::CENTER_CENTER,
        body.width() - 30.0,
        device,
        bold(16.0),
        fg(),
    );
}

/// Returns the bottom of the text.
fn step_text(ui: &Ui, body: Rect, title: &str, text: &str) -> f32 {
    text_line(
        ui,
        body.min,
        Align2::LEFT_CENTER,
        body.width() - 30.0,
        title,
        bold(20.0),
        fg(),
    );
    let at = body.min + vec2(0.0, 22.0);
    let galley = ui
        .painter()
        .layout(text.to_owned(), regular(14.0), mild(), body.width());
    let bottom = at.y + galley.size().y;
    ui.painter().galley(at, galley, fg());
    bottom
}

fn button_pair(body: Rect, top: f32) -> (Rect, Rect) {
    let size = vec2(body.width() / 2.0 - 5.0, 42.0);
    (
        Rect::from_min_size(pos2(body.left(), top), size),
        Rect::from_min_size(pos2(body.center().x + 5.0, top), size),
    )
}
