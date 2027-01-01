//! What the tests share.
mod add_to_playlist;
mod dialogs;
mod dragging;
mod keys;
mod loading;
mod lyrics;
mod mini_window;
mod monkey;
mod pages;
mod playback;
mod redrawing;
mod resizing;
mod songs;

use super::*;

struct Bench {
    ctx: egui::Context,
    app: App,
    time: f64,
    root: std::path::PathBuf,
    /// Where the window is on the screen.
    window: Option<Rect>,
    size: Vec2,
    focused: bool,
    next_frame_in: Duration,
    seconds_per_frame: f64,
}

impl Bench {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("ghostify-ui-{:016x}", rand::random::<u64>()));
        let ctx = egui::Context::default();
        let mut app = App::new(&ctx, dirs_in(&root), Settings::default(), false).unwrap();
        app.account = Some(Account {
            id: "me".into(),
            name: "me".into(),
            premium: true,
        });
        app.status = Status::Ready;
        let list = |n: usize, by: &str| Card {
            uri: format!("spotify:playlist:{n}"),
            name: format!("List {n}"),
            subtitle: by.into(),
            version: "v1".into(),
            count: 40,
            ..Default::default()
        };
        app.playlists = vec![list(0, "me"), list(1, "me"), list(2, "somebody")];
        let tracks = (0..40)
            .map(|n| Track {
                uri: format!("spotify:track:{n}"),
                name: format!("Song {n}"),
                duration_ms: 1000,
                ..Default::default()
            })
            .collect();
        app.open_page("spotify:playlist:0");
        app.pages.insert(
            "spotify:playlist:0".into(),
            Content {
                card: list(0, "me"),
                tracks,
                done: true,
                ..Default::default()
            },
        );
        let mut bench = Self {
            ctx,
            app,
            time: 0.0,
            root,
            window: None,
            size: vec2(1200.0, 770.0),
            focused: true,
            next_frame_in: Duration::MAX,
            seconds_per_frame: 0.05,
        };
        bench.settle();
        bench
    }

    fn step(&mut self, events: Vec<egui::Event>) {
        self.draw(events);
    }

    fn shows(&mut self, text: &str) -> bool {
        self.draw(vec![])
            .iter()
            .any(|drawn| matches!(&drawn.shape, egui::Shape::Text(t) if t.galley.text() == text))
    }

    /// The texts that end in dots because they don't fit.
    fn cut_off(&mut self) -> Vec<String> {
        let drawn = self.draw(vec![]);
        let texts = drawn.iter().filter_map(|drawn| match &drawn.shape {
            egui::Shape::Text(t) if t.galley.elided => Some(t.galley.text().to_owned()),
            _ => None,
        });
        texts.collect()
    }

    fn draw(&mut self, events: Vec<egui::Event>) -> Vec<egui::epaint::ClippedShape> {
        self.time += self.seconds_per_frame;
        let mut input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
            time: Some(self.time),
            events,
            focused: self.focused,
            ..Default::default()
        };
        let root = input.viewports.entry(ViewportId::ROOT).or_default();
        root.inner_rect = self.window;
        let app = &mut self.app;
        let mut output = self
            .ctx
            .clone()
            .run_ui(input, |ui| app.draw_main_window(ui));
        output.textures_delta.clear();
        self.next_frame_in = output.viewport_output[&ViewportId::ROOT].repaint_delay;
        output.shapes
    }

    /// Waits for the page transition, which uses real time.
    fn settle(&mut self) {
        self.step(vec![]);
        std::thread::sleep(Duration::from_millis(500));
        for _ in 0..(REFLOW_TIME as f64 / self.seconds_per_frame) as usize + 2 {
            self.step(vec![]);
        }
    }

    fn press(&mut self, key: Key, modifiers: egui::Modifiers) {
        self.step(vec![
            egui::Event::ModifiersChanged(modifiers),
            egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            },
        ]);
    }

    fn button(&mut self, pos: Pos2, pressed: bool) {
        self.step(vec![egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        }]);
    }

    fn drag(&mut self, from: Pos2, to: Pos2) {
        self.step(vec![egui::Event::PointerMoved(from)]);
        self.button(from, true);
        for part in 1..=6 {
            self.step(vec![egui::Event::PointerMoved(
                from.lerp(to, part as f32 / 6.0),
            )]);
        }
        self.button(to, false);
        self.step(vec![]);
    }

    /// Clicks in the middle of what has this ID.
    fn click(&mut self, id: impl std::hash::Hash + std::fmt::Debug) {
        self.click_id(Id::unique(id));
    }

    fn click_id(&mut self, id: Id) {
        let at = self.ctx.read_response(id).unwrap().rect.center();
        self.step(vec![egui::Event::PointerMoved(at)]);
        self.button(at, true);
        self.button(at, false);
    }

    fn asked(&self) -> Vec<Ask> {
        self.app
            .sent_asks
            .take()
            .into_iter()
            .filter(|a| !matches!(a, Ask::Settings(_)))
            .collect()
    }

    fn songs(&self) -> Vec<&str> {
        self.app.pages["spotify:playlist:0"]
            .tracks
            .iter()
            .take(6)
            .map(|t| t.name.trim_start_matches("Song "))
            .collect()
    }
}

impl Drop for Bench {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// A headless window driven by simulated input.
fn dirs_in(root: &std::path::Path) -> Dirs {
    Dirs {
        config: root.join("config"),
        state: root.join("state"),
        cache: root.join("cache"),
    }
}

fn row(n: usize) -> Pos2 {
    pos2(560.0, 346.0 + 52.0 * n as f32)
}

fn list(n: usize) -> Pos2 {
    pos2(120.0, 278.0 + 50.0 * n as f32)
}

/// Where this text is in the window.
fn middle_of(bench: &mut Bench, text: &str) -> Pos2 {
    let drawn = bench.draw(vec![]);
    let place = drawn.iter().find_map(|drawn| match &drawn.shape {
        egui::Shape::Text(t) if t.galley.text() == text => Some(t.visual_bounding_rect().center()),
        _ => None,
    });
    place.unwrap()
}

fn play_a_song(bench: &mut Bench) {
    bench.app.playback.playing = true;
    bench.app.playback.track = Some(Track {
        uri: "spotify:track:1".into(),
        duration_ms: 200_000,
        ..Default::default()
    });
}

fn draw_mini_beside_big(bench: &mut Bench) {
    let mut input = egui::RawInput {
        viewport_id: mini_viewport_id(),
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(340.0, 452.0))),
        time: Some(bench.time),
        ..Default::default()
    };
    input
        .viewports
        .insert(mini_viewport_id(), Default::default());
    let app = &mut bench.app;
    bench
        .ctx
        .clone()
        .run_ui(input, |ui| app.draw_mini_window(ui))
        .textures_delta
        .clear();
}
