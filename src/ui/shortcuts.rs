//! The list of keyboard shortcuts.
use super::*;
use crate::platform::{ALT_KEY, COMMAND_KEY, DELETE_KEY};

const PLAYING: &[Shortcut] = &[
    ("Play or pause", &["Space"]),
    ("Next song", &[COMMAND_KEY, "→"]),
    ("Previous song", &[COMMAND_KEY, "←"]),
    ("Louder", &[COMMAND_KEY, "↑"]),
    ("Quieter", &[COMMAND_KEY, "↓"]),
];
const IN_A_LIST: &[Shortcut] = &[
    ("Play the selected song", &["Enter"]),
    ("Select all", &[COMMAND_KEY, "A"]),
    ("Remove from the playlist", &[DELETE_KEY]),
    ("Undo removing", &[COMMAND_KEY, "Z"]),
];
const GETTING_AROUND: &[Shortcut] = &[
    ("Search", &[COMMAND_KEY, "F"]),
    ("Lyrics", &[COMMAND_KEY, "L"]),
    ("Queue", &[COMMAND_KEY, "U"]),
    ("Mini player", &[COMMAND_KEY, "M"]),
    ("Back", &[ALT_KEY, "←"]),
    ("Forward", &[ALT_KEY, "→"]),
    ("Move to the next button", &["Tab"]),
    ("Full screen", &["F11"]),
    ("Close the big player", &["Esc"]),
    ("Quit", &[COMMAND_KEY, "Q"]),
];
const COLUMN_WIDTH: f32 = 300.0;
const ROW_HEIGHT: f32 = 31.0;
const HEADING_HEIGHT: f32 = 34.0;

type Shortcut = (&'static str, &'static [&'static str]);

impl App {
    /// The mini player has no room for them.
    pub fn open_shortcuts(&mut self, ctx: &egui::Context) {
        if ctx.viewport_id() == ViewportId::ROOT && self.dialog.is_none() && self.account.is_some()
        {
            self.dialog = Some((Dialog::Shortcuts, String::new()));
        }
    }

    /// Returns whether the window stays open.
    pub fn shortcuts_body(&mut self, ui: &mut Ui) -> bool {
        let size = vec2(
            COLUMN_WIDTH * 2.0 + 88.0,
            64.0 + column_height(&[PLAYING, IN_A_LIST]) + 24.0,
        );
        let (card, _) = ui.allocate_exact_size(size, Sense::hover());
        text_line(
            ui,
            card.min + vec2(28.0, 34.0),
            Align2::LEFT_CENTER,
            COLUMN_WIDTH,
            "Keyboard shortcuts",
            bold(19.0),
            fg(),
        );
        let close = pos2(card.right() - 32.0, card.top() + 34.0);
        let closed = self
            .icon_button(ui, "close", Icon::Close, close, 14.0, dim(), "Close (Esc)")
            .clicked();
        let left = card.min + vec2(28.0, 64.0);
        let y = draw_shortcut_list(ui, left, "Playing", PLAYING);
        draw_shortcut_list(ui, pos2(left.x, y), "In a list", IN_A_LIST);
        let right = left + vec2(COLUMN_WIDTH + 32.0, 0.0);
        draw_shortcut_list(ui, right, "Getting around", GETTING_AROUND);
        !closed
    }
}

fn column_height(lists: &[&[Shortcut]]) -> f32 {
    let list_height = |list: &&[Shortcut]| HEADING_HEIGHT + list.len() as f32 * ROW_HEIGHT;
    lists.iter().map(list_height).sum()
}

/// Returns where the next list starts.
fn draw_shortcut_list(ui: &Ui, at: Pos2, heading: &str, shortcuts: &[Shortcut]) -> f32 {
    text_line(
        ui,
        at + vec2(0.0, HEADING_HEIGHT / 2.0),
        Align2::LEFT_CENTER,
        COLUMN_WIDTH,
        heading,
        semibold(13.0),
        dim(),
    );
    let mut y = at.y + HEADING_HEIGHT;
    for (what, keys) in shortcuts {
        let middle = y + ROW_HEIGHT / 2.0;
        let mut right = at.x + COLUMN_WIDTH;
        for key in keys.iter().rev() {
            right = paint_key_cap(ui, pos2(right, middle), key) - 5.0;
        }
        text_line(
            ui,
            pos2(at.x, middle),
            Align2::LEFT_CENTER,
            right - at.x - 8.0,
            what,
            regular(14.0),
            fg(),
        );
        y += ROW_HEIGHT;
    }
    y
}

/// Returns its left edge.
fn paint_key_cap(ui: &Ui, right: Pos2, name: &str) -> f32 {
    let galley = ui
        .painter()
        .layout_no_wrap(name.to_owned(), medium(12.5), mild());
    let size = vec2((galley.size().x + 16.0).max(24.0), 24.0);
    let cap = Align2::RIGHT_CENTER.anchor_size(right, size);
    ui.painter().rect(
        cap,
        6.0,
        card_high(),
        Stroke::new(1.0, border()),
        StrokeKind::Inside,
    );
    ui.painter()
        .galley(cap.center() - galley.size() / 2.0, galley, mild());
    cap.left()
}
