//! The menu of a song.
use super::*;

impl App {
    /// Acts on the whole selection, in display order, when song `at` is part of it.
    pub fn row_menu(
        &mut self,
        ui: &mut Ui,
        key: &str,
        tracks: &[Track],
        order: &[usize],
        at: usize,
    ) {
        let rows = if self.selection.0 == key && self.selection.1.contains(&at) {
            let is_selected = |i: &usize| self.selection.1.contains(i);
            order.iter().copied().filter(is_selected).collect()
        } else {
            vec![at]
        };
        let some: Vec<Track> = rows.iter().map(|i| tracks[*i].clone()).collect();
        if self.track_menu(ui, key, &some) {
            self.remove_rows(key, rows);
        }
    }

    fn add_to_playlist_menu(&mut self, ui: &mut Ui, uris: &[String]) {
        ui.menu_button("Add to playlist", |ui| {
            ui.set_min_width(180.0);
            if ui.button("New playlist").clicked() {
                self.dialog = Some(Dialog::New {
                    uris: uris.to_vec(),
                    name: String::new(),
                });
                ui.close();
            }
            ui.separator();
            egui::ScrollArea::vertical()
                .max_height(320.0)
                .show(ui, |ui| {
                    for playlist in self
                        .playlists
                        .clone()
                        .iter()
                        .filter(|p| self.is_own_playlist(p))
                    {
                        if ui.button(&playlist.name).clicked() {
                            self.send(Ask::AddToPlaylist {
                                playlist: playlist.clone(),
                                uris: uris.to_vec(),
                            });
                            ui.close();
                        }
                    }
                });
        });
    }

    /// `key` is the songs' page, or empty. Returns whether to take the songs off that page.
    pub fn track_menu(&mut self, ui: &mut Ui, key: &str, tracks: &[Track]) -> bool {
        let _menu = on_cover(false);
        ui.set_min_width(200.0);
        let Some(track) = tracks.first() else {
            return false;
        };
        let uris = || tracks.iter().map(|t| t.uri.clone()).collect::<Vec<_>>();
        if tracks.len() > 1 {
            ui.label(
                egui::RichText::new(format!("{} songs", tracks.len()))
                    .font(semibold(12.5))
                    .color(dim()),
            );
            ui.add_space(3.0);
        }
        if ui.button("Play next").clicked() {
            self.enqueue(tracks.to_vec(), true);
            ui.close();
        }
        if ui.button("Add to queue").clicked() {
            self.enqueue(tracks.to_vec(), false);
            ui.close();
        }
        if tracks.len() == 1 {
            self.radio_menu_item(ui, &track.uri, &track.name);
        }
        ui.separator();
        let liked = tracks
            .iter()
            .all(|t| self.liked.get(&t.uri).copied().unwrap_or(false));
        if key != "liked"
            && ui
                .button(if liked {
                    "Remove from Liked Songs"
                } else {
                    "Add to Liked Songs"
                })
                .clicked()
        {
            self.set_liked(uris(), !liked);
            ui.close();
        }
        self.add_to_playlist_menu(ui, &uris());
        let is_removing = self.can_remove(key)
            && ui
                .button(if key == "liked" {
                    "Remove from Liked Songs"
                } else {
                    "Remove from this playlist"
                })
                .clicked();
        if is_removing {
            ui.close();
        }
        if tracks.len() == 1 {
            ui.separator();
            if !track.album.uri.is_empty() && ui.button("Go to album").clicked() {
                self.open_page(&track.album.uri);
                ui.close();
            }
            self.artist_menu(ui, &track.artists);
        }
        if ui
            .button(if tracks.len() == 1 {
                "Copy link"
            } else {
                "Copy links"
            })
            .clicked()
        {
            ui.ctx().copy_text(
                tracks
                    .iter()
                    .map(|t| {
                        format!(
                            "https://open.spotify.com/{}/{}",
                            uri_kind(&t.uri),
                            uri_id(&t.uri)
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n"),
            );
            self.toast("Copied");
            ui.close();
        }
        if key.is_empty()
            && ui.ctx().viewport_id() == ViewportId::ROOT
            && ui.button("Share as picture").clicked()
        {
            self.open_share();
            ui.close();
        }
        if key.is_empty() {
            ui.menu_button("Sleep timer", |ui| self.sleep_menu(ui));
        }
        is_removing
    }

    fn artist_menu(&mut self, ui: &mut Ui, artists: &[Named]) {
        let opened = match artists {
            [] => None,
            [artist] => ui.button("Go to artist").clicked().then_some(artist),
            _ => ui
                .menu_button("Go to artist", |ui| {
                    artists.iter().find(|a| ui.button(&a.name).clicked())
                })
                .inner
                .flatten(),
        };
        if let Some(artist) = opened {
            self.open_page(&artist.uri);
            ui.close();
        }
    }
}
