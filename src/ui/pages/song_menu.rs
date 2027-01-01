//! The menu of a song.
use super::*;
use egui::containers::menu::{MenuConfig, SubMenuButton};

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
        // A click in the search field would close the menu otherwise.
        let config =
            MenuConfig::new().close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
        let (_, menu) = SubMenuButton::new("Add to playlist")
            .config(config)
            .ui(ui, |ui| self.playlist_choices(ui, uris));
        if menu.is_none() {
            self.playlist_search.clear();
        }
    }

    fn playlist_choices(&mut self, ui: &mut Ui, uris: &[String]) {
        const MAX_LIST_HEIGHT: f32 = 320.0;
        // Otherwise the menu would change its size with every letter.
        ui.set_width(220.0);
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
        if ui.button("New playlist").clicked() {
            self.dialog = Some(Dialog::New {
                uris: uris.to_vec(),
                name: String::new(),
            });
            ui.close();
        }
        let mut playlists = self.playlists.clone();
        playlists.retain(|p| self.is_own_playlist(p));
        if playlists.is_empty() {
            return;
        }
        ui.add_space(4.0);
        let mut search = std::mem::take(&mut self.playlist_search);
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::hover());
        let id = Id::unique("playlist search");
        let field = self.search_field(ui, id, rect, &mut search, "Find a playlist");
        ui.add_space(4.0);

        let row_height = ui.spacing().interact_size.y + ui.spacing().item_spacing.y;
        let list_height = (playlists.len() as f32 * row_height).min(MAX_LIST_HEIGHT);
        let typed = search.to_lowercase();
        let words: Vec<&str> = typed.split_whitespace().collect();
        playlists.retain(|p| {
            let name = p.name.to_lowercase();
            words.iter().all(|word| name.contains(word))
        });
        let is_entered = field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        let mut chosen = playlists
            .first()
            .filter(|_| is_entered && !words.is_empty())
            .cloned();
        egui::ScrollArea::vertical()
            .max_height(list_height)
            .auto_shrink(false)
            .show(ui, |ui| {
                if playlists.is_empty() {
                    ui.label(egui::RichText::new("No playlist with that name").color(dim()));
                }
                for playlist in playlists {
                    if ui.button(&playlist.name).clicked() {
                        chosen = Some(playlist);
                    }
                }
            });
        self.playlist_search = search;
        if let Some(playlist) = chosen {
            self.send(Ask::AddToPlaylist {
                playlist,
                uris: uris.to_vec(),
                allow_copies: false,
            });
            ui.close();
        } else if ui.memory(|m| m.focused().is_none()) {
            // Otherwise the next key would act on the songs behind the menu.
            field.request_focus();
        }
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
