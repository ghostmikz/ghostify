//! Dragging songs to another place or playlist.
use super::*;

pub struct DraggedTracks {
    pub key: String,
    pub at: Vec<usize>,
    pub tracks: Vec<Track>,
    /// Fixes the drag position in screenshots.
    pub still: Option<Pos2>,
}

pub enum DropTarget {
    Playlist(Box<Card>),
    Liked,
    /// Insert before this row.
    Place(usize),
}

impl App {
    pub fn drag_pointer(&self, ctx: &egui::Context) -> Option<Pos2> {
        self.dragged
            .as_ref()?
            .still
            .or_else(|| ctx.input(|i| i.pointer.latest_pos()))
    }

    pub fn update_drag(&mut self, ctx: &egui::Context) {
        let onto = self.drop_target.take();
        self.can_reorder = false;
        let Some(hand) = self.drag_pointer(ctx) else {
            self.dragged = None;
            return;
        };
        let Some(held) = &self.dragged else { return };
        let still = held.still.is_some();
        if self.player_open || self.dialog.is_some() || self.account.is_none() {
            self.dragged = None;
            return;
        }
        if !still && !ctx.input(|i| i.pointer.primary_down()) {
            let held = self.dragged.take();
            if ctx.input(|i| i.pointer.primary_released())
                && let (Some(held), Some(onto)) = (held, onto)
            {
                self.finish_drop(held, onto);
            }
            return;
        }
        ctx.set_cursor_icon(if onto.is_some() {
            CursorIcon::Grabbing
        } else {
            CursorIcon::NoDrop
        });
        let (name, art) = (
            if held.tracks.len() == 1 {
                held.tracks[0].name.clone()
            } else {
                format!("{} songs", held.tracks.len())
            },
            held.tracks[0].art.small.clone(),
        );
        let about = match &onto {
            Some(DropTarget::Place(_)) => "Move here".to_owned(),
            Some(DropTarget::Playlist(card)) => format!("Add to {}", card.name),
            Some(DropTarget::Liked) => "Add to Liked Songs".into(),
            None => held.tracks[0].artist_names(),
        };
        egui::Area::new(Id::unique("held"))
            .order(egui::Order::Tooltip)
            .interactable(false)
            .constrain(false)
            .fixed_pos(hand + vec2(14.0, 12.0))
            .show(ctx, |ui| {
                let (rect, _) = ui.allocate_exact_size(vec2(230.0, 52.0), Sense::hover());
                ui.painter().add(
                    egui::Shadow {
                        offset: [0, 6],
                        blur: 20,
                        spread: 0,
                        color: Color32::from_black_alpha(90),
                    }
                    .as_shape(rect, 13),
                );
                ui.painter().rect_filled(rect, 13.0, card_high());
                ui.painter().rect_stroke(
                    rect,
                    13.0,
                    Stroke::new(1.0, border()),
                    StrokeKind::Inside,
                );
                self.cover(
                    ui,
                    Rect::from_min_size(rect.min + vec2(6.0, 6.0), Vec2::splat(40.0)),
                    &art,
                    9.0,
                );
                text_line(
                    ui,
                    pos2(rect.left() + 57.0, rect.center().y - 9.0),
                    Align2::LEFT_CENTER,
                    160.0,
                    &name,
                    medium(13.5),
                    fg(),
                );
                text_line(
                    ui,
                    pos2(rect.left() + 57.0, rect.center().y + 9.0),
                    Align2::LEFT_CENTER,
                    160.0,
                    &about,
                    regular(12.0),
                    if onto.is_some() { ACCENT } else { dim() },
                );
            });
    }

    fn finish_drop(&mut self, held: DraggedTracks, onto: DropTarget) {
        let uris: Vec<String> = held.tracks.iter().map(|t| t.uri.clone()).collect();
        match onto {
            DropTarget::Playlist(playlist) => self.send(Ask::AddToPlaylist {
                playlist: *playlist,
                uris,
                allow_copies: false,
            }),
            DropTarget::Liked => self.set_liked(uris, true),
            DropTarget::Place(to) => {
                let moves = crate::core::plan_moves(&held.at, to);
                let Some(page) = self.pages.get_mut(&held.key).filter(|_| !moves.is_empty()) else {
                    return;
                };
                crate::core::apply_moves(&mut page.tracks, &moves);
                let version = page.card.version.clone();
                let first = to - held.at.iter().filter(|i| **i < to).count();
                self.selection_anchor = first;
                self.selection = (held.key.clone(), (first..first + held.at.len()).collect());
                self.reorder_pending = !self.demo_mode;
                self.send(Ask::MoveInPlaylist {
                    playlist: held.key,
                    version,
                    moves,
                });
            }
        }
    }
}

pub fn scroll_near_edge(ui: &mut Ui, clip: Rect, hand: Pos2) {
    const EDGE: f32 = 56.0;
    let push = ((clip.top() + EDGE - hand.y) / EDGE).clamp(0.0, 1.0)
        - ((hand.y - clip.bottom() + EDGE) / EDGE).clamp(0.0, 1.0);
    if push != 0.0 {
        let dt = ui.input(|i| i.stable_dt).min(0.05);
        ui.scroll_with_delta_animation(
            vec2(0.0, push * 900.0 * dt),
            egui::style::ScrollAnimation::none(),
        );
        ui.ctx().request_repaint();
    }
}
