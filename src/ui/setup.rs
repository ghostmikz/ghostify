//! Signing in, and connecting the player.
use super::*;
use crate::spotify;

impl App {
    pub fn sign_in(&mut self, ui: &mut Ui, window: Rect) {
        let center = window.center();
        let mut y = center.y - 220.0;
        self.icons.paint(ui.painter(), Icon::Ghost, pos2(center.x, y + 20.0), 92.0, fg());
        y += 96.0;
        line(ui, pos2(center.x, y), Align2::CENTER_CENTER, 500.0, "Ghostly", heavy(34.0), fg());
        y += 44.0;
        if self.signing_in {
            line(ui, pos2(center.x, y + 20.0), Align2::CENTER_CENTER, 500.0, "Finish signing in in your browser.", medium(15.0), dim());
            if self.pill(ui, "retry", Rect::from_center_size(pos2(center.x, y + 74.0), vec2(200.0, 44.0)), None, "Start over", false).clicked() { self.signing_in = false; }
            return;
        }
        line(ui, pos2(center.x, y), Align2::CENTER_CENTER, 560.0, "Paste the Client ID of your Spotify app.", medium(15.0), fg());
        line(ui, pos2(center.x, y + 23.0), Align2::CENTER_CENTER, 560.0, "If you use Spotifast, the one you made for it works here too.", regular(13.5), dim());
        y += 66.0;
        let mut id = std::mem::take(&mut self.client_id);
        let field = self.field(ui, Rect::from_center_size(pos2(center.x, y), vec2(380.0, 46.0)), &mut id, "Client ID", false);
        self.client_id = id;
        y += 60.0;
        let go = self.pill(ui, "sign-in", Rect::from_center_size(pos2(center.x, y), vec2(380.0, 46.0)), None, "Sign in with Spotify", true).clicked();
        if go || field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
            let id = self.client_id.trim().to_lowercase();
            if spotify::valid_client_id(&id) {
                self.settings.client_id = id.clone();
                self.save();
                self.problem = None;
                self.signing_in = true;
                self.ask(Ask::SignIn(id));
            } else { self.problem = Some("A Client ID is 32 letters and numbers. Copy it from your app's page.".into()); }
        }
        y += 44.0;
        if let Some(problem) = &self.problem {
            let galley = ui.painter().layout(problem.clone(), medium(13.5), ACCENT, 460.0);
            ui.painter().galley(pos2(center.x - galley.size().x / 2.0, y - 8.0), galley, ACCENT);
            y += 40.0;
        }
        y += 12.0;
        line(ui, pos2(center.x, y), Align2::CENTER_CENTER, 600.0, &format!("No app yet? Create one with the redirect address {}", spotify::REDIRECT), regular(12.5), dim());
        if self.pill(ui, "dashboard", Rect::from_center_size(pos2(center.x, y + 36.0), vec2(230.0, 38.0)), None, "Open Spotify's dashboard", false).clicked() { spotify::open("https://developer.spotify.com/dashboard"); }
    }

    /// A card over the page while the player still needs something from you.
    pub fn player_setup(&mut self, ui: &mut Ui, area: Rect) {
        let status = if self.changing_key { Status::NeedsKey } else { self.status.clone() };
        let step = match &status {
            Status::NeedsKey => 0,
            Status::Downloading(_) => 1,
            Status::Pairing(_) => 2,
            Status::Failed(_) if self.route.is_none() => 3,
            _ => return,
        };
        if self.setup_hidden || self.core.is_none() && !self.demo_mode { return; }
        let size = vec2(460.0, if step == 0 { 236.0 } else { 206.0 });
        let card = Rect::from_center_size(area.center() - vec2(0.0, 30.0), size);
        egui::Area::new(Id::unique("setup")).order(egui::Order::Middle).fixed_pos(card.min).show(&ui.ctx().clone(), |ui| {
            ui.allocate_rect(card, Sense::click());
            ui.painter().add(egui::Shadow { offset: [0, 12], blur: 60, spread: 6, color: Color32::from_black_alpha(if light() { 60 } else { 190 }) }.as_shape(card, 22));
            ui.painter().rect(card, 22.0, card_fill(), Stroke::new(1.0, border()), StrokeKind::Inside);
            if self.icon_button(ui, "later", Icon::Close, card.right_top() + vec2(-26.0, 26.0), 15.0, dim(), "Not now").clicked() { self.setup_hidden = true; self.changing_key = false; }
            let x = card.left() + 28.0;
            let width = card.width() - 56.0;
            let mut y = card.top() + 38.0;
            let words = |ui: &Ui, y: f32, text: &str| {
                let galley = ui.painter().layout(text.to_owned(), regular(14.0), mild(), width);
                let bottom = y + galley.size().y;
                ui.painter().galley(pos2(x, y), galley, fg());
                bottom
            };
            match status {
                Status::NeedsKey => {
                    line(ui, pos2(x, y), Align2::LEFT_CENTER, width - 30.0, "Set up the player", bold(20.0), fg());
                    y = words(ui, y + 22.0, "Ghostly plays through Soloist, Spotify's own player. Get your free key from Spotify and paste it here. It needs Premium.") + 16.0;
                    let mut key = std::mem::take(&mut self.key);
                    self.field(ui, Rect::from_min_size(pos2(x, y), vec2(width, 44.0)), &mut key, "Soloist key", true);
                    self.key = key;
                    y += 58.0;
                    if self.pill(ui, "get-key", Rect::from_min_size(pos2(x, y), vec2(width / 2.0 - 5.0, 42.0)), None, "Get a key", false).clicked() { spotify::open("https://developer.spotify.com/dashboard/soloist"); }
                    let label = if self.key_sent { "One moment" } else { "Continue" };
                    if self.pill(ui, "use-key", Rect::from_min_size(pos2(x + width / 2.0 + 5.0, y), vec2(width / 2.0 - 5.0, 42.0)), None, label, true).clicked() && !self.key_sent && !self.key.trim().is_empty() {
                        self.key_sent = true;
                        self.cmd(Cmd::SetKey(self.key.trim().to_owned()));
                    }
                }
                Status::Downloading(part) => {
                    line(ui, pos2(x, y), Align2::LEFT_CENTER, width - 30.0, "Getting the player", bold(20.0), fg());
                    y = words(ui, y + 22.0, "Downloading Soloist from Spotify. This happens once.") + 34.0;
                    let bar = Rect::from_min_size(pos2(x, y), vec2(width, 8.0));
                    ui.painter().rect_filled(bar, 4.0, veil(0.15));
                    ui.painter().rect_filled(Rect::from_min_size(bar.min, vec2((width * part).max(8.0), 8.0)), 4.0, fg());
                }
                Status::Pairing(name) => {
                    line(ui, pos2(x, y), Align2::LEFT_CENTER, width - 30.0, "Connect it once", bold(20.0), fg());
                    y = words(ui, y + 22.0, "Open the Spotify app on this computer or your phone, on the same Wi-Fi. Play any song, open the list of devices, and choose:") + 18.0;
                    let chip = Rect::from_min_size(pos2(x, y), vec2(width, 48.0));
                    ui.painter().rect_filled(chip, 14.0, card_high());
                    line(ui, chip.center(), Align2::CENTER_CENTER, width - 30.0, &name, bold(16.0), fg());
                }
                Status::Failed(why) => {
                    line(ui, pos2(x, y), Align2::LEFT_CENTER, width - 30.0, "The player stopped", bold(20.0), fg());
                    let app = crate::backup::command().is_some();
                    words(ui, y + 22.0, &format!("{why} {}", if app { "Ghostly can play through Spotify's own app until it works again." } else { "If you install Spotify's own app, Ghostly can play through that instead." }));
                    let y = card.bottom() - 66.0;
                    if self.pill(ui, "again", Rect::from_min_size(pos2(x, y), vec2(width / 2.0 - 5.0, 42.0)), None, "Try again", false).clicked() { self.cmd(Cmd::Retry); }
                    if app && self.pill(ui, "backup", Rect::from_min_size(pos2(x + width / 2.0 + 5.0, y), vec2(width / 2.0 - 5.0, 42.0)), None, "Use Spotify's app", true).clicked() {
                        self.ask(Ask::Backup);
                        self.setup_hidden = true;
                    }
                }
                _ => {}
            }
        });
    }
}
