//! Ghostify's colours, type and icons.
use eframe::egui::{self, Color32, FontFamily, FontId, TextureHandle, TextureOptions};
use std::{
    cell::Cell,
    collections::HashMap,
    sync::{
        Arc, LazyLock,
        atomic::{AtomicBool, Ordering},
    },
};

pub static LIGHT: AtomicBool = AtomicBool::new(false);

pub const ACCENT: Color32 = Color32::from_rgb(250, 45, 72);

thread_local! { static COVER: Cell<bool> = const { Cell::new(false) }; }

pub struct OnCover(bool);

impl Drop for OnCover {
    fn drop(&mut self) {
        COVER.set(self.0);
    }
}

macro_rules! colours {
    ($($name:ident: $dark:expr, $light:expr;)*) => {
        $(pub fn $name() -> Color32 {
            const DARK: Color32 = { let [r, g, b]: [u8; 3] = $dark; Color32::from_rgb(r, g, b) };
            const LIGHT: Color32 = { let [r, g, b]: [u8; 3] = $light; Color32::from_rgb(r, g, b) };
            if is_light() { LIGHT } else { DARK }
        })*
    };
}

colours! {
    bg: [0, 0, 0], [255, 255, 255];
    surface: [13, 13, 15], [247, 247, 249];
    row_fill: [20, 20, 22], [245, 245, 247];
    card_fill: [28, 28, 30], [238, 238, 241];
    card_high: [44, 44, 46], [226, 226, 231];
    fg: [255, 255, 255], [24, 24, 27];
    mild: [186, 186, 186], [72, 72, 78];
    dim: [142, 142, 147], [108, 108, 114];
    border: [42, 42, 45], [218, 218, 223];
    selected: [90, 90, 94], [255, 255, 255];
    track: [57, 57, 61], [205, 205, 211];
    faint: [90, 90, 94], [172, 172, 178];
}

macro_rules! icons {
    ($($name:ident => $file:literal),* $(,)?) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum Icon { $($name),* }
        impl Icon {
            pub fn svg(self) -> &'static [u8] {
                match self {
                    $(Self::$name => {
                        include_bytes!(concat!("../../assets/icons/", $file, ".svg"))
                    })*
                }
            }
            #[cfg(test)]
            pub const ALL: &[Icon] = &[$(Self::$name),*];
        }
    };
}

icons! {
    Play => "play",
    Pause => "pause",
    Next => "next",
    Previous => "previous",
    Star => "star",
    StarFilled => "star_filled",
    Shuffle => "shuffle",
    Repeat => "repeat",
    Home => "home",
    Library => "library",
    Search => "search",
    Queue => "queue",
    Lyrics => "lyrics",
    Back => "back",
    Right => "right",
    Down => "down",
    Up => "up",
    Close => "close",
    Min => "min",
    Max => "max",
    Mini => "mini",
    Volume => "volume",
    Quiet => "quiet",
    Plus => "plus",
    Wave => "wave",
    Settings => "settings",
    More => "more",
    Note => "note",
    LogoLight => "logo_light",
    LogoDark => "logo_dark",
    Clock => "clock",
    Devices => "devices",
    Disc => "disc",
    Replay => "replay",
}

#[derive(Default)]
pub struct Icons(HashMap<(Icon, u32), TextureHandle>);

impl Icons {
    /// Rasterized at the exact pixel size to stay sharp.
    pub fn paint(
        &mut self,
        painter: &egui::Painter,
        icon: Icon,
        center: egui::Pos2,
        size: f32,
        color: Color32,
    ) {
        let (rect, pixels) = snap_to_pixels(painter, center, size);
        let texture = self.0.entry((icon, pixels)).or_insert_with(|| {
            painter.ctx().load_texture(
                "icon",
                raster(icon, pixels).unwrap_or_default(),
                TextureOptions::LINEAR,
            )
        });
        painter.image(
            texture.id(),
            rect,
            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            color,
        );
    }
}

/// While alive, colours suit a cover backdrop: white on dark in either theme. `on_cover(false)`
/// restores the theme, for menus.
#[must_use]
pub fn on_cover(yes: bool) -> OnCover {
    OnCover(COVER.replace(yes))
}

pub fn is_light() -> bool {
    LIGHT.load(Ordering::Relaxed) && !COVER.get()
}

pub fn white(alpha: f32) -> Color32 {
    Color32::from_white_alpha((alpha.clamp(0.0, 1.0) * 255.0) as u8)
}

pub fn overlay(alpha: f32) -> Color32 {
    // Black on white looks stronger than white on black.
    if is_light() {
        Color32::from_black_alpha(
            (alpha.clamp(0.0, 1.0) * if alpha < 0.3 { 150.0 } else { 235.0 }) as u8,
        )
    } else {
        white(alpha)
    }
}

pub fn regular(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}

fn weight(size: f32, name: &'static str) -> FontId {
    FontId::new(size, FontFamily::Name(name.into()))
}

pub fn medium(size: f32) -> FontId {
    weight(size, "medium")
}

pub fn semibold(size: f32) -> FontId {
    weight(size, "semibold")
}

pub fn bold(size: f32) -> FontId {
    weight(size, "bold")
}

pub fn heavy(size: f32) -> FontId {
    weight(size, "extrabold")
}

pub fn install(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::empty();
    let files: [(&str, &'static [u8]); 5] = [
        (
            "regular",
            include_bytes!("../../assets/fonts/inter_regular.ttf"),
        ),
        (
            "medium",
            include_bytes!("../../assets/fonts/inter_medium.ttf"),
        ),
        (
            "semibold",
            include_bytes!("../../assets/fonts/inter_semibold.ttf"),
        ),
        ("bold", include_bytes!("../../assets/fonts/inter_bold.ttf")),
        (
            "extrabold",
            include_bytes!("../../assets/fonts/inter_extrabold.ttf"),
        ),
    ];
    for (name, bytes) in files {
        fonts
            .font_data
            .insert(name.into(), Arc::new(egui::FontData::from_static(bytes)));
        fonts
            .families
            .insert(FontFamily::Name(name.into()), vec![name.into()]);
    }
    fonts
        .families
        .insert(FontFamily::Proportional, vec!["regular".into()]);
    fonts
        .families
        .insert(FontFamily::Monospace, vec!["regular".into()]);
    ctx.set_fonts(fonts);
    style(ctx);
}

/// Styles the widgets egui draws itself.
pub fn style(ctx: &egui::Context) {
    let _plain = on_cover(false);
    ctx.set_theme(if is_light() {
        egui::Theme::Light
    } else {
        egui::Theme::Dark
    });
    ctx.all_styles_mut(|style| {
        style.interaction.selectable_labels = false;
        style.spacing.item_spacing = egui::Vec2::ZERO;
        style.spacing.menu_margin = egui::Margin::same(6);
        style.spacing.button_padding = egui::vec2(10.0, 5.0);
        style.spacing.scroll = egui::style::ScrollStyle::floating();
        style
            .text_styles
            .insert(egui::TextStyle::Body, regular(14.0));
        style
            .text_styles
            .insert(egui::TextStyle::Button, regular(13.5));
        let visuals = &mut style.visuals;
        visuals.override_text_color = Some(fg());
        visuals.panel_fill = bg();
        visuals.window_fill = if is_light() {
            Color32::WHITE
        } else {
            card_fill()
        };
        visuals.window_stroke = egui::Stroke::new(1.0, border());
        visuals.menu_corner_radius = 10.into();
        visuals.extreme_bg_color = card_fill();
        visuals.selection.bg_fill = if is_light() {
            card_high()
        } else {
            Color32::from_rgb(70, 70, 76)
        };
        visuals.selection.stroke.color = fg();
        visuals.popup_shadow = egui::Shadow {
            offset: [0, 8],
            blur: 24,
            spread: 0,
            color: Color32::from_black_alpha(if is_light() { 50 } else { 140 }),
        };
        for widget in [
            &mut visuals.widgets.inactive,
            &mut visuals.widgets.hovered,
            &mut visuals.widgets.active,
            &mut visuals.widgets.open,
        ] {
            widget.corner_radius = 6.into();
            widget.bg_stroke = egui::Stroke::NONE;
            widget.expansion = 0.0;
        }
        visuals.widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
        visuals.widgets.hovered.weak_bg_fill = card_high();
        visuals.widgets.open.weak_bg_fill = card_high();
        visuals.widgets.active.weak_bg_fill = border();
    });
}

pub fn raster(icon: Icon, pixels: u32) -> Option<egui::ColorImage> {
    use resvg::{tiny_skia, usvg};
    let tree = usvg::Tree::from_data(
        icon.svg(),
        &usvg::Options::default(),
        &usvg::Resolvers::default(),
    )
    .ok()?;
    let mut map = tiny_skia::Pixmap::new(pixels, pixels)?;
    let scale = pixels as f32 / tree.size().width().max(tree.size().height());
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut map.as_mut(),
    );
    Some(egui::ColorImage::from_rgba_premultiplied(
        [pixels as usize; 2],
        map.data(),
    ))
}

/// RGBA bytes that aren't multiplied by their alpha, as window and tray icons need them.
pub fn icon_bytes(image: &egui::ColorImage) -> Vec<u8> {
    image
        .pixels()
        .iter()
        .flat_map(|pixel| pixel.to_srgba_unmultiplied())
        .collect()
}

/// The picture of the window in the taskbar. The window library would set it again in every frame if
/// it weren't the same copy.
pub fn window_icon() -> Arc<egui::IconData> {
    const SIZE: u32 = 256;
    static ICON: LazyLock<Arc<egui::IconData>> = LazyLock::new(|| {
        let icon = raster(Icon::LogoDark, SIZE).map(|image| egui::IconData {
            rgba: icon_bytes(&image),
            width: SIZE,
            height: SIZE,
        });
        Arc::new(icon.unwrap_or_default())
    });
    ICON.clone()
}

pub fn rasterize_svg(svg: &[u8], width: u32, height: u32) -> Option<egui::ColorImage> {
    use resvg::{tiny_skia, usvg};
    let tree =
        usvg::Tree::from_data(svg, &usvg::Options::default(), &usvg::Resolvers::default()).ok()?;
    let mut map = tiny_skia::Pixmap::new(width, height)?;
    let scale = tiny_skia::Transform::from_scale(
        width as f32 / tree.size().width(),
        height as f32 / tree.size().height(),
    );
    resvg::render(&tree, scale, &mut map.as_mut());
    Some(egui::ColorImage::from_rgba_premultiplied(
        [width as usize, height as usize],
        map.data(),
    ))
}

/// A square on whole pixels, and its width in pixels. Pictures drawn there stay sharp.
pub fn snap_to_pixels(painter: &egui::Painter, center: egui::Pos2, size: f32) -> (egui::Rect, u32) {
    let ppp = painter.pixels_per_point();
    let pixels = ((size * ppp).round() as u32).clamp(4, 1024);
    let size = egui::Vec2::splat(pixels as f32 / ppp);
    let min = center - size / 2.0;
    let min = egui::pos2((min.x * ppp).round() / ppp, (min.y * ppp).round() / ppp);
    (egui::Rect::from_min_size(min, size), pixels)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_arm_and_its_mount_are_valid_drawings() {
        for svg in [
            include_bytes!("../../assets/images/arm.svg").as_slice(),
            include_bytes!("../../assets/images/mount.svg"),
        ] {
            assert!(
                rasterize_svg(svg, 200, 100)
                    .unwrap()
                    .pixels()
                    .iter()
                    .filter(|p| p.a() > 200)
                    .count()
                    > 500
            );
        }
    }

    #[test]
    fn every_icon_draws_something() {
        for icon in Icon::ALL {
            let image = raster(*icon, 48).unwrap_or_else(|| panic!("{icon:?} is not a valid SVG"));
            assert!(
                image.pixels().iter().filter(|p| p.a() > 100).count() > 20,
                "{icon:?} is blank"
            );
        }
    }
}
