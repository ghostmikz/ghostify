//! The sidebar with the playlists.
use super::*;

const SIDEBAR_WIDTH: f32 = 236.0;
/// Below this, the sidebar goes on to its slim width.
const MIN_SIDEBAR_WIDTH: f32 = 180.0;
/// The sidebar with only its icons and covers.
const SLIM_SIDEBAR_WIDTH: f32 = 72.0;

impl App {
    /// `seed` is what the radio's songs should be like, and `name` what it's called.
    pub fn radio_menu_item(&mut self, ui: &mut Ui, seed: &str, name: &str) {
        // Only the player on this computer is known to open a radio.
        if self.route.is_some() {
            return;
        }
        let Some(radio) = radio_uri(seed) else { return };
        if ui.button("Start radio").clicked() {
            self.play_all(&radio, false);
            self.toast(format!("Starting {name} Radio"));
            self.radio = Some((radio, name.to_owned()));
            ui.close();
        }
    }

    pub fn sidebar(&mut self, ui: &mut Ui, area: Rect) {
        let x = area.left();
        let names = sidebar_names_opacity(area.width());
        let middle = SLIM_SIDEBAR_WIDTH / 2.0;
        let logo_x = x + egui::lerp(middle..=30.0, names);
        self.logo(ui, pos2(logo_x, area.top() + 28.0), 29.0);
        if names > 0.0 {
            text_line(
                ui,
                pos2(x + 52.0, area.top() + 28.0),
                Align2::LEFT_CENTER,
                area.width() - 60.0,
                "Ghostify",
                heavy(19.0),
                fade(fg(), names),
            );
        }
        let mut y = area.top() + TOP_BAR_HEIGHT + 8.0;
        let page = self.page().to_owned();
        y = self.sidebar_links(ui, area, y, &page);
        y += 14.0;
        if names > 0.0 {
            text_line(
                ui,
                pos2(x + 22.0, y + 9.0),
                Align2::LEFT_CENTER,
                area.width() - 64.0,
                "Playlists",
                bold(15.0),
                fade(fg(), names),
            );
        }
        let plus_x = area.right() - egui::lerp(middle..=26.0, names);
        if self
            .icon_button(
                ui,
                "new-playlist",
                Icon::Plus,
                pos2(plus_x, y + 9.0),
                15.0,
                dim(),
                "New playlist",
            )
            .clicked()
        {
            self.dialog = Some(Dialog::New {
                uris: vec![],
                name: String::new(),
            });
        }
        y += 30.0;
        let list = Rect::from_min_max(pos2(x, y), area.max);
        let list = self.update_notice(ui, list, names);
        ui.scope_builder(
            egui::UiBuilder::new().max_rect(list).id_salt("playlists"),
            |ui| {
                ui.set_clip_rect(list);
                egui::ScrollArea::vertical()
                    .auto_shrink(false)
                    .show(ui, |ui| self.sidebar_playlists(ui, area.width(), &page));
            },
        );
    }

    /// Returns where the next thing below the links goes.
    fn sidebar_links(&mut self, ui: &mut Ui, area: Rect, top: f32, page: &str) -> f32 {
        let x = area.left();
        let mut y = top;
        let names = sidebar_names_opacity(area.width());
        for (icon, name, key) in [
            (Icon::Home, "Home", "home"),
            (Icon::Library, "Library", "library"),
            (Icon::Replay, "Replay", "replay:short_term"),
            (Icon::Settings, "Settings", "settings"),
        ] {
            let here = page == key || name == "Replay" && page.starts_with("replay:");
            let rect = Rect::from_min_size(pos2(x + 10.0, y), vec2(area.width() - 18.0, 38.0));
            let mut response = ui
                .interact(rect, Id::unique(("nav", key)), Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand);
            if names < 1.0 {
                response = response.on_hover_text(name);
            }
            response
                .widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, here, name));
            let t = ui.ctx().animate_bool_with_time(response.id, here, 0.15);
            if here || response.hovered() {
                ui.painter()
                    .rect_filled(rect, 19.0, overlay(0.06 + 0.09 * t));
            }
            let color = if here { fg() } else { mild() };
            self.icons.paint(
                ui.painter(),
                icon,
                pos2(
                    x + egui::lerp(SLIM_SIDEBAR_WIDTH / 2.0..=31.0, names),
                    rect.center().y,
                ),
                18.0,
                color,
            );
            if names > 0.0 {
                text_line(
                    ui,
                    pos2(x + 53.0, rect.center().y),
                    Align2::LEFT_CENTER,
                    rect.right() - x - 58.0,
                    name,
                    semibold(14.5),
                    fade(color, names),
                );
            }
            if response.clicked() {
                self.open_page(key);
            }
            y += 40.0;
        }
        y
    }

    /// Liked Songs, then the playlists.
    fn sidebar_playlists(&mut self, ui: &mut Ui, width: f32, page: &str) {
        const LIST: f32 = 52.0;
        let liked = Card {
            uri: "liked".into(),
            name: "Liked Songs".into(),
            subtitle: self
                .pages
                .get("liked")
                .map(|p| format!("{} songs", p.card.count))
                .unwrap_or_default(),
            ..Default::default()
        };
        let rows = self.playlists.len() + 1;
        let (all, _) = ui.allocate_exact_size(vec2(width, rows as f32 * LIST), Sense::hover());
        let clip = ui.clip_rect();
        if let Some(hand) = self.drag_pointer(ui.ctx())
            && clip.contains(hand)
        {
            scroll_near_edge(ui, clip, hand);
        }
        let first = ((clip.top() - all.top()) / LIST).max(0.0) as usize;
        let last = (((clip.bottom() - all.top()) / LIST).max(0.0) as usize + 1).min(rows);
        for i in first..last {
            let card = if i == 0 {
                liked.clone()
            } else {
                self.playlists[i - 1].clone()
            };
            let rect = Rect::from_min_size(
                pos2(all.left() + 10.0, all.top() + i as f32 * LIST),
                vec2(width - 18.0, LIST - 2.0),
            );
            let names = sidebar_names_opacity(width);
            self.sidebar_playlist(ui, rect, i, &card, page, names);
        }
    }

    /// Row 0 is Liked Songs.
    fn sidebar_playlist(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        i: usize,
        card: &Card,
        page: &str,
        names: f32,
    ) {
        let clip = ui.clip_rect();
        let mut response = ui
            .interact(rect, Id::unique(("list", i)), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        if names < 1.0 {
            response = response.on_hover_text(&card.name);
        }
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &card.name));
        let here = page == card.uri;
        let taker = if i == 0 {
            Some(DropTarget::Liked)
        } else if self.is_own_playlist(card) {
            Some(DropTarget::Playlist(Box::new(card.clone())))
        } else {
            None
        };
        if let (Some(held), Some(hand), Some(onto)) =
            (&self.dragged, self.drag_pointer(ui.ctx()), taker)
            && held.key != card.uri
            && rect.intersect(clip).contains(hand)
        {
            self.drop_target = Some(onto);
            ui.painter()
                .rect_filled(rect, 12.0, ACCENT.gamma_multiply(0.22));
            ui.painter()
                .rect_stroke(rect, 12.0, Stroke::new(1.5, ACCENT), StrokeKind::Inside);
        } else if here || response.hovered() {
            ui.painter()
                .rect_filled(rect, 12.0, overlay(if here { 0.13 } else { 0.06 }));
        }
        let art = Rect::from_min_size(rect.min + vec2(6.0, 5.0), Vec2::splat(40.0));
        if i == 0 {
            ui.painter().rect_filled(art, 9.0, ACCENT);
            self.icons.paint(
                ui.painter(),
                Icon::StarFilled,
                art.center(),
                20.0,
                Color32::WHITE,
            );
        } else {
            self.cover(ui, art, &card.art.small, 9.0);
        }
        let playing = self.playback.context == card.uri
            || i == 0 && self.playback.context.ends_with(":collection");
        if names > 0.0 {
            let at = pos2(art.right() + 11.0, rect.center().y);
            paint_playlist_names(ui, card, at, rect.right() - 9.0, names, playing);
        }
        if playing && names < 1.0 {
            let stroke = Stroke::new(2.0, fade(ACCENT, 1.0 - names));
            ui.painter()
                .rect_stroke(art, 9.0, stroke, StrokeKind::Outside);
        }
        if response.clicked() {
            self.open_page(&card.uri);
        }
        if response.double_clicked() {
            self.play_all(&card.uri, false);
        }
        response.context_menu(|ui| {
            ui.set_min_width(150.0);
            if ui.button("Play").clicked() {
                self.play_all(&card.uri, false);
                ui.close();
            }
            if ui.button("Shuffle").clicked() {
                self.play_all(&card.uri, true);
                ui.close();
            }
            if i > 0 {
                self.playlist_menu(ui, card);
            }
        });
    }

    pub fn playlist_menu(&mut self, ui: &mut Ui, card: &Card) {
        let mine = self.is_own_playlist(card);
        self.radio_menu_item(ui, &card.uri, &card.name);
        if mine && ui.button("Edit details").clicked() {
            self.dialog = Some(Dialog::Edit(PlaylistForm::new(card)));
            ui.close();
        }
        if ui
            .button(if mine {
                "Delete"
            } else {
                "Remove from library"
            })
            .clicked()
        {
            self.dialog = Some(Dialog::Drop(card.clone()));
            ui.close();
        }
    }
}

/// It gives up its own width first, so that the page doesn't have to change.
pub fn sidebar_width(ctx: &egui::Context, window_width: f32) -> f32 {
    let left_over = (window_width - COMFORTABLE_PAGE_WIDTH).floor();
    let slim = ctx.animate_bool_with_time_and_easing(
        Id::unique("slim-sidebar"),
        left_over < MIN_SIDEBAR_WIDTH,
        REFLOW_TIME,
        ease_out,
    );
    let with_names = left_over.clamp(MIN_SIDEBAR_WIDTH, SIDEBAR_WIDTH);
    egui::lerp(with_names..=SLIM_SIDEBAR_WIDTH, slim)
}

/// How visible the names are in a sidebar that is on its way to its slim width.
fn sidebar_names_opacity(sidebar_width: f32) -> f32 {
    egui::remap_clamp(sidebar_width, 110.0..=MIN_SIDEBAR_WIDTH, 0.0..=1.0)
}

fn paint_playlist_names(ui: &Ui, card: &Card, at: Pos2, end: f32, opacity: f32, playing: bool) {
    let two = !card.subtitle.is_empty();
    text_line(
        ui,
        at - vec2(0.0, if two { 8.0 } else { 0.0 }),
        Align2::LEFT_CENTER,
        end - at.x,
        &card.name,
        medium(14.0),
        fade(if playing { ACCENT } else { fg() }, opacity),
    );
    if two {
        text_line(
            ui,
            at + vec2(0.0, 9.5),
            Align2::LEFT_CENTER,
            end - at.x,
            &card.subtitle,
            regular(12.0),
            fade(dim(), opacity),
        );
    }
}
