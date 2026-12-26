//! The words of a line lighting up as they are sung.
use super::*;
use crate::lyrics::Word;
use egui::{Galley, epaint::text::PlacedRow};

/// How much of a line has been sung, in letters.
pub fn sung_letters(line: &str, words: &[Word], now_ms: u64) -> f32 {
    let letters = |bytes: usize| line.get(..bytes).unwrap_or(line).chars().count() as f32;
    let Some(current) = words.iter().rposition(|word| word.start_ms <= now_ms) else {
        return 0.0;
    };
    let word = &words[current];
    let end = words.get(current + 1).map_or(line.len(), |next| next.start);
    let length = word.end_ms.saturating_sub(word.start_ms).max(1);
    let done = (now_ms - word.start_ms) as f32 / length as f32;
    egui::lerp(letters(word.start)..=letters(end), done.min(1.0))
}

pub fn is_line_over(words: &[Word], now_ms: u64) -> bool {
    words.last().is_none_or(|word| word.end_ms <= now_ms)
}

/// Colours each letter by whether it has been sung, with a soft edge in between.
pub fn color_sung(galley: &Galley, sung: f32, color: impl Fn(f32) -> Color32) -> Arc<Galley> {
    let mut galley = galley.clone();
    let mut letters_above = 0.0;
    for placed in &mut galley.rows {
        let letters = placed.row.glyphs.len() as f32;
        let edge = sung_until(placed, sung - letters_above);
        letters_above += letters;
        let softness = placed.row.size.y * 0.5;
        let width = placed.row.size.x.max(1.0);
        // Beyond both ends, so that a row starts out dark and ends up bright all over.
        let edge = egui::remap(edge, 0.0..=width, -softness..=width + softness);
        let visuals = &mut Arc::make_mut(&mut placed.row).visuals;
        let glyphs = visuals.glyph_vertex_range.clone();
        for vertex in &mut visuals.mesh.vertices[glyphs] {
            let lit = (edge + softness - vertex.pos.x) / (2.0 * softness);
            vertex.color = color(lit.clamp(0.0, 1.0));
        }
    }
    Arc::new(galley)
}

/// Where in the row that many letters end.
fn sung_until(placed: &PlacedRow, letters: f32) -> f32 {
    let row = &placed.row;
    if letters <= 0.0 {
        return 0.0;
    }
    match row.glyphs.get(letters as usize) {
        Some(glyph) => glyph.pos.x + glyph.advance_width * letters.fract(),
        None => row.size.x,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LINE: &str = "Дуу go on";

    fn words() -> [Word; 3] {
        let word = |start, start_ms, end_ms| Word {
            start,
            start_ms,
            end_ms,
        };
        [word(0, 100, 200), word(7, 200, 400), word(10, 1000, 1100)]
    }

    #[test]
    fn words_are_sung_one_after_the_other() {
        let sung = |now| sung_letters(LINE, &words(), now);
        assert_eq!([sung(0), sung(100), sung(150)], [0.0, 0.0, 2.0]);
        assert_eq!([sung(200), sung(300)], [4.0, 5.5]);
        assert_eq!([sung(400), sung(999)], [7.0, 7.0], "it waits for the last");
        assert_eq!(sung(5000), 9.0);
        assert!(!is_line_over(&words(), 999) && is_line_over(&words(), 1100));
        assert!(is_line_over(&[], 0));
    }

    #[test]
    fn saved_words_that_dont_fit_the_line_do_no_harm() {
        let mut wrong = words();
        wrong[1].start = 1; // In the middle of a letter.
        wrong[2].start = 99;
        for now in [150, 250, 1050] {
            assert!(sung_letters(LINE, &wrong, now) <= 9.0);
        }
    }

    #[test]
    fn a_wrapped_line_lights_up_row_by_row() {
        let ctx = egui::Context::default();
        let mut brightness = vec![];
        let mut output = ctx.run_ui(Default::default(), |ui| {
            let line = "one two three four five six".to_owned();
            let half = line.len() as f32 / 2.0;
            let font = egui::FontId::proportional(20.0);
            let galley = ui.painter().layout(line, font, Color32::PLACEHOLDER, 120.0);
            let lit = color_sung(&galley, half, white);
            brightness = lit
                .rows
                .iter()
                .map(|placed| {
                    let visuals = &placed.row.visuals;
                    let letters = &visuals.mesh.vertices[visuals.glyph_vertex_range.clone()];
                    let alphas = letters.iter().map(|v| v.color.a());
                    (alphas.clone().min().unwrap(), alphas.max().unwrap())
                })
                .collect();
        });
        output.textures_delta.clear();
        assert!(brightness.len() > 1, "{brightness:?}");
        assert_eq!(brightness[0], (255, 255));
        assert_eq!(brightness.last().unwrap().0, 0);
    }
}
