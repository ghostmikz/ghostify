//! The big window, with everything around its page.
use super::*;

/// A big window that misses more draws in a row than this, in about a second, isn't on the screen.
pub const MISSED_DRAWS_ALLOWED: u32 = 2;

impl App {
    pub fn set_fullscreen(&mut self, ctx: &egui::Context, on: bool) {
        self.fullscreen = on;
        ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Fullscreen(on));
    }

    pub fn window_sizes(&self) -> Sizes {
        self.settings.sizes
    }

    /// Saves once resizing has stopped.
    pub fn remember_sizes(&mut self, ctx: &egui::Context, sizes: Sizes) {
        if sizes != self.settings.sizes {
            self.settings.sizes = sizes;
            self.resized_at = Some(Instant::now());
        }
        let Some(at) = self.resized_at else { return };
        if at.elapsed() > Duration::from_millis(600) {
            self.resized_at = None;
            self.save_settings();
        } else {
            ctx.request_repaint_after(Duration::from_millis(650));
        }
    }

    pub fn apply_theme(&mut self, ctx: &egui::Context) {
        let light = match self.settings.theme {
            Theme::System => platform::DESKTOP_IS_LIGHT.load(Ordering::Relaxed),
            theme => theme == Theme::Light,
        };
        if self.applied_theme == Some(light) {
            return;
        }
        self.applied_theme = Some(light);
        theme::LIGHT.store(light, Ordering::Relaxed);
        theme::style(ctx);
        ctx.request_repaint_of(ViewportId::ROOT);
        if self.mini {
            ctx.request_repaint_of(mini_viewport_id());
        }
    }

    pub fn show_big_window(&mut self, ctx: &egui::Context) {
        self.big_closed_at = None;
        self.big_frames_wanted = 3;
        self.passes_without_drawing = 0;
        ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Focus);
        ctx.request_repaint_of(ViewportId::ROOT);
    }

    /// Wayland ignores requests to bring a minimized window back, so open a new one instead.
    pub fn replace_stuck_window(&mut self, ctx: &egui::Context) {
        self.passes_without_drawing += 1;
        if self.big_frames_wanted == 0 || self.can_unminimize || self.reopening {
            return;
        }
        if self.is_big_window_unseen() {
            self.reopening = true;
            ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Close);
        }
        ctx.request_repaint_after_for(Duration::from_millis(50), ViewportId::ROOT);
    }

    pub fn corner_radius(&self, ctx: &egui::Context) -> u8 {
        if fills_screen(ctx) {
            0
        } else {
            platform::WINDOW_CORNER_RADIUS
        }
    }

    /// Drag to move, double-click to maximize.
    pub fn title_bar(&mut self, ui: &mut Ui, window: Rect, grows: bool, high: f32) {
        let bar = Rect::from_min_size(window.min, vec2(window.width(), high));
        // Tab skips it, because the keyboard can't do anything with it.
        let sense = Sense::CLICK | Sense::DRAG;
        let response = ui.interact(bar, ui.scope_id().with("title"), sense);
        if response.drag_started_by(egui::PointerButton::Primary) {
            self.dragged_window = Some(ui.ctx().viewport_id());
            ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
        }
        if response.double_clicked() && grows {
            let max = ui.input(|i| i.viewport().maximized.unwrap_or(false));
            ui.ctx().send_viewport_cmd(ViewportCommand::Maximized(!max));
        }
    }

    fn window_buttons(&mut self, ui: &mut Ui, window: Rect) {
        let y = window.top() + 26.0;
        let x = window.right() - 26.0;
        let color = if self.player_open && !self.queue_open {
            white(0.72)
        } else {
            dim()
        };
        if self
            .icon_button(ui, "close", Icon::Close, pos2(x, y), 14.0, color, "Close")
            .clicked()
        {
            ui.ctx().send_viewport_cmd(ViewportCommand::Close);
        }
        if self
            .icon_button(
                ui,
                "max",
                Icon::Max,
                pos2(x - 32.0, y),
                14.0,
                color,
                "Maximize",
            )
            .clicked()
        {
            let max = ui.input(|i| i.viewport().maximized.unwrap_or(false));
            ui.ctx().send_viewport_cmd(ViewportCommand::Maximized(!max));
        }
        if self
            .icon_button(
                ui,
                "min",
                Icon::Min,
                pos2(x - 64.0, y),
                14.0,
                color,
                "Minimize",
            )
            .clicked()
        {
            ui.ctx().send_viewport_cmd(ViewportCommand::Minimized(true));
        }
    }

    pub fn handle_resize_edges(&mut self, ui: &Ui, window: Rect) {
        use egui::ResizeDirection as D;
        if platform::WINDOW_RESIZES_ITSELF || fills_screen(ui.ctx()) {
            return;
        }
        let Some(p) = ui.input(|i| i.pointer.latest_pos()) else {
            return;
        };
        let near = |a: f32, b: f32| (a - b).abs() < 6.0;
        let (top, bottom, left, right) = (
            near(p.y, window.top()),
            near(p.y, window.bottom()),
            near(p.x, window.left()),
            near(p.x, window.right()),
        );
        let (way, cursor) = match (top, bottom, left, right) {
            (true, _, true, _) => (D::NorthWest, CursorIcon::ResizeNorthWest),
            (true, _, _, true) => (D::NorthEast, CursorIcon::ResizeNorthEast),
            (_, true, true, _) => (D::SouthWest, CursorIcon::ResizeSouthWest),
            (_, true, _, true) => (D::SouthEast, CursorIcon::ResizeSouthEast),
            (true, ..) => (D::North, CursorIcon::ResizeNorth),
            (_, true, ..) => (D::South, CursorIcon::ResizeSouth),
            (_, _, true, _) => (D::West, CursorIcon::ResizeWest),
            (_, _, _, true) => (D::East, CursorIcon::ResizeEast),
            _ => return,
        };
        ui.ctx().set_cursor_icon(cursor);
        if ui.input(|i| i.pointer.primary_pressed()) {
            self.dragged_window = Some(ui.ctx().viewport_id());
            ui.ctx()
                .send_viewport_cmd(ViewportCommand::BeginResize(way));
        }
    }

    /// Redraws continuously only while something moves. `pace` is `None` when nobody can see it.
    pub fn schedule_repaint(&mut self, ctx: &egui::Context, pace: Option<FrameRate>) {
        let dt = self.last_frame.elapsed().as_secs_f32().min(0.1);
        self.last_frame = Instant::now();
        let on = self.settings.visualizer != Visualizer::Off;
        if let Some(core) = &self.core {
            core.audio_tap.set_watched(on && self.playback.playing);
        }
        // A hidden mini player isn't redrawn, so finish closing it here.
        if self
            .mini_closing_at
            .is_some_and(|at| at.elapsed() > Duration::from_millis(350))
        {
            self.update_mini_closing(ctx);
        }
        let playing = self.playback.playing;
        if on && let Some(core) = &self.core {
            let moving = self.analyzer.update(&core.audio_tap, playing, dt);
            if let Some(pace) = pace
                && (playing || moving)
            {
                self.request_next_frame(ctx, pace);
            }
        }
        if playing {
            self.ghost.last_played_at = Instant::now();
            ctx.request_repaint_after(Duration::from_millis(250));
        }
        self.update_backdrop(ctx);
    }

    pub fn draw_main_window(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        self.track_big_window(&ctx);
        self.handle_keys(&ctx);
        self.apply_theme(&ctx);
        let window = ui.max_rect();
        let pace = if self.player_open {
            FrameRate::Full
        } else {
            FrameRate::Half
        };
        self.schedule_repaint(&ctx, has_room(window).then_some(pace));
        if !has_room(window) {
            return;
        }
        self.stop_waiting_during_drag(ui);
        let round = self.corner_radius(&ctx);
        let (max, full) = ctx.input(|i| {
            (
                i.viewport().maximized.unwrap_or(false),
                i.viewport().fullscreen.unwrap_or(false),
            )
        });
        if !full {
            self.remember_sizes(
                &ctx,
                Sizes {
                    main: if max {
                        self.settings.sizes.main
                    } else {
                        window.size().into()
                    },
                    maximized: max,
                    ..self.settings.sizes
                },
            );
        }
        ui.painter().rect_filled(window, round, bg());
        if self.account.is_none() && (self.signed_out || self.settings.client_id.is_empty()) {
            self.title_bar(ui, window, true, TOP_BAR_HEIGHT);
            self.window_buttons(ui, window);
            self.sign_in(ui, window);
        } else {
            self.draw_signed_in(ui, window);
        }
        self.update_drag(&ctx);
        self.show_dialog(&ctx);
        if round > 0 {
            ctx.layer_painter(egui::LayerId::new(
                egui::Order::Foreground,
                Id::unique("frame"),
            ))
            .rect_stroke(
                window,
                round,
                Stroke::new(1.0, overlay(0.09)),
                StrokeKind::Inside,
            );
        }
        outline_focused(&ctx);
        self.toasts(ui, window);
        self.handle_resize_edges(ui, window);
    }

    /// Notices whether the big window is on the screen, and when the user closes it.
    pub fn track_big_window(&mut self, ctx: &egui::Context) {
        self.passes_without_drawing = 0;
        if self.big_frames_wanted > 0 {
            self.big_frames_wanted -= 1;
            ctx.request_repaint();
        }
        if self
            .big_closed_at
            .is_some_and(|at| at.elapsed() > Duration::from_secs(1))
            && ctx.input(|i| i.viewport().focused == Some(true))
        {
            // The user brought it back.
            self.big_closed_at = None;
        }
        // The mini player is a child of this window, so minimize instead of closing.
        if ctx.input(|i| i.viewport().close_requested())
            && !self.quitting
            && !self.reopening
            && self.mini
            && self.stays_in_tray()
        {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
            self.big_closed_at = Some(Instant::now());
        }
    }

    fn draw_signed_in(&mut self, ui: &mut Ui, window: Rect) {
        let ctx = ui.ctx().clone();
        let above = Rect::from_min_max(window.min, window.max - vec2(0.0, PLAYER_BAR_HEIGHT));
        let panel = ctx.animate_bool_with_time_and_easing(
            Id::unique("panel"),
            self.queue_open,
            0.18,
            ease_out,
        ) * QUEUE_PANEL_WIDTH;
        let view = Rect::from_min_max(above.min, above.max - vec2(panel, 0.0));
        let beside_queue = window.width()
            - if self.queue_open {
                QUEUE_PANEL_WIDTH
            } else {
                0.0
            };
        self.lyrics_fit = beside_queue >= LYRICS_MIN_WIDTH;
        let sidebar = sidebar_width(&ctx, view.width());
        let t = motion::animate_opening(&ctx, self.player_open);
        let t = self.demo_morph.unwrap_or(t);
        let was_sliding = self.is_player_sliding();
        self.slid_at = (t > 0.0 && t < 1.0).then(Instant::now);
        if was_sliding && self.slid_at.is_none() && self.mini {
            ctx.request_repaint_of(mini_viewport_id());
        }
        if t < 1.0 {
            self.title_bar(ui, window, true, TOP_BAR_HEIGHT);
            self.sidebar(
                ui,
                Rect::from_min_size(window.min, vec2(sidebar, above.height())),
            );
            let content = Rect::from_min_max(pos2(window.left() + sidebar, window.top()), view.max);
            ui.scope(|ui| {
                ui.set_clip_rect(content.intersect(ui.clip_rect()));
                let width = content.width().max(MIN_PAGE_WIDTH);
                let page = Rect::from_min_size(content.min, vec2(width, content.height()));
                self.show_page(ui, page);
            });
            self.player_setup(ui, content);
        }
        if t < 1.0 {
            self.player_bar(
                ui,
                Rect::from_min_max(pos2(window.left(), above.bottom()), window.max),
            );
        }
        if panel > 0.0 {
            self.queue_panel(
                ui,
                Rect::from_min_max(
                    pos2(above.right() - panel, above.top()),
                    pos2(
                        window.right(),
                        egui::lerp(above.bottom()..=window.bottom(), t),
                    ),
                ),
            );
        }
        if t < 1.0 || panel > 0.0 {
            self.window_buttons(ui, window);
        }
        if t > 0.0 {
            self.draw_open_player(ui, window, panel, t);
        }
    }

    /// `t` goes from 0, the player bar, to 1, the full player.
    fn draw_open_player(&mut self, ui: &mut Ui, window: Rect, panel: f32, t: f32) {
        let view = Rect::from_min_max(window.min, window.max - vec2(panel, 0.0));
        let from = player::bar_rect(Rect::from_min_max(
            pos2(window.left(), window.bottom() - PLAYER_BAR_HEIGHT),
            window.max,
        ));
        // Let clicks through while the player closes.
        egui::Area::new(Id::unique("player"))
            .order(egui::Order::Middle)
            .interactable(self.player_open)
            .fixed_pos(view.min)
            .constrain(false)
            .movable(false)
            .show(&ui.ctx().clone(), |ui| {
                let _cover = on_cover(true);
                ui.set_clip_rect(view);
                ui.allocate_rect(
                    view,
                    if self.player_open {
                        Sense::CLICK | Sense::DRAG
                    } else {
                        Sense::hover()
                    },
                );
                if self.player_open {
                    self.title_bar(ui, view, true, TOP_BAR_HEIGHT);
                } else {
                    ui.disable();
                }
                self.now_playing(ui, view, from, t);
                ui.set_clip_rect(view);
                if self.player_open && panel == 0.0 {
                    self.window_buttons(ui, window);
                }
            });
    }
}

/// Shows which button Enter would press.
pub fn outline_focused(ctx: &egui::Context) {
    if ctx.text_edit_focused() {
        return;
    }
    let focused = ctx.memory(|m| m.focused());
    let Some(rect) = focused
        .and_then(|id| ctx.read_response(id))
        .map(|r| r.interact_rect)
    else {
        return;
    };
    let layer = egui::LayerId::new(egui::Order::Tooltip, Id::unique("focus"));
    let radius = (rect.height() / 2.0).min(12.0);
    ctx.layer_painter(layer).rect_stroke(
        rect,
        radius,
        Stroke::new(2.0, ACCENT),
        StrokeKind::Outside,
    );
}

/// Windows shrinks a minimized window to a stub 27 points high, where nothing fits.
pub fn has_room(window: Rect) -> bool {
    const HIGHEST_STUB: f32 = 40.0;
    window.height() > HIGHEST_STUB
}

fn fills_screen(ctx: &egui::Context) -> bool {
    ctx.input(|i| {
        i.viewport().maximized.unwrap_or(false) || i.viewport().fullscreen.unwrap_or(false)
    })
}
