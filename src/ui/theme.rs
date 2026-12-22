//! Ghostly's colours, type and icons.
use eframe::egui::{self, Color32, FontFamily, FontId, TextureHandle, TextureOptions};
use std::{collections::HashMap, sync::Arc};

pub const BLACK: Color32 = Color32::BLACK;
pub const SURFACE: Color32 = Color32::from_rgb(13, 13, 15);
pub const CARD: Color32 = Color32::from_rgb(28, 28, 30);
pub const CARD_HIGH: Color32 = Color32::from_rgb(44, 44, 46);
pub const TEXT: Color32 = Color32::WHITE;
pub const SECOND: Color32 = Color32::from_rgb(142, 142, 147);
pub const BORDER: Color32 = Color32::from_rgb(42, 42, 45);
pub const SELECTED: Color32 = Color32::from_rgb(90, 90, 94);
pub const FAINT: Color32 = Color32::from_rgb(90, 90, 94);
pub const ACCENT: Color32 = Color32::from_rgb(250, 45, 72);

pub fn white(alpha: f32) -> Color32 {
    Color32::from_white_alpha((alpha.clamp(0.0, 1.0) * 255.0) as u8)
}
pub fn regular(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}
fn weight(size: f32, name: &'static str) -> FontId {
    FontId::new(size, FontFamily::Name(name.into()))
}
pub fn medium(size: f32) -> FontId { weight(size, "medium") }
pub fn semibold(size: f32) -> FontId { weight(size, "semibold") }
pub fn bold(size: f32) -> FontId { weight(size, "bold") }
pub fn heavy(size: f32) -> FontId { weight(size, "extrabold") }

pub fn install(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::empty();
    let files: [(&str, &'static [u8]); 5] = [
        ("regular", include_bytes!("../../assets/fonts/inter_regular.ttf")),
        ("medium", include_bytes!("../../assets/fonts/inter_medium.ttf")),
        ("semibold", include_bytes!("../../assets/fonts/inter_semibold.ttf")),
        ("bold", include_bytes!("../../assets/fonts/inter_bold.ttf")),
        ("extrabold", include_bytes!("../../assets/fonts/inter_extrabold.ttf")),
    ];
    for (name, bytes) in files {
        fonts.font_data.insert(name.into(), Arc::new(egui::FontData::from_static(bytes)));
        fonts.families.insert(FontFamily::Name(name.into()), vec![name.into()]);
    }
    fonts.families.insert(FontFamily::Proportional, vec!["regular".into()]);
    fonts.families.insert(FontFamily::Monospace, vec!["regular".into()]);
    ctx.set_fonts(fonts);
    ctx.set_theme(egui::Theme::Dark);
    ctx.all_styles_mut(|style| {
        style.interaction.selectable_labels = false;
        style.spacing.item_spacing = egui::Vec2::ZERO;
        style.spacing.menu_margin = egui::Margin::same(6);
        style.spacing.button_padding = egui::vec2(10.0, 5.0);
        style.spacing.scroll = egui::style::ScrollStyle::floating();
        style.text_styles.insert(egui::TextStyle::Body, regular(14.0));
        style.text_styles.insert(egui::TextStyle::Button, regular(13.5));
        let v = &mut style.visuals;
        v.override_text_color = Some(TEXT);
        v.panel_fill = BLACK;
        v.window_fill = CARD;
        v.window_stroke = egui::Stroke::new(1.0, BORDER);
        v.menu_corner_radius = 10.into();
        v.extreme_bg_color = CARD;
        v.selection.bg_fill = Color32::from_rgb(70, 70, 76);
        v.popup_shadow = egui::Shadow { offset: [0, 8], blur: 24, spread: 0, color: Color32::from_black_alpha(140) };
        for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
            w.corner_radius = 6.into();
            w.bg_stroke = egui::Stroke::NONE;
            w.expansion = 0.0;
        }
        v.widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
        v.widgets.hovered.weak_bg_fill = CARD_HIGH;
        v.widgets.open.weak_bg_fill = CARD_HIGH;
        v.widgets.active.weak_bg_fill = SELECTED;
    });
}

macro_rules! icons {
    ($($name:ident => $file:literal),* $(,)?) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum Icon { $($name),* }
        impl Icon {
            fn svg(self) -> &'static [u8] {
                match self { $(Self::$name => include_bytes!(concat!("../../assets/icons/", $file, ".svg"))),* }
            }
            #[cfg(test)]
            pub const ALL: &[Icon] = &[$(Self::$name),*];
        }
    };
}
icons! {
    Play => "play", Pause => "pause", Next => "next", Previous => "previous", Star => "star", StarFilled => "star_filled",
    Shuffle => "shuffle", Repeat => "repeat", Home => "home", Library => "library", Search => "search", Queue => "queue",
    Lyrics => "lyrics", Back => "back", Right => "right", Down => "down", Close => "close", Min => "min", Max => "max",
    Mini => "mini", Volume => "volume", Quiet => "quiet", Plus => "plus", Wave => "wave", Settings => "settings",
    More => "more", Note => "note", Ghost => "ghost",
    Clock => "clock", Devices => "devices", Disc => "disc", Replay => "replay",
}
pub fn raster(icon: Icon, pixels: u32) -> Option<egui::ColorImage> {
    use resvg::{tiny_skia, usvg};
    let tree = usvg::Tree::from_data(icon.svg(), &usvg::Options::default(), &usvg::Resolvers::default()).ok()?;
    let mut map = tiny_skia::Pixmap::new(pixels, pixels)?;
    let scale = pixels as f32 / tree.size().width().max(tree.size().height());
    resvg::render(&tree, tiny_skia::Transform::from_scale(scale, scale), &mut map.as_mut());
    Some(egui::ColorImage::from_rgba_premultiplied([pixels as usize; 2], map.data()))
}
/// A drawing from the assets folder at a given size.
pub fn draw(svg: &[u8], width: u32, height: u32) -> Option<egui::ColorImage> {
    use resvg::{tiny_skia, usvg};
    let tree = usvg::Tree::from_data(svg, &usvg::Options::default(), &usvg::Resolvers::default()).ok()?;
    let mut map = tiny_skia::Pixmap::new(width, height)?;
    let scale = tiny_skia::Transform::from_scale(width as f32 / tree.size().width(), height as f32 / tree.size().height());
    resvg::render(&tree, scale, &mut map.as_mut());
    Some(egui::ColorImage::from_rgba_premultiplied([width as usize, height as usize], map.data()))
}
#[derive(Default)]
pub struct Icons(HashMap<(Icon, u32), TextureHandle>);
impl Icons {
    /// Drawn at the exact pixel size it's shown at, so it's always sharp.
    pub fn paint(&mut self, painter: &egui::Painter, icon: Icon, center: egui::Pos2, size: f32, color: Color32) {
        let ppp = painter.pixels_per_point();
        let pixels = ((size * ppp).round() as u32).clamp(4, 1024);
        let texture = self.0.entry((icon, pixels)).or_insert_with(|| {
            painter.ctx().load_texture("icon", raster(icon, pixels).unwrap_or_default(), TextureOptions::LINEAR)
        });
        let size = egui::Vec2::splat(pixels as f32 / ppp);
        let min = center - size / 2.0;
        let min = egui::pos2((min.x * ppp).round() / ppp, (min.y * ppp).round() / ppp);
        painter.image(texture.id(), egui::Rect::from_min_size(min, size), egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), color);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_arm_and_its_mount_are_valid_drawings() {
        for svg in [include_bytes!("../../assets/images/arm.svg").as_slice(), include_bytes!("../../assets/images/mount.svg")] {
            assert!(draw(svg, 200, 100).unwrap().pixels().iter().filter(|p| p.a() > 200).count() > 500);
        }
    }
    #[test]
    fn every_icon_draws_something() {
        for icon in Icon::ALL {
            let image = raster(*icon, 48).unwrap_or_else(|| panic!("{icon:?} is not a valid SVG"));
            assert!(image.pixels().iter().filter(|p| p.a() > 100).count() > 20, "{icon:?} is blank");
        }
    }
}
