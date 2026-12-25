//! The search box and the buttons beside it.
use super::*;

enum RecentAction {
    Search,
    Forget,
}

impl App {
    /// Called when a result is clicked or Enter is pressed, so half-typed words aren't kept.
    pub fn remember_search(&mut self) {
        const MAX_RECENT_SEARCHES: usize = 8;
        let words = self.query.trim().to_owned();
        if words.is_empty() || parse_link(&words).is_some() {
            return;
        }
        let recent = &mut self.settings.recent_searches;
        if recent.first() == Some(&words) {
            return;
        }
        recent.retain(|old| old.to_lowercase() != words.to_lowercase());
        recent.insert(0, words);
        recent.truncate(MAX_RECENT_SEARCHES);
        self.save_settings();
    }

    fn recent_searches_menu(&mut self, field: &egui::Response, has_focus: bool) {
        let can_open = self.query.is_empty() && !self.settings.recent_searches.is_empty();
        if !can_open {
            self.recents_open = false;
            return;
        }
        self.recents_open |= has_focus;
        let mut picked = None;
        let mut forgotten = None;
        let mut is_cleared = false;
        let menu = egui::Popup::from_response(field)
            .id(Id::unique("recent-searches"))
            .open(self.recents_open)
            .close_behavior(egui::PopupCloseBehavior::IgnoreClicks)
            .width(field.rect.width())
            .gap(6.0)
            .show(|ui| {
                let title = allocate_space(ui, 26.0);
                text_line(
                    ui,
                    title.left_center() + vec2(8.0, 0.0),
                    Align2::LEFT_CENTER,
                    200.0,
                    "Recent searches",
                    medium(12.5),
                    dim(),
                );
                for (i, words) in self.settings.recent_searches.clone().iter().enumerate() {
                    let rect = allocate_space(ui, 34.0);
                    match self.recent_search_row(ui, rect, i, words) {
                        Some(RecentAction::Search) => picked = Some(words.clone()),
                        Some(RecentAction::Forget) => forgotten = Some(i),
                        None => {}
                    }
                }
                is_cleared = ui.button("Clear all").clicked();
            });
        // Pressing the mouse takes the focus from the box before the click arrives here.
        let is_over = menu.is_some_and(|m| m.response.contains_pointer());
        if !has_focus && !is_over {
            self.recents_open = false;
        }
        if let Some(words) = picked {
            self.recents_open = false;
            self.query = words;
            self.remember_search();
            self.query_changed_at = None;
            self.open_page("search");
            self.reload_page(&format!("search:{}", self.query));
        } else if is_cleared {
            self.settings.recent_searches.clear();
            self.save_settings();
        } else if let Some(i) = forgotten {
            self.settings.recent_searches.remove(i);
            self.save_settings();
        }
    }

    fn recent_search_row(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        i: usize,
        words: &str,
    ) -> Option<RecentAction> {
        let response = ui
            .interact(rect, ui.scope_id().with(("recent", i)), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, words));
        if response.contains_pointer() {
            ui.painter().rect_filled(rect, 8.0, overlay(0.08));
        }
        let y = rect.center().y;
        self.icons.paint(
            ui.painter(),
            Icon::Clock,
            pos2(rect.left() + 18.0, y),
            14.0,
            dim(),
        );
        text_line(
            ui,
            pos2(rect.left() + 36.0, y),
            Align2::LEFT_CENTER,
            rect.width() - 76.0,
            words,
            regular(13.5),
            fg(),
        );
        let at = pos2(rect.right() - 17.0, y);
        let forget = self.icon_button(ui, ("forget", i), Icon::Close, at, 11.0, dim(), "Remove");
        if forget.clicked() {
            Some(RecentAction::Forget)
        } else if response.clicked() {
            Some(RecentAction::Search)
        } else {
            None
        }
    }

    pub fn top_bar(&mut self, ui: &mut Ui, area: Rect) {
        let y = area.top() + 26.0;
        let x = area.left() + PAGE_PADDING;
        self.history_buttons(ui, pos2(x, y));
        let rect = Rect::from_center_size(
            pos2(0.0, y),
            vec2(
                (area.width() - PAGE_PADDING - 210.0).clamp(120.0, 420.0),
                36.0,
            ),
        );
        let rect = rect.translate(vec2(x + 66.0 - rect.left(), 0.0));
        ui.painter().rect_filled(rect, 18.0, overlay(0.11));
        self.icons.paint(
            ui.painter(),
            Icon::Search,
            pos2(rect.left() + 20.0, y),
            16.0,
            dim(),
        );
        let mut query = std::mem::take(&mut self.query);
        let edit = egui::TextEdit::singleline(&mut query)
            .id(Id::unique("search"))
            .hint_text(egui::RichText::new("Search").color(dim()))
            .font(regular(13.5))
            .frame(egui::Frame::NONE)
            .align(egui::Align2::LEFT_CENTER);
        let response = ui.place(
            Rect::from_min_max(rect.min + vec2(38.0, 0.0), rect.max - vec2(34.0, 0.0)),
            edit,
        );
        self.query = query;
        if std::mem::take(&mut self.focus_search) {
            response.request_focus();
        }
        if response.has_focus() {
            ui.painter().rect_stroke(
                rect,
                18.0,
                Stroke::new(1.0, overlay(0.25)),
                StrokeKind::Inside,
            );
        }
        if response.changed() {
            self.query_changed_at = Some(Instant::now());
            // A song has no page of its own, so its link stays in the box like a search.
            if let Some(key) = parse_link(&self.query).filter(|key| uri_kind(key) != "track") {
                self.query.clear();
                response.surrender_focus();
                self.open_page(&key);
            }
        }
        let entered = response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        if entered {
            self.remember_search();
        }
        let has_focus = response.has_focus() || self.demo_hover;
        let field = ui.interact(rect, Id::unique("search-field"), Sense::hover());
        self.recent_searches_menu(&field, has_focus);
        if (response.changed() || entered)
            && !self.query.trim().is_empty()
            && self.page() != "search"
        {
            self.open_page("search");
        }
        if !self.query.is_empty()
            && self
                .icon_button(
                    ui,
                    "clear",
                    Icon::Close,
                    pos2(rect.right() - 17.0, y),
                    12.0,
                    dim(),
                    "Clear",
                )
                .clicked()
        {
            self.query.clear();
            self.focus_search = true;
        }
        self.search_when_typed(ui, entered);
    }

    fn history_buttons(&mut self, ui: &mut Ui, at: Pos2) {
        let ink = |on: bool| if on { fg() } else { faint() };
        if self
            .icon_button(
                ui,
                "back",
                Icon::Back,
                at + vec2(6.0, 0.0),
                16.0,
                ink(self.back_stack.len() > 1),
                "Back",
            )
            .clicked()
        {
            self.go_back();
        }
        if self
            .icon_button(
                ui,
                "forward",
                Icon::Right,
                at + vec2(38.0, 0.0),
                16.0,
                ink(!self.forward_stack.is_empty()),
                "Forward",
            )
            .clicked()
        {
            self.go_forward();
        }
    }

    /// Waits for a pause in typing, to avoid a request per letter.
    fn search_when_typed(&mut self, ui: &Ui, entered: bool) {
        if let Some(at) = self.query_changed_at {
            let left = Duration::from_millis(320).saturating_sub(at.elapsed());
            if left.is_zero() || entered {
                self.query_changed_at = None;
                let key = format!("search:{}", self.query.trim());
                if key.len() > 7 && !self.pages.contains_key(&key) {
                    self.reload_page(&key);
                }
            } else {
                ui.ctx().request_repaint_after(left);
            }
        }
    }
}
