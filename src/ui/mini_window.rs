//! The window of the mini player: opening, closing and bringing back the big one.
use super::*;

/// The space between a new mini player and the side of the big window.
const MINI_MARGIN: f32 = 20.0;
/// The first frame opens the window, the next two fill it, and the last one shows it.
const MINI_WARM_UP: u32 = 4;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MiniShape {
    Full,
    Cover,
    Strip,
}

impl MiniShape {
    pub fn for_size(size: Vec2) -> Self {
        if size.y < 140.0 && size.x >= 220.0 {
            Self::Strip
        } else if size.x < 240.0 || size.y < 320.0 {
            Self::Cover
        } else {
            Self::Full
        }
    }

    /// The starting size of the next shape in the cycle.
    pub fn next_size(self) -> Vec2 {
        match self {
            Self::Full => vec2(220.0, 220.0),
            Self::Cover => vec2(340.0, 80.0),
            Self::Strip => Sizes::default().mini.into(),
        }
    }
}

impl App {
    pub fn set_mini(&mut self, ctx: &egui::Context, on: bool) {
        if !on {
            if self.mini && !platform::MINI_PLAYER_FADES {
                return self.update_mini_closing(ctx);
            }
            // Play the closing animation first; `update_mini_closing` closes the window.
            if self.mini && self.mini_closing_at.is_none() {
                self.mini_closing_at = Some(Instant::now());
            }
            ctx.request_repaint_of(mini_viewport_id());
            ctx.request_repaint_after_for(Duration::from_millis(400), ViewportId::ROOT);
            return;
        }
        self.mini_closing_at = None;
        self.open_mini(ctx);
        ctx.request_repaint_of(ViewportId::ROOT);
    }

    pub fn open_mini(&mut self, ctx: &egui::Context) {
        if self.mini {
            return;
        }
        self.mini = true;
        self.mini_initial_size = self.settings.sizes.sanitized().mini;
        self.mini_initial_position = self.place_for_mini(ctx);
        self.mini_hidden_frames = if platform::MINI_PLAYER_FADES {
            0
        } else {
            MINI_WARM_UP
        };
        self.mini_lingers = false;
        self.mini_visibility = if platform::MINI_PLAYER_FADES {
            0.0
        } else {
            1.0
        };
        self.mini_frame_at = Instant::now();
        self.mini_alive.store(true, Ordering::Relaxed);
        ctx.request_repaint_of(ViewportId::ROOT);
        self.request_lyrics();
    }

    /// The bottom right of the big window, on desktops that let an app choose.
    pub fn place_for_mini(&self, ctx: &egui::Context) -> Option<Pos2> {
        let window = ctx.input_for(ViewportId::ROOT, |i| {
            let window = i.viewport();
            window.inner_rect.filter(|_| window.minimized != Some(true))
        })?;
        let mut view = window;
        if self.queue_open {
            view.max.x -= QUEUE_PANEL_WIDTH;
        }
        view.max -= vec2(MINI_MARGIN, PLAYER_BAR_HEIGHT);
        let place = view.max - Vec2::from(self.mini_initial_size);
        Some(place.max(window.min))
    }

    pub fn update_mini_closing(&mut self, ctx: &egui::Context) {
        self.mini = false;
        self.mini_hidden_frames = 0;
        self.mini_lingers = !platform::MINI_PLAYER_FADES;
        self.mini_closing_at = None;
        self.mini_alive.store(false, Ordering::Relaxed);
        if self.big_closed_at.take().is_some() {
            // Now both windows are closed.
            ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Close);
        }
        ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::RequestPaintWhileHidden);
        ctx.request_repaint_of(ViewportId::ROOT);
    }

    /// The mini player only goes away when the big window draws, which it can't while minimized.
    fn hide_closed_mini(&self, ctx: &egui::Context) {
        if self.is_big_window_unseen() && !self.reopening {
            ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
        }
        ctx.request_repaint_after(Duration::from_millis(100));
        ctx.request_repaint_of(ViewportId::ROOT);
    }

    pub fn is_big_window_unseen(&self) -> bool {
        self.passes_without_drawing > MISSED_DRAWS_ALLOWED
    }

    pub fn expand_from_mini(&mut self, ctx: &egui::Context) {
        self.set_mini(ctx, false);
        self.player_open = true;
        self.show_big_window(ctx);
        self.request_lyrics();
    }

    /// Windows throws away what a hidden window draws, so open it off the screen first. Otherwise it
    /// would show up blank.
    fn reveal_mini(&mut self, ui: &Ui) {
        if self.mini_hidden_frames == 0 {
            return;
        }
        let is_first = self.mini_hidden_frames == MINI_WARM_UP;
        self.mini_hidden_frames -= 1;
        let is_ready = self.mini_hidden_frames == 0;
        ui.ctx().request_repaint();
        if !is_first && !is_ready {
            return;
        }
        ui.painter().add(egui::PaintCallback {
            rect: ui.max_rect(),
            callback: Arc::new(egui_glow::CallbackFn::new(move |_, _| {
                platform::skip_window_animations();
                platform::keep_off_screen(!is_ready);
            })),
        });
        if is_first {
            ui.ctx().send_viewport_cmd(ViewportCommand::Visible(true));
        } else {
            ui.ctx().request_repaint_of(ViewportId::ROOT);
        }
    }

    pub fn draw_mini_window(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        if ctx.input(|i| i.viewport().close_requested()) {
            self.set_mini(&ctx, false);
        }
        self.receive_news(&ctx);
        self.covers.update(&ctx);
        self.handle_keys(&ctx);
        self.apply_theme(&ctx);
        self.schedule_repaint(&ctx, Some(FrameRate::of_window(&ctx)));
        if !self.mini {
            if !self.mini_lingers || self.is_big_window_unseen() {
                return self.hide_closed_mini(&ctx);
            }
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        let _cover = on_cover(true);
        let window = ui.max_rect();
        if !has_room(window) {
            return;
        }
        self.stop_waiting_during_drag(ui);
        if self.mini_closing_at.is_none() && self.mini_visibility == 1.0 {
            self.remember_sizes(
                &ctx,
                Sizes {
                    mini: window.size().into(),
                    ..self.settings.sizes
                },
            );
        }
        let dt = self.mini_frame_at.elapsed().as_secs_f32().min(0.05);
        self.mini_frame_at = Instant::now();
        let leaving = self.mini_closing_at.is_some();
        self.mini_visibility =
            (self.mini_visibility + if leaving { -dt / 0.18 } else { dt / 0.26 }).clamp(0.0, 1.0);
        if self.mini_visibility > 0.0 && self.mini_visibility < 1.0 {
            ctx.request_repaint();
        }
        if leaving && self.mini_visibility == 0.0 {
            return self.update_mini_closing(&ctx);
        }
        let shape = MiniShape::for_size(window.size());
        // Small shapes have no title bar, so drag them anywhere.
        self.title_bar(
            ui,
            window,
            false,
            if shape == MiniShape::Full {
                TOP_BAR_HEIGHT
            } else {
                window.height()
            },
        );
        let t = ease_out(self.mini_visibility);
        ui.set_opacity(t);
        self.mini_player(
            ui,
            Rect::from_center_size(window.center(), window.size() * egui::lerp(0.88..=1.0, t)),
            shape,
        );
        outline_focused(&ctx);
        self.handle_resize_edges(ui, window);
        self.reveal_mini(ui);
    }
}

pub fn mini_viewport_id() -> ViewportId {
    ViewportId::from_hash_of("mini")
}
