//! The player bar, full player, mini player, lyrics, queue and visualizer.
mod bar;
mod buttons;
mod full;
mod look_menu;
mod lyrics;
mod mini;
mod queue;
mod song_fade;
mod sung;
mod visualizer;

use super::*;
use crate::{platform::COMMAND_KEY, spectrum::BANDS};
pub use bar::bar_rect;
use bar::*;
use eframe::egui::{
    Pos2,
    epaint::{Mesh, PathStroke, RectShape},
};
pub use song_fade::SongFade;

impl App {
    pub fn update_backdrop(&mut self, ctx: &egui::Context) {
        let Some(url) = self.playback.track.as_ref().map(|t| t.art.large.clone()) else {
            return;
        };
        let Some(cover) = self.covers.get(&url) else {
            return;
        };
        if self
            .backdrop
            .as_ref()
            .is_none_or(|b| !Arc::ptr_eq(b, &cover))
        {
            self.backdrop_before = self.backdrop.replace(cover);
            self.backdrop_changed_at = Instant::now();
        }
        if self.backdrop_before.is_some() {
            if self.backdrop_changed_at.elapsed() > Duration::from_millis(700) {
                self.backdrop_before = None;
            }
            ctx.request_repaint();
        }
    }

    pub fn paint_backdrop(&mut self, ui: &Ui, rect: Rect, round: CornerRadius) {
        ui.painter()
            .rect_filled(rect, round, Color32::from_rgb(20, 20, 20));
        let t = ease_out(self.backdrop_changed_at.elapsed().as_secs_f32() / 0.7);
        for (cover, alpha) in [
            (&self.backdrop_before, 1.0),
            (
                &self.backdrop,
                if self.backdrop_before.is_some() {
                    t
                } else {
                    1.0
                },
            ),
        ] {
            if let Some(cover) = cover {
                paint_texture(ui, rect, round, cover.backdrop.id(), white(alpha));
            }
        }
    }

    pub fn cached_texture(
        &self,
        ctx: &egui::Context,
        name: impl std::hash::Hash + std::fmt::Debug,
        make: impl FnOnce() -> egui::ColorImage,
    ) -> egui::TextureId {
        let id = Id::unique(("kept", &name));
        if let Some(texture) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(id)) {
            return texture.id();
        }
        let options = egui::TextureOptions {
            mipmap_mode: Some(egui::TextureFilter::Linear),
            ..egui::TextureOptions::LINEAR
        };
        let texture = ctx.load_texture(format!("{name:?}"), make(), options);
        let result = texture.id();
        ctx.data_mut(|d| d.insert_temp(id, texture));
        result
    }

    pub fn playback_source(&self) -> Option<String> {
        let track = self.playback.track.as_ref()?;
        if is_radio(&self.playback.context) {
            // The player only reports the radio's address, so one started elsewhere has no name.
            let started = self.radio.as_ref();
            let known = started.filter(|(uri, _)| *uri == self.playback.context);
            return Some(known.map_or("a radio".into(), |(_, seed)| format!("{seed} Radio")));
        }
        self.playlists
            .iter()
            .find(|p| p.uri == self.playback.context)
            .map(|p| p.name.clone())
            .or_else(|| match uri_kind(&self.playback.context) {
                "collection" => Some("Liked Songs".into()),
                "album" => Some(track.album.name.clone()),
                "artist" => Some(track.artists.first()?.name.clone()),
                _ => None,
            })
    }

    /// Cross-fades when the song changes.
    pub fn song_cover(&mut self, ui: &mut Ui, rect: Rect, radius: f32, shadow: f32) {
        if shadow > 0.0 {
            ui.painter().add(
                egui::Shadow {
                    offset: [0, 16],
                    blur: 60,
                    spread: 0,
                    color: Color32::from_black_alpha((120.0 * shadow) as u8),
                }
                .as_shape(rect, radius as u8),
            );
        }
        ui.painter().rect_filled(rect, radius, card_fill());
        let t = if self.backdrop_before.is_some() {
            ease_out(self.backdrop_changed_at.elapsed().as_secs_f32() / 0.7)
        } else {
            1.0
        };
        for (cover, alpha) in [(&self.backdrop_before, 1.0), (&self.backdrop, t)] {
            if let Some(cover) = cover {
                paint_texture(ui, rect, radius, cover.texture.id(), white(alpha));
            }
        }
        if self.backdrop.is_none() {
            self.icons.paint(
                ui.painter(),
                Icon::Note,
                rect.center(),
                rect.width().min(180.0) * 0.36,
                faint(),
            );
        }
    }
}

/// Fills `area` without stretching; `alpha` gives the opacity at each point.
pub fn faded_cover_mesh(
    area: Rect,
    texture: egui::TextureId,
    round: f32,
    alpha: impl Fn(f32, f32) -> f32,
) -> Mesh {
    const N: u32 = 24;
    let part = filling_part(area.size());
    let mut mesh = Mesh::with_texture(texture);
    for row in 0..=N {
        for column in 0..=N {
            let (x, y) = (column as f32 / N as f32, row as f32 / N as f32);
            // Follow the window's rounded corners.
            let tuck = |edge: u32| {
                if (row == 0 || row == N) && column == edge {
                    round * 0.3
                } else {
                    0.0
                }
            };
            let pos = area.lerp_inside(vec2(x, y))
                + vec2(
                    tuck(0) - tuck(N),
                    (tuck(0) + tuck(N)) * if row == 0 { 1.0 } else { -1.0 },
                );
            mesh.vertices.push(egui::epaint::Vertex {
                pos,
                uv: part.lerp_inside(vec2(x, y)),
                color: white(alpha(x, y)),
            });
            if row < N && column < N {
                let i = row * (N + 1) + column;
                mesh.add_triangle(i, i + 1, i + N + 1);
                mesh.add_triangle(i + 1, i + N + 1, i + N + 2);
            }
        }
    }
    mesh
}
