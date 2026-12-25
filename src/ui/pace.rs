//! How often a window draws while something in it keeps moving.
use super::*;
use eframe::egui_glow;
use std::sync::mpsc;

const HALF_RATE: Duration = Duration::from_millis(33);
const QUARTER_RATE: Duration = Duration::from_millis(66);
/// The big window wakes the mini player after a slide. This is for when it is hidden before that.
const LONGEST_REST: Duration = Duration::from_millis(500);
const BEAT: Duration = Duration::from_micros(1_000_000 / 30);
const DRAGGED_BEAT: Duration = Duration::from_micros(1_000_000 / 24);
/// For the other window during a drag. Drawing it holds up the dragged one as well.
const BEAT_BESIDE_DRAG: Duration = Duration::from_micros(1_000_000 / 12);

/// Redraw rate while music plays. Small things run at a lower rate to save battery.
#[derive(Clone, Copy)]
pub enum FrameRate {
    Full,
    Half,
    /// For what moves less than a pixel between two frames even so.
    Quarter,
}

impl FrameRate {
    /// The rate for big things. In the strip, everything is small.
    pub fn of_window(ctx: &egui::Context) -> Self {
        let is_strip = ctx.viewport_id() == mini_viewport_id()
            && MiniShape::for_size(ctx.content_rect().size()) == MiniShape::Strip;
        if is_strip { Self::Half } else { Self::Full }
    }
}

/// Wakes every window from a thread of its own, because the timer of the window library stands
/// still while Windows drags a window.
#[derive(Default)]
pub struct Pacer(HashMap<ViewportId, Beat>);

impl Pacer {
    /// Asks for one more frame of this window. Asking again before it comes changes nothing.
    fn request_frame(&mut self, ctx: &egui::Context, interval: Duration) {
        let window = ctx.viewport_id();
        let beat = self.0.entry(window).or_insert_with(|| Beat::new(window));
        let now = Instant::now();
        if beat.next_at > now {
            return;
        }
        beat.next_at = next_beat(beat.next_at, now, interval);
        let _ = beat.alarm.send((beat.next_at, ctx.clone()));
    }
}

struct Beat {
    next_at: Instant,
    alarm: mpsc::Sender<(Instant, egui::Context)>,
}

impl Beat {
    fn new(window: ViewportId) -> Self {
        let (alarm, alarms) = mpsc::channel::<(Instant, egui::Context)>();
        std::thread::spawn(move || {
            for (at, ctx) in alarms {
                std::thread::sleep(at.saturating_duration_since(Instant::now()));
                // Without any delay, egui would draw two frames.
                ctx.request_repaint_after_for(Duration::from_nanos(1), window);
            }
        });
        Self {
            next_at: Instant::now(),
            alarm,
        }
    }
}

impl App {
    /// Asks for the next frame of something that keeps moving.
    pub fn request_next_frame(&mut self, ctx: &egui::Context, rate: FrameRate) {
        if ctx.viewport_id() != ViewportId::ROOT && self.is_player_sliding() {
            // Each frame of the mini player would hold up one of the slide.
            return ctx.request_repaint_after(LONGEST_REST);
        }
        if platform::DRAWING_HOLDS_UP_DRAGGING {
            let mut interval = self.beat_length(ctx);
            if let FrameRate::Quarter = rate {
                interval = interval.max(QUARTER_RATE);
            }
            return self.pacer.request_frame(ctx, interval);
        }
        match rate {
            FrameRate::Full => ctx.request_repaint(),
            FrameRate::Half => ctx.request_repaint_after(HALF_RATE),
            FrameRate::Quarter => ctx.request_repaint_after(QUARTER_RATE),
        }
    }

    /// A window hidden halfway draws no more frames, so an old one doesn't count.
    pub fn is_player_sliding(&self) -> bool {
        self.slid_at
            .is_some_and(|at| at.elapsed() < Duration::from_millis(100))
    }

    fn beat_length(&mut self, ctx: &egui::Context) -> Duration {
        match self.current_drag(ctx) {
            None => BEAT,
            Some(window) if window == ctx.viewport_id() => DRAGGED_BEAT,
            Some(_) => BEAT_BESIDE_DRAG,
        }
    }

    /// Forgets the drag once the button is up.
    fn current_drag(&mut self, ctx: &egui::Context) -> Option<ViewportId> {
        self.dragged_window
            .take_if(|window| !ctx.input_for(*window, |i| i.pointer.primary_down()));
        self.dragged_window
    }

    /// Waiting for the screen after each drawing would hold up the dragged window as well.
    pub fn stop_waiting_during_drag(&mut self, ui: &Ui) {
        let waits = self.current_drag(ui.ctx()).is_none();
        if !platform::DRAWING_HOLDS_UP_DRAGGING {
            return;
        }
        let window = ui.ctx().viewport_id();
        if waits && !self.windows_not_waiting.remove(&window) {
            return;
        }
        if !waits {
            self.windows_not_waiting.insert(window);
        }
        // Only while a window is painted is it certain that the setting reaches that window.
        ui.painter().add(egui::PaintCallback {
            rect: ui.max_rect(),
            callback: Arc::new(egui_glow::CallbackFn::new(move |_, _| {
                platform::wait_for_screen(waits);
            })),
        });
    }
}

/// Counts from the last beat, so that a late frame doesn't delay all that follow.
fn next_beat(last: Instant, now: Instant, interval: Duration) -> Instant {
    let next = last + interval;
    if next > now { next } else { now + interval }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_gets_one_frame_per_beat_and_leaves_the_other_window_alone() {
        let ctx = egui::Context::default();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let seen = requests.clone();
        ctx.set_request_repaint_callback(move |info| {
            seen.lock().unwrap().push((info.viewport_id, info.delay));
        });
        let mut pacer = Pacer::default();
        let asked_at = Instant::now();
        for _ in 0..3 {
            pacer.request_frame(&ctx, BEAT);
        }
        assert!(requests.lock().unwrap().is_empty());
        while requests.lock().unwrap().is_empty() {
            assert!(asked_at.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(asked_at.elapsed() >= BEAT);
        std::thread::sleep(BEAT * 3);
        assert_eq!(
            *requests.lock().unwrap(),
            [(ViewportId::ROOT, Duration::from_nanos(1))]
        );
    }

    #[test]
    fn a_late_frame_keeps_the_beat_and_a_long_pause_starts_a_new_one() {
        let last = Instant::now();
        let ms = Duration::from_millis;
        assert_eq!(next_beat(last, last + ms(10), ms(33)), last + ms(33));
        assert_eq!(next_beat(last, last + ms(500), ms(33)), last + ms(533));
    }
}
