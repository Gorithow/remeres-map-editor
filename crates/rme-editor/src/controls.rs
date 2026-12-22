//! Small GUI controls ported headlessly: `NumberTextCtrl`
//! (`numbertextctrl.cpp`), `PositionCtrl` (`positionctrl.cpp`),
//! `DCButton` (`dcbutton.cpp`) and the `DatDebugView` list model
//! (`dat_debug_view.cpp`). The egui widgets in `rme-app` render
//! these states; every behavioural quirk of the wx originals lives
//! here so it can be tested without a window.

use rme_core::{Position, MAP_MAX_HEIGHT, MAP_MAX_LAYER, MAP_MAX_WIDTH};
use rme_data::ItemGroup;

/// `NumberTextCtrl::TextFilterDigits`: keep ASCII digits only
/// (a minus sign is stripped like any other character).
pub fn text_filter_digits(text: &str) -> String {
    text.chars().filter(|c| c.is_ascii_digit()).collect()
}

/// `wxString::ToLong`: `strtol` semantics — leading whitespace is
/// skipped, then an optional sign and digits must consume the
/// whole string; trailing junk or overflow fails.
pub fn wx_string_to_long(text: &str) -> Option<i64> {
    text.trim_start_matches([' ', '\t', '\n', '\x0b', '\x0c', '\r'])
        .parse::<i64>()
        .ok()
}

/// `wxString::ToInt`: as `ToLong`, but the value must also fit
/// an `int`.
pub fn wx_string_to_int(text: &str) -> Option<i64> {
    wx_string_to_long(text)
        .filter(|value| i64::from(i32::MIN) <= *value && *value <= i64::from(i32::MAX))
}

/// One `NumberTextCtrl`: a text field that only allows digits,
/// clamping to `[min, max]` on Enter / focus loss and reverting
/// to the last in-range value when left empty.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NumberTextCtrl {
    pub text: String,
    pub min_value: i64,
    pub max_value: i64,
    pub last_value: i64,
    pub enabled: bool,
}

impl NumberTextCtrl {
    pub fn new(value: i64, min_value: i64, max_value: i64) -> Self {
        Self {
            text: value.to_string(),
            min_value,
            max_value,
            last_value: value,
            enabled: true,
        }
    }

    /// `EVT_TEXT` handler: typing or pasting strips non-digits
    /// immediately (`ChangeValue`, so no recursive event).
    pub fn ensure_only_numbers(&mut self) {
        self.text = text_filter_digits(&self.text);
    }

    /// Simulate a user edit: the new text lands, then the
    /// `EVT_TEXT` filter runs over it.
    pub fn user_edit(&mut self, text: &str) {
        self.text = text.to_owned();
        self.ensure_only_numbers();
    }

    /// `OnKillFocus` / `OnTextEnter`.
    pub fn check_range(&mut self) {
        let filtered = text_filter_digits(&self.text);
        let new_text = match filtered.parse::<i64>() {
            // An overflowing digit string fails `ToLong` in the
            // original and reverts, like an empty field.
            Ok(value) if !filtered.is_empty() => {
                // Original CheckRange order: below min wins even
                // when min > max (an inverted range picks min,
                // it does not panic like i64::clamp).
                let clamped = if value < self.min_value {
                    self.min_value
                } else if value > self.max_value {
                    self.max_value
                } else {
                    value
                };
                self.last_value = clamped;
                clamped.to_string()
            }
            _ => self.last_value.to_string(),
        };
        if new_text != self.text {
            self.text = new_text;
        }
    }

    /// `SetIntValue`: `SetValue` generates `EVT_TEXT`, so the
    /// digit filter runs over the formatted value too (a negative
    /// value loses its minus). `lastValue` is not updated.
    pub fn set_int_value(&mut self, value: i64) {
        self.text = value.to_string();
        self.ensure_only_numbers();
    }

    /// `GetIntValue`: `ToLong` of the raw text, 0 when unparsable
    /// (leading whitespace parses, trailing junk does not).
    pub fn get_int_value(&self) -> i64 {
        wx_string_to_long(&self.text).unwrap_or(0)
    }

    /// `SetMinValue` / `SetMaxValue`: no-op when unchanged,
    /// otherwise the field re-clamps immediately.
    pub fn set_min_value(&mut self, value: i64) {
        if value == self.min_value {
            return;
        }
        self.min_value = value;
        self.check_range();
    }

    pub fn set_max_value(&mut self, value: i64) {
        if value == self.max_value {
            return;
        }
        self.max_value = value;
        self.check_range();
    }

    /// `wxWindow::Enable`: returns true only when the state
    /// actually changed (the `PositionCtrl::Enable` short-circuit
    /// depends on it).
    pub fn enable(&mut self, enable: bool) -> bool {
        let changed = self.enabled != enable;
        self.enabled = enable;
        changed
    }
}

/// `posFromClipboard` text parsing (`common.cpp`): only texts
/// shorter than 50 bytes are considered; the first three digit
/// runs become x/y/z (a fourth run is ignored once the third is
/// terminated by a separator, and exactly three runs are needed).
pub fn parse_clipboard_position(text: &str) -> Option<(i64, i64, i64)> {
    if text.len() >= 50 {
        return None;
    }
    let bytes = text.as_bytes();
    let mut values: Vec<i64> = Vec::new();
    let mut current = String::new();
    let mut in_number = false;
    for (index, &byte) in bytes.iter().enumerate() {
        if byte.is_ascii_digit() {
            current.push(byte as char);
            in_number = true;
            if index + 1 == bytes.len() {
                values.push(i64::from(crate::common::ws2i(&current)));
            }
        } else if in_number {
            // `ws2i`: a run outside `long` reads as 0, one that
            // fits `long` but not `int` truncates.
            values.push(i64::from(crate::common::ws2i(&current)));
            current.clear();
            in_number = false;
            if values.len() >= 3 {
                break;
            }
        }
    }
    if values.len() == 3 {
        Some((values[0], values[1], values[2]))
    } else {
        None
    }
}

/// `PositionCtrl` layout (`positionctrl.cpp`): a horizontal
/// `wxStaticBoxSizer` labelled with the constructor label,
/// holding the X/Y/Z fields at proportions 2/2/1 with 5 px
/// left+bottom padding (plus right on Z); the fields are
/// 60/60/35 px wide and 20 px high, named "X"/"Y"/"Z".
pub const POSITION_CTRL_FIELD_NAMES: [&str; 3] = ["X", "Y", "Z"];
pub const POSITION_CTRL_FIELD_WIDTHS: [f32; 3] = [60.0, 60.0, 35.0];
pub const POSITION_CTRL_FIELD_HEIGHT: f32 = 20.0;
pub const POSITION_CTRL_PROPORTIONS: [i32; 3] = [2, 2, 1];
pub const POSITION_CTRL_PADDING: f32 = 5.0;

/// One `PositionCtrl`: labelled X/Y/Z `NumberTextCtrl`s (60/60/35
/// px wide in the original), each pasting a clipboard position
/// into all three fields when the clipboard parses as one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PositionCtrl {
    pub label: String,
    pub x_field: NumberTextCtrl,
    pub y_field: NumberTextCtrl,
    pub z_field: NumberTextCtrl,
}

impl PositionCtrl {
    pub fn new(label: &str, x: i64, y: i64, z: i64) -> Self {
        Self::with_max(label, x, y, z, MAP_MAX_WIDTH, MAP_MAX_HEIGHT, MAP_MAX_LAYER)
    }

    pub fn with_max(
        label: &str,
        x: i64,
        y: i64,
        z: i64,
        max_x: i32,
        max_y: i32,
        max_z: i32,
    ) -> Self {
        Self {
            label: label.to_owned(),
            x_field: NumberTextCtrl::new(x, 0, i64::from(max_x)),
            y_field: NumberTextCtrl::new(y, 0, i64::from(max_y)),
            z_field: NumberTextCtrl::new(z, 0, i64::from(max_z)),
        }
    }

    pub fn get_position(&self) -> Position {
        Position::new(
            self.x_field.get_int_value() as i32,
            self.y_field.get_int_value() as i32,
            self.z_field.get_int_value() as i32,
        )
    }

    pub fn set_position(&mut self, position: Position) {
        self.x_field.set_int_value(i64::from(position.x));
        self.y_field.set_int_value(i64::from(position.y));
        self.z_field.set_int_value(i64::from(position.z));
    }

    /// `PositionCtrl::Enable` is
    /// `x->Enable(e) && y->Enable(e) && z->Enable(e)`: wx
    /// `Enable` returns false when nothing changed, so enabling
    /// an already-enabled X field short-circuits and Y/Z are
    /// never touched. Preserved verbatim.
    pub fn enable(&mut self, enable: bool) -> bool {
        self.x_field.enable(enable) && self.y_field.enable(enable) && self.z_field.enable(enable)
    }

    /// `OnClipboardText` + `clipboardPositionToFields`: when the
    /// pasted text parses as a position all three fields take it
    /// (through `SetIntValue`, so no clamping until focus loss)
    /// and the paste itself is swallowed; otherwise the caller
    /// lets the normal paste happen.
    pub fn paste_clipboard_text(&mut self, text: &str) -> bool {
        match parse_clipboard_position(text) {
            Some((x, y, z)) => {
                self.x_field.set_int_value(x);
                self.y_field.set_int_value(y);
                self.z_field.set_int_value(z);
                true
            }
            None => false,
        }
    }
}

/// `DC_BTN_NORMAL` / `DC_BTN_TOGGLE`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DcButtonKind {
    Normal,
    Toggle,
}

/// `RenderSize`: the sprite size a `DCButton` draws. The 64x64
/// variant sizes the panel 68x68 but its paint branch is empty in
/// the original — the sprite is never drawn, and the bevel is
/// drawn at the 20x20 default size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DcRenderSize {
    Size16,
    Size32,
    Size64,
}

impl DcRenderSize {
    /// Panel size from the constructor.
    pub fn panel_px(self) -> i32 {
        match self {
            Self::Size16 => 20,
            Self::Size32 => 36,
            Self::Size64 => 68,
        }
    }

    /// Bevel/black-square size from `OnPaint` (64x64 keeps the
    /// 20x20 initialiser — original bug, preserved).
    pub fn paint_px(self) -> i32 {
        match self {
            Self::Size32 => 36,
            Self::Size16 | Self::Size64 => 20,
        }
    }

    /// Sprite edge drawn at (2, 2); `None` for 64x64 (empty
    /// branch in the original).
    pub fn sprite_px(self) -> Option<i32> {
        match self {
            Self::Size16 => Some(16),
            Self::Size32 => Some(32),
            Self::Size64 => None,
        }
    }
}

/// `EDITOR_SPRITE_SELECTION_MARKER` (`sprites.h`): the navy
/// checkerboard overlay `DCButton::SetValue` shows on a pressed
/// toggle when `USE_GUI_SELECTION_SHADOW` is on.
pub const EDITOR_SPRITE_SELECTION_MARKER: i32 = -1000;

/// Bevel pen colours from `DCButton::OnPaint`.
pub const DC_HIGHLIGHT: (u8, u8, u8) = (0xFF, 0xFF, 0xFF);
pub const DC_DARK_HIGHLIGHT: (u8, u8, u8) = (0xD4, 0xD0, 0xC8);
pub const DC_LIGHT_SHADOW: (u8, u8, u8) = (0x80, 0x80, 0x80);
pub const DC_SHADOW: (u8, u8, u8) = (0x40, 0x40, 0x40);

/// One `DCButton`: a black square with a bevel (sunken when a
/// toggle is pressed), a sprite and an optional overlay sprite.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DcButton {
    pub kind: DcButtonKind,
    pub size: DcRenderSize,
    /// Pressed state (toggles only; `GetValue` asserts the kind).
    pub state: bool,
    /// Sprite id, `None` for id 0 / no sprite. Editor sprites
    /// are negative (`sprites.h`).
    pub sprite_id: Option<i32>,
    pub overlay_id: Option<i32>,
}

impl DcButton {
    /// The default constructor: normal, 16x16, no sprite (its
    /// panel is 36x36 in the original despite the 16x16 size —
    /// a wx layout detail the egui widget does not reproduce).
    pub fn new() -> Self {
        Self {
            kind: DcButtonKind::Normal,
            size: DcRenderSize::Size16,
            state: false,
            sprite_id: None,
            overlay_id: None,
        }
    }

    pub fn with_sprite(kind: DcButtonKind, size: DcRenderSize, sprite_id: i32) -> Self {
        let mut button = Self {
            kind,
            size,
            state: false,
            sprite_id: None,
            overlay_id: None,
        };
        button.set_sprite(sprite_id);
        button
    }

    /// `SetSprite`: id 0 clears, anything else (editor sprites
    /// included) is looked up.
    pub fn set_sprite(&mut self, sprite_id: i32) {
        self.sprite_id = (sprite_id != 0).then_some(sprite_id);
    }

    /// `SetValue` (toggles only). The original compares the new
    /// value against itself (`bool oldval = val`), so the
    /// overlay-refresh branch always runs: pressed + selection
    /// shadow shows the marker, anything else clears it.
    pub fn set_value(&mut self, value: bool, use_selection_shadow: bool) {
        debug_assert_eq!(self.kind, DcButtonKind::Toggle);
        self.state = value;
        self.overlay_id = if self.state && use_selection_shadow {
            Some(EDITOR_SPRITE_SELECTION_MARKER)
        } else {
            None
        };
    }

    pub fn get_value(&self) -> bool {
        debug_assert_eq!(self.kind, DcButtonKind::Toggle);
        self.state
    }

    /// `OnClick`: a toggle flips itself (through `SetValue`, so
    /// the overlay follows) before the click event fires; a
    /// normal button only fires. Returns the event kind name
    /// (`wxEVT_COMMAND_TOGGLEBUTTON_CLICKED` /
    /// `wxEVT_COMMAND_BUTTON_CLICKED`).
    pub fn click(&mut self, use_selection_shadow: bool) -> &'static str {
        if self.kind == DcButtonKind::Toggle {
            let flipped = !self.state;
            self.set_value(flipped, use_selection_shadow);
            "wxEVT_COMMAND_TOGGLEBUTTON_CLICKED"
        } else {
            "wxEVT_COMMAND_BUTTON_CLICKED"
        }
    }

    /// Whether `OnPaint` draws the sunken bevel: a pressed
    /// toggle. (It calls `GetValue`, whose assert a normal
    /// button would trip in debug builds; the `type ==` check
    /// short-circuits first.)
    pub fn sunken(&self) -> bool {
        self.kind == DcButtonKind::Toggle && self.state
    }

    /// Whether the overlay sprite is drawn: `OnPaint` draws it
    /// only inside `if (sprite)`, over a pressed toggle.
    pub fn overlay_drawn(&self) -> bool {
        self.sprite_id.is_some() && self.overlay_id.is_some() && self.sunken()
    }
}

impl Default for DcButton {
    fn default() -> Self {
        Self::new()
    }
}

/// `ReplaceItemsButton` (`replace_items_window.cpp`): a 32x32
/// toggle `DCButton` bound to an item id. The dialog connects its
/// own `wxEVT_LEFT_DOWN` handler on the button, which shadows
/// `DCButton::OnClick` in wx's handler search (the dialog handler
/// does not `Skip`), so clicking opens the Find Item dialog
/// without flipping the toggle — the button never shows pressed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplaceItemsButton {
    pub button: DcButton,
    item_id: u16,
}

impl ReplaceItemsButton {
    pub fn new() -> Self {
        Self {
            button: DcButton::with_sprite(DcButtonKind::Toggle, DcRenderSize::Size32, 0),
            item_id: 0,
        }
    }

    pub fn item_id(&self) -> u16 {
        self.item_id
    }

    /// `SetItemId`: setting the id it already holds is a no-op
    /// (the sprite is not re-resolved even if the database
    /// changed under it); a known type shows its client-id
    /// sprite, id 0 or an unknown type clears it. `lookup`
    /// resolves an item id to `(client_id, group)` for types
    /// that exist (`it.id != 0` in the original).
    pub fn set_item_id(&mut self, id: u16, lookup: impl Fn(u16) -> Option<(u16, ItemGroup)>) {
        if self.item_id == id {
            return;
        }
        self.item_id = id;
        let sprite = if id != 0 {
            lookup(id).map_or(0, |(client_id, _)| i32::from(client_id))
        } else {
            0
        };
        self.button.set_sprite(sprite);
    }

    /// `GetGroup`: the bound type's group, `ITEM_GROUP_NONE`
    /// for id 0 or an unknown type. Resolved at call time,
    /// unlike the sprite.
    pub fn group(&self, lookup: impl Fn(u16) -> Option<(u16, ItemGroup)>) -> ItemGroup {
        if self.item_id == 0 {
            return ItemGroup::None;
        }
        lookup(self.item_id).map_or(ItemGroup::None, |(_, group)| group)
    }
}

impl Default for ReplaceItemsButton {
    fn default() -> Self {
        Self::new()
    }
}

/// One row of the `DatDebugView` list: the sprite drawn and the
/// label shown beside it. The label is the row index, not the
/// sprite id — the original draws `n`, the sequential row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DatDebugRow {
    pub row: usize,
    pub sprite_id: u32,
}

impl DatDebugRow {
    pub fn label(&self) -> String {
        self.row.to_string()
    }
}

/// `DatDebugViewListBox` construction: walk item sprite ids
/// `0..getItemSpriteMaxID()` (the max id itself is excluded —
/// `item_count` is the largest id, and the loop is `<`), keep
/// the ids that have a sprite, number the survivors from 0.
/// Rows are 32 px (`OnMeasureItem`), the label sits at x+40,
/// y+6, the search field and double-click are no-ops in the
/// original.
pub fn dat_debug_rows(
    item_sprite_max_id: u32,
    has_sprite: impl Fn(u32) -> bool,
) -> Vec<DatDebugRow> {
    let mut rows = Vec::new();
    for id in 0..item_sprite_max_id {
        if has_sprite(id) {
            rows.push(DatDebugRow {
                row: rows.len(),
                sprite_id: id,
            });
        }
    }
    rows
}

/// `DatDebugViewListBox::OnMeasureItem` and the list's minimum
/// size (`SetMinSize(wxSize(470, 400))`); the dialog around it is
/// modal, resizable and centred (`OnDebugViewDat`:
/// `wxDEFAULT_DIALOG_STYLE | wxRESIZE_BORDER`, `ShowModal`,
/// `Centre(wxBOTH)` in the panel constructor).
pub const DAT_DEBUG_ROW_HEIGHT: u32 = 32;
pub const DAT_DEBUG_LIST_MIN_WIDTH: u32 = 470;
pub const DAT_DEBUG_LIST_MIN_HEIGHT: u32 = 400;
pub const DAT_DEBUG_LABEL_X: u32 = 40;
pub const DAT_DEBUG_LABEL_Y: u32 = 6;

/// Keys the `wxVListBox` (`wxLB_SINGLE`) list answers itself.
/// The search field keeps its own keys while it has focus, as in
/// the original, so these only apply with the list focused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DatDebugKey {
    Up,
    Down,
    PageUp,
    PageDown,
    Home,
    End,
}

/// `wxVListBox::OnKeyDown` selection movement: arrows step one
/// row, PageUp/PageDown step one visible page, Home/End jump to
/// the ends, everything clamped to the list. With no selection
/// (`wxNOT_FOUND`, -1) Down/PageDown/Home land on the first row
/// while Up/PageUp stay unselected, matching the original's
/// arithmetic on -1; End always selects the last row. An empty
/// list never selects.
pub fn dat_debug_key(
    selected: Option<usize>,
    row_count: usize,
    page_rows: usize,
    key: DatDebugKey,
) -> Option<usize> {
    if row_count == 0 {
        return None;
    }
    let last = row_count - 1;
    let page = page_rows.max(1);
    let current = selected.map(|index| index.min(last) as i64).unwrap_or(-1);
    let next = match key {
        DatDebugKey::Down => (current + 1).min(last as i64),
        DatDebugKey::Up => {
            if current > 0 {
                current - 1
            } else {
                current
            }
        }
        DatDebugKey::PageDown => (current + page as i64).min(last as i64),
        DatDebugKey::PageUp => {
            if current > 0 {
                (current - page as i64).max(0)
            } else {
                current
            }
        }
        DatDebugKey::Home => 0,
        DatDebugKey::End => last as i64,
    };
    if next < 0 {
        None
    } else {
        Some(next as usize)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn number_field_filters_digits_and_clamps() {
        let mut field = NumberTextCtrl::new(10, 0, 100);
        field.user_edit("a1b2-3");
        assert_eq!(field.text, "123");
        field.check_range();
        assert_eq!(field.text, "100");
        assert_eq!(field.last_value, 100);
        // Empty reverts to the last in-range value.
        field.user_edit("");
        field.check_range();
        assert_eq!(field.text, "100");
        // Below the minimum clamps up (digits only, so a typed
        // negative can never arrive here).
        let mut field = NumberTextCtrl::new(50, 10, 100);
        field.user_edit("3");
        field.check_range();
        assert_eq!(field.text, "10");
        // Overflowing digits fail ToLong and revert.
        field.user_edit("99999999999999999999999999");
        field.check_range();
        assert_eq!(field.text, "10");
        assert_eq!(field.get_int_value(), 10);
    }

    #[test]
    fn number_field_set_value_quirks() {
        let mut field = NumberTextCtrl::new(10, 0, 100);
        // SetIntValue generates EVT_TEXT: the minus is filtered,
        // lastValue stays put.
        field.set_int_value(-5);
        assert_eq!(field.text, "5");
        assert_eq!(field.last_value, 10);
        field.user_edit("");
        field.check_range();
        assert_eq!(field.text, "10");
        // SetMin/SetMax no-op when unchanged, re-clamp otherwise.
        field.set_max_value(100);
        assert_eq!(field.text, "10");
        field.set_max_value(4);
        assert_eq!(field.text, "4");
        assert_eq!(field.last_value, 4);
        field.set_min_value(0);
        assert_eq!(field.text, "4");
        // Inverted range: CheckRange checks min first.
        let mut field = NumberTextCtrl::new(5, 10, 0);
        field.check_range();
        assert_eq!(field.text, "10");
        // GetIntValue of unparsable raw text is 0.
        field.text = "12x".to_owned();
        assert_eq!(field.get_int_value(), 0);
        // ToLong skips leading whitespace but not trailing junk,
        // and an overflowing value fails instead of saturating.
        field.text = "  -12".to_owned();
        assert_eq!(field.get_int_value(), -12);
        field.text = "12 ".to_owned();
        assert_eq!(field.get_int_value(), 0);
        field.text = "99999999999999999999999999".to_owned();
        assert_eq!(field.get_int_value(), 0);
        // ToInt additionally requires the value to fit an int.
        assert_eq!(wx_string_to_int("2147483647"), Some(2147483647));
        assert_eq!(wx_string_to_int("2147483648"), None);
        assert_eq!(wx_string_to_int("-5"), Some(-5));
    }

    #[test]
    fn clipboard_position_parsing_quirks() {
        assert_eq!(
            parse_clipboard_position("{x = 100, y = 200, z = 7}"),
            Some((100, 200, 7))
        );
        assert_eq!(parse_clipboard_position("100 200 7"), Some((100, 200, 7)));
        // A fourth number after a separator is ignored...
        assert_eq!(parse_clipboard_position("1,2,3,4"), Some((1, 2, 3)));
        // ...but fewer than three runs never parse.
        assert_eq!(parse_clipboard_position("1,2"), None);
        assert_eq!(parse_clipboard_position("no numbers"), None);
        assert_eq!(parse_clipboard_position(""), None);
        // 50+ bytes are not even considered.
        let long = format!("1,2,3{}", " ".repeat(50));
        assert_eq!(parse_clipboard_position(&long), None);
        // Overflow reads as 0 through ws2i; a run fitting `long`
        // but not `int` truncates like the original's int fields.
        assert_eq!(
            parse_clipboard_position("99999999999999999999,2,3"),
            Some((0, 2, 3))
        );
        assert_eq!(
            parse_clipboard_position("3000000000,2,3"),
            Some((-1294967296, 2, 3))
        );
    }

    #[test]
    fn position_ctrl_paste_and_enable_short_circuit() {
        let mut ctrl = PositionCtrl::with_max("Destination", 512, 512, 7, 1024, 1024, 15);
        assert_eq!(ctrl.get_position(), Position::new(512, 512, 7));
        assert!(ctrl.paste_clipboard_text("Position(100, 200, 7)"));
        assert_eq!(ctrl.get_position(), Position::new(100, 200, 7));
        assert!(!ctrl.paste_clipboard_text("hello"));
        assert_eq!(ctrl.get_position(), Position::new(100, 200, 7));
        ctrl.set_position(Position::new(1, 2, 3));
        assert_eq!(ctrl.x_field.text, "1");
        // Enable short-circuit: X already enabled, so enabling
        // returns false and Y/Z keep their (disabled) state.
        ctrl.y_field.enabled = false;
        ctrl.z_field.enabled = false;
        assert!(!ctrl.enable(true));
        assert!(!ctrl.y_field.enabled);
        assert!(!ctrl.z_field.enabled);
        // Disabling from all-enabled runs through all three.
        ctrl.y_field.enabled = true;
        ctrl.z_field.enabled = true;
        assert!(ctrl.enable(false));
        assert!(!ctrl.x_field.enabled && !ctrl.y_field.enabled && !ctrl.z_field.enabled);
        // Defaults are the map maxima.
        let ctrl = PositionCtrl::new("Temple Position", 0, 0, 0);
        assert_eq!(ctrl.x_field.max_value, 65_000);
        assert_eq!(ctrl.y_field.max_value, 65_000);
        assert_eq!(ctrl.z_field.max_value, 15);
        assert_eq!(ctrl.label, "Temple Position");
        // Static-box layout: names, widths, proportions, padding.
        assert_eq!(POSITION_CTRL_FIELD_NAMES, ["X", "Y", "Z"]);
        assert_eq!(POSITION_CTRL_FIELD_WIDTHS, [60.0, 60.0, 35.0]);
        assert_eq!(POSITION_CTRL_FIELD_HEIGHT, 20.0);
        assert_eq!(POSITION_CTRL_PROPORTIONS, [2, 2, 1]);
        assert_eq!(POSITION_CTRL_PADDING, 5.0);
    }

    #[test]
    fn dc_button_toggle_overlay_and_sizes() {
        let mut button = DcButton::with_sprite(DcButtonKind::Toggle, DcRenderSize::Size32, 1234);
        assert_eq!(button.sprite_id, Some(1234));
        assert!(!button.sunken());
        // Pressed without the selection shadow: no overlay.
        assert_eq!(button.click(false), "wxEVT_COMMAND_TOGGLEBUTTON_CLICKED");
        assert!(button.get_value() && button.sunken());
        assert_eq!(button.overlay_id, None);
        // SetValue to the same value still refreshes the overlay
        // (oldval bug), so turning the shadow on shows it now.
        button.set_value(true, true);
        assert_eq!(button.overlay_id, Some(EDITOR_SPRITE_SELECTION_MARKER));
        assert!(button.overlay_drawn());
        // No sprite: OnPaint never reaches the overlay.
        button.sprite_id = None;
        assert!(!button.overlay_drawn());
        button.sprite_id = Some(1234);
        button.click(true);
        assert!(!button.get_value());
        assert_eq!(button.overlay_id, None);
        // Normal button: click only fires, sprite 0 clears.
        let mut normal = DcButton::with_sprite(DcButtonKind::Normal, DcRenderSize::Size16, 0);
        assert_eq!(normal.sprite_id, None);
        assert_eq!(normal.click(true), "wxEVT_COMMAND_BUTTON_CLICKED");
        assert!(!normal.sunken());
        // 64x64: 68px panel, 20px bevel, sprite never drawn.
        assert_eq!(DcRenderSize::Size64.panel_px(), 68);
        assert_eq!(DcRenderSize::Size64.paint_px(), 20);
        assert_eq!(DcRenderSize::Size64.sprite_px(), None);
        assert_eq!(DcRenderSize::Size32.paint_px(), 36);
    }

    #[test]
    fn replace_items_button_sprite_and_group() {
        let lookup = |id: u16| match id {
            103 => Some((5526, ItemGroup::Ground)),
            104 => Some((0, ItemGroup::Container)),
            _ => None,
        };
        let mut button = ReplaceItemsButton::new();
        assert_eq!(button.item_id(), 0);
        assert_eq!(button.button.kind, DcButtonKind::Toggle);
        assert_eq!(button.button.size, DcRenderSize::Size32);
        assert_eq!(button.button.sprite_id, None);
        assert_eq!(button.group(lookup), ItemGroup::None);
        // Known type: client-id sprite, group from the type.
        button.set_item_id(103, lookup);
        assert_eq!(button.button.sprite_id, Some(5526));
        assert_eq!(button.group(lookup), ItemGroup::Ground);
        // Same id again: no-op, sprite not re-resolved.
        button.set_item_id(103, |_| Some((9999, ItemGroup::Door)));
        assert_eq!(button.button.sprite_id, Some(5526));
        // Known type with client id 0: sprite cleared, group kept.
        button.set_item_id(104, lookup);
        assert_eq!(button.button.sprite_id, None);
        assert_eq!(button.group(lookup), ItemGroup::Container);
        // Unknown type: sprite cleared, group none.
        button.set_item_id(200, lookup);
        assert_eq!(button.button.sprite_id, None);
        assert_eq!(button.group(lookup), ItemGroup::None);
        // Back to 0.
        button.set_item_id(103, lookup);
        button.set_item_id(0, lookup);
        assert_eq!(button.button.sprite_id, None);
        assert_eq!(button.group(lookup), ItemGroup::None);
    }

    #[test]
    fn dat_debug_rows_skip_missing_and_max_id() {
        // Sprites at 0, 2, 5 with max id 5: the loop is `< 5`,
        // so id 5 never appears, and labels are row indices.
        let rows = dat_debug_rows(5, |id| matches!(id, 0 | 2 | 5));
        assert_eq!(
            rows,
            vec![
                DatDebugRow {
                    row: 0,
                    sprite_id: 0
                },
                DatDebugRow {
                    row: 1,
                    sprite_id: 2
                },
            ]
        );
        assert_eq!(rows[1].label(), "1");
        assert!(dat_debug_rows(0, |_| true).is_empty());
    }

    #[test]
    fn dat_debug_list_keyboard_navigation() {
        use DatDebugKey::*;
        // No selection yet: Down/Home/PageDown select the first
        // row (PageDown steps a page from -1), Up/PageUp leave
        // the list unselected, End jumps to the last row.
        assert_eq!(dat_debug_key(None, 100, 12, Down), Some(0));
        assert_eq!(dat_debug_key(None, 100, 12, Up), None);
        assert_eq!(dat_debug_key(None, 100, 12, PageDown), Some(11));
        assert_eq!(dat_debug_key(None, 100, 12, PageUp), None);
        assert_eq!(dat_debug_key(None, 100, 12, Home), Some(0));
        assert_eq!(dat_debug_key(None, 100, 12, End), Some(99));
        // Stepping clamps at both ends; pages step by the
        // visible row count.
        assert_eq!(dat_debug_key(Some(0), 100, 12, Up), Some(0));
        assert_eq!(dat_debug_key(Some(99), 100, 12, Down), Some(99));
        assert_eq!(dat_debug_key(Some(50), 100, 12, PageDown), Some(62));
        assert_eq!(dat_debug_key(Some(50), 100, 12, PageUp), Some(38));
        assert_eq!(dat_debug_key(Some(95), 100, 12, PageDown), Some(99));
        assert_eq!(dat_debug_key(Some(5), 100, 12, PageUp), Some(0));
        assert_eq!(dat_debug_key(Some(50), 100, 12, Home), Some(0));
        assert_eq!(dat_debug_key(Some(50), 100, 12, End), Some(99));
        // Empty list and a stale selection past a shrunk list.
        assert_eq!(dat_debug_key(None, 0, 12, Down), None);
        assert_eq!(dat_debug_key(Some(50), 10, 12, Down), Some(9));
        assert_eq!(DAT_DEBUG_ROW_HEIGHT, 32);
        assert_eq!(
            (DAT_DEBUG_LIST_MIN_WIDTH, DAT_DEBUG_LIST_MIN_HEIGHT),
            (470, 400)
        );
    }
}
