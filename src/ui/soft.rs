//! The blurred visualizer. It is made of triangles that get dimmer away from the shape, which takes
//! far less time than blurring an image.
use super::theme::white;
use eframe::egui::{
    self, Color32, ColorImage, Mesh, Pos2, Rect, TextureHandle, TextureId, TextureOptions, pos2,
};
use std::f32::consts::TAU;

/// Where the light of a blurred edge is worked out, as parts of the blur's spread.
const ROWS: [f32; 13] = [
    -3.0, -2.2, -1.6, -1.1, -0.7, -0.35, 0.0, 0.35, 0.7, 1.1, 1.6, 2.2, 3.0,
];

/// How far the blur spreads, on the scale of Ghostly for Android.
fn spread(blur: u8) -> f32 {
    blur as f32 * 0.577 + 0.5
}

/// `line` and `fill` give the light at a height.
pub fn wave_mesh(
    points: &[Pos2],
    bottom: f32,
    blur: u8,
    thick: f32,
    line: impl Fn(f32) -> f32,
    fill: impl Fn(f32) -> f32,
) -> Mesh {
    let sigma = spread(blur);
    let mut mesh = Mesh::default();
    for (i, point) in points.iter().enumerate() {
        let (before, after) = (
            points[i.saturating_sub(1)],
            points[(i + 1).min(points.len() - 1)],
        );
        let slope = (after.y - before.y) / (after.x - before.x).max(0.01);
        // A steep line is taller, so its blur is as well.
        let tall = sigma * (1.0 + slope * slope).sqrt();
        let light = |y: f32| {
            let away = (y - point.y) / tall;
            let glow = (-away * away / 2.0).exp() * thick / (sigma * TAU.sqrt());
            line(point.y) * glow + fill(y) * part_below(away)
        };
        let rows = ROWS.iter().map(|row| (point.y + row * tall).min(bottom));
        for y in rows.chain([bottom]) {
            mesh.colored_vertex(pos2(point.x, y), white(light(y).clamp(0.0, 1.0)));
        }
    }
    let rows = ROWS.len() as u32 + 1;
    for column in 1..points.len() as u32 {
        for row in 1..rows {
            let i = column * rows + row;
            mesh.add_triangle(i - rows - 1, i - rows, i - 1);
            mesh.add_triangle(i - rows, i - 1, i);
        }
    }
    mesh
}

/// How much of a blurred edge has begun `away` from it: from 0 above to 1 below.
fn part_below(away: f32) -> f32 {
    1.0 / (1.0 + (-1.7 * away).exp())
}

/// `light` gives the light of a bar at a height. The bars are equally wide, and `side_blur` comes
/// from `side_blur_texture`.
pub fn bars_mesh(
    bars: &[Rect],
    blur: u8,
    side_blur: TextureId,
    light: impl Fn(&Rect, f32) -> f32,
) -> Mesh {
    let sigma = spread(blur);
    let mut mesh = Mesh::with_texture(side_blur);
    for bar in bars {
        let sides = bar.expand2(egui::vec2(sigma * 3.0, 0.0)).x_range();
        let middle = light_across(0.0, bar.width() / sigma);
        let first = mesh.vertices.len() as u32;
        let rows = ROWS
            .iter()
            .map(|row| (bar.top() + row * sigma).min(bar.bottom()));
        for (row, y) in (0..).zip(rows.chain([bar.bottom()])) {
            let light = light(bar, y) * part_below((y - bar.top()) / sigma) * middle;
            for (x, u) in [(sides.min, 0.0), (sides.max, 1.0)] {
                mesh.vertices.push(egui::epaint::Vertex {
                    pos: pos2(x, y),
                    uv: pos2(u, 0.5),
                    color: white(light.clamp(0.0, 1.0)),
                });
            }
            if row > 0 {
                let i = first + row * 2;
                mesh.add_triangle(i - 2, i - 1, i);
                mesh.add_triangle(i - 1, i, i + 1);
            }
        }
    }
    mesh
}

/// The light of a blurred bar from its left to its right, brightest in the middle.
pub fn side_blur_texture(ctx: &egui::Context, id: &str, bar_width: f32, blur: u8) -> TextureId {
    const PIXELS: usize = 64;
    let id = egui::Id::unique(("side-blur", id));
    let made_for = (blur, bar_width);
    type Kept = ((u8, f32), TextureHandle);
    if let Some((settings, texture)) = ctx.data(|d| d.get_temp::<Kept>(id))
        && settings == made_for
    {
        return texture.id();
    }
    let width = bar_width / spread(blur);
    let pixels = (0..PIXELS).map(|i| {
        let from_middle = ((i as f32 + 0.5) / PIXELS as f32 - 0.5) * (width + 6.0);
        let light = light_across(from_middle, width) / light_across(0.0, width);
        Color32::from_white_alpha((light * 255.0).round() as u8)
    });
    let image = ColorImage::new([PIXELS, 1], pixels.collect());
    let texture = ctx.load_texture("side-blur", image, TextureOptions::LINEAR);
    let shown = texture.id();
    ctx.data_mut(|d| d.insert_temp::<Kept>(id, (made_for, texture)));
    shown
}

/// The light of a blurred bar this far from its middle. Both are parts of the blur's spread.
fn light_across(from_middle: f32, width: f32) -> f32 {
    part_below(from_middle + width / 2.0) - part_below(from_middle - width / 2.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_blurred_wave_is_brightest_at_its_line_and_dark_above_it() {
        let points = [pos2(0.0, 50.0), pos2(10.0, 50.0), pos2(20.0, 50.0)];
        let mesh = wave_mesh(&points, 100.0, 3, 1.6, |_| 0.5, |_| 0.1);
        let light = |row: usize| mesh.vertices[row].color.a();
        assert!(light(0) <= 1);
        assert!(light(6) > light(3) && light(6) > light(9));
        assert_eq!(light(13), white(0.1).a());
        assert!(mesh.is_valid());
    }

    #[test]
    fn a_blurred_bar_fades_in_at_its_top_and_ends_at_its_bottom() {
        let bar = Rect::from_min_max(pos2(20.0, 30.0), pos2(40.0, 100.0));
        let mesh = bars_mesh(&[bar, bar], 2, TextureId::default(), |_, _| 0.5);
        let light = |row: usize| mesh.vertices[row * 2].color.a();
        assert!(light(0) <= 1);
        assert!(light(6).abs_diff(white(0.25).a()) <= 1, "half at the edge");
        assert!(light(13).abs_diff(white(0.5).a()) <= 1);
        assert_eq!(mesh.calc_bounds().bottom(), bar.bottom());
        assert!(mesh.is_valid());
    }

    #[test]
    fn blur_spreads_the_light_of_a_bar_without_losing_any() {
        for width in [0.3, 1.0, 4.0] {
            let step = 0.01;
            let steps = ((width + 6.0) / step) as i32;
            let places = (0..steps).map(|i| (i - steps / 2) as f32 * step);
            let sum: f32 = places.map(|x| light_across(x, width) * step).sum();
            assert!((sum / width - 1.0).abs() < 0.03, "{width}: {sum}");
        }
    }
}
