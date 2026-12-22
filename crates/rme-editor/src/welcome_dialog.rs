//! `welcome_dialog` painting headless.
//!
//! The original `WelcomeDialog` is an 800x480 dialog whose left
//! half paints the application icon (`brushes/icon/rme_icon.xpm`,
//! the same bitmap `Application::OnInit` sets as the frame icon)
//! scaled to 48x48 at `(width/4 - 24, 40)`, the title in 18pt at
//! `(width/4, height/4)` centred, and the version under it. The
//! palette derives from one base colour `wxColor(250, 250, 250)`
//! through `wxColour::ChangeLightness`: text at 40, version text
//! at text.ChangeLightness(110), button base at 90 with the
//! button face at base.ChangeLightness(96) and hover at
//! base.ChangeLightness(93), the recent-maps panel at 98, recent
//! items at 95 with text 40 darkening to 20 on hover.
//!
//! Quirks kept: the click hit test in `OnButtonClicked` and
//! `OnRecentItemClicked` bounds `y` by the widget *width*
//! (`click_point.y < button_size.x`), so clicks below a wide
//! button's height still count; the checkbox writes
//! `Config::WELCOME_DIALOG` as an integer immediately.

use crate::art_provider::{decode_xpm, ArtBitmap};
use crate::common::{APPLICATION_NAME, VERSION};

/// Dialog size passed by `GUI::ShowWelcomeDialog`.
pub const WELCOME_DIALOG_SIZE: (i32, i32) = (800, 480);
/// Logo edge after `Scale(FROM_DIP(48), FROM_DIP(48))`.
pub const WELCOME_LOGO_SIZE: i32 = 48;
/// Logo top offset (`FROM_DIP(40)`).
pub const WELCOME_LOGO_TOP: i32 = 40;
/// Title font point size in `OnPaint`.
pub const WELCOME_TITLE_POINT_SIZE: i32 = 18;
/// Button size `FROM_DIP(wxSize(150, 35))`.
pub const WELCOME_BUTTON_SIZE: (i32, i32) = (150, 35);

/// `wxColour::ChangeLightness(ialpha)`: below 100 each channel
/// scales down by `ialpha/100`, above 100 it moves toward 255
/// by `(200 - ialpha)/100` of the remaining distance.
pub fn change_lightness(color: [u8; 3], ialpha: i32) -> [u8; 3] {
    color.map(|channel| {
        let channel = i32::from(channel);
        if ialpha < 100 {
            (channel * ialpha / 100) as u8
        } else {
            (255 - (255 - channel) * (200 - ialpha) / 100) as u8
        }
    })
}

/// The welcome palette derived from base `wxColor(250, 250, 250)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WelcomePalette {
    pub background: [u8; 3],
    pub text: [u8; 3],
    pub version_text: [u8; 3],
    pub button_face: [u8; 3],
    pub button_hover: [u8; 3],
    pub recent_panel: [u8; 3],
    pub recent_item: [u8; 3],
    pub recent_text: [u8; 3],
    pub recent_text_hover: [u8; 3],
}

impl WelcomePalette {
    pub fn original() -> Self {
        let base = [250, 250, 250];
        let text = change_lightness(base, 40);
        let button_base = change_lightness(base, 90);
        Self {
            background: base,
            text,
            version_text: change_lightness(text, 110),
            button_face: change_lightness(button_base, 96),
            button_hover: change_lightness(button_base, 93),
            recent_panel: change_lightness(base, 98),
            recent_item: change_lightness(base, 95),
            recent_text: text,
            recent_text_hover: change_lightness(base, 20),
        }
    }
}

/// The embedded `rme_icon.xpm` decoded: already 48x48, so the
/// original's scale to 48x48 is the identity. `None` only if the
/// embedded asset stops decoding.
pub fn welcome_logo() -> Option<ArtBitmap> {
    decode_xpm(include_str!("../assets/icons/rme_icon.xpm"))
}

/// Logo top-left for a dialog of `size`: centred on the left
/// half (`size.x/4 - logo_width/2`), `WELCOME_LOGO_TOP` down.
pub fn welcome_logo_position(size: (i32, i32), logo_width: i32) -> (i32, i32) {
    (size.0 / 4 - logo_width / 2, WELCOME_LOGO_TOP)
}

/// Title anchor: text is centred horizontally on `size.x/4` and
/// drawn at `size.y/4`; the version sits 10px under the title.
pub fn welcome_title_anchor(size: (i32, i32)) -> (i32, i32) {
    (size.0 / 4, size.1 / 4)
}

/// The original click hit test, width bounding both axes.
pub fn welcome_click_inside(click: (i32, i32), widget_size: (i32, i32)) -> bool {
    click.0 > 0 && click.0 < widget_size.0 && click.1 > 0 && click.1 < widget_size.0
}

/// Title text passed by `GUI::ShowWelcomeDialog`
/// (`__W_RME_APPLICATION_NAME__`).
pub const WELCOME_TITLE: &str = APPLICATION_NAME;
/// File-dialog title in `OnButtonClicked` for `wxID_OPEN`.
pub const WELCOME_OPEN_TITLE: &str = "Open map file";
/// File-dialog wildcard in `OnButtonClicked`: OTBM only, unlike
/// the main Open menu, and `wxFD_FILE_MUST_EXIST`.
pub const WELCOME_OPEN_WILDCARD: &str = "OpenTibia Binary Map (*.otbm)|*.otbm";
/// Checkbox label in the panel constructor.
pub const WELCOME_CHECKBOX_LABEL: &str = "Show this dialog on startup";
/// Top margin above each button (`wxTOP, FROM_DIP(10)`), and the
/// spacer before the first is `size.y / 2`.
pub const WELCOME_BUTTON_TOP: i32 = 10;
/// `RecentItem` sizer padding (`wxALL, FROM_DIP(8)`).
pub const WELCOME_RECENT_PADDING: i32 = 8;
/// Gap between a recent item's title and its path
/// (`wxTOP, FROM_DIP(2)` on the path).
pub const WELCOME_RECENT_PATH_TOP: i32 = 2;

/// Version text passed by `GUI::ShowWelcomeDialog`:
/// `"Version " + __W_RME_VERSION__`, which in a release build
/// (no `__EXPERIMENTAL__`/`__SNAPSHOT__`) has no suffix.
pub fn welcome_version_text() -> String {
    format!("Version {VERSION}")
}

/// A `WelcomeDialogButton` action (`wxStandardID`): the button
/// starts at `wxID_CLOSE` and the panel calls `SetAction` for
/// each of the three real buttons.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WelcomeButtonAction {
    #[default]
    Close,
    New,
    Open,
    Preferences,
}

impl WelcomeButtonAction {
    /// The three buttons in sizer order, with their labels.
    pub const PANEL_BUTTONS: [(Self, &'static str); 3] = [
        (Self::New, "New"),
        (Self::Open, "Open"),
        (Self::Preferences, "Preferences"),
    ];
}

/// Button rects `(x, y, w, h)` for a dialog of `size`: centred
/// on the left half (`size.x/4 - 150/2`), first top at
/// `size.y/2 + 10` (the `size.y/2` spacer plus the 10px top
/// margin), then every `35 + 10`.
pub fn welcome_button_rects(size: (i32, i32)) -> [(i32, i32, i32, i32); 3] {
    let x = size.0 / 4 - WELCOME_BUTTON_SIZE.0 / 2;
    let first_y = size.1 / 2 + WELCOME_BUTTON_TOP;
    let step = WELCOME_BUTTON_SIZE.1 + WELCOME_BUTTON_TOP;
    [0, 1, 2].map(|index| {
        (
            x,
            first_y + index * step,
            WELCOME_BUTTON_SIZE.0,
            WELCOME_BUTTON_SIZE.1,
        )
    })
}

/// `WelcomeDialogButton::OnPaint` face colour: hover swaps the
/// whole flat rectangle (brush and pen alike, so no border),
/// with no pressed state.
pub fn welcome_button_face(palette: &WelcomePalette, hover: bool) -> [u8; 3] {
    if hover {
        palette.button_hover
    } else {
        palette.button_face
    }
}

/// `RecentItem` text colour: hover darkens only the text; the
/// item background (`recent_item`) never changes.
pub fn welcome_recent_text(palette: &WelcomePalette, hover: bool) -> [u8; 3] {
    if hover {
        palette.recent_text_hover
    } else {
        palette.recent_text
    }
}

/// `RecentItem::OnMouseEnter`/`OnMouseLeave`: enter sets the
/// hover colour only while the pointer is still inside the
/// item's screen rect, leave clears it only once the pointer
/// is outside — so moving between the title/path labels (which
/// generate enter/leave on the panel) does not flicker.
pub fn welcome_recent_hover_update(hover: bool, entering: bool, pointer_inside: bool) -> bool {
    if entering {
        hover || pointer_inside
    } else {
        hover && pointer_inside
    }
}

/// Checkbox initial value / `updateInputs`: checked only when
/// `Config::WELCOME_DIALOG == 1`, not for any nonzero value.
pub fn welcome_checkbox_value(setting: i32) -> bool {
    setting == 1
}

/// `OnCheckboxClicked`: the checkbox state is written back as
/// the integer 1/0 immediately.
pub fn welcome_checkbox_setting(checked: bool) -> i32 {
    i32::from(checked)
}

/// `wxFileNameFromPath`: everything after the last path
/// separator (both `/` and `\\` count, as on Windows).
pub fn welcome_recent_title(path: &str) -> &str {
    match path.rfind(['/', '\\']) {
        Some(index) => &path[index + 1..],
        None => path,
    }
}

/// `wxST_ELLIPSIZE_START` on the recent path: when the text is
/// wider than `max_chars`, the start is replaced by `...`,
/// keeping the tail (the file name end) visible.
pub fn welcome_ellipsize_start(text: &str, max_chars: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= max_chars {
        return text.to_owned();
    }
    if max_chars <= 3 {
        return ".".repeat(max_chars);
    }
    let tail: String = chars[chars.len() - (max_chars - 3)..].iter().collect();
    format!("...{tail}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palette_matches_change_lightness_chain() {
        let palette = WelcomePalette::original();
        assert_eq!(palette.background, [250, 250, 250]);
        assert_eq!(palette.text, [100, 100, 100]);
        // 255 - (255-100)*90/100 = 255 - 139 = 116.
        assert_eq!(palette.version_text, [116, 116, 116]);
        // Button base 225, face 225*96/100 = 216, hover 209.
        assert_eq!(palette.button_face, [216, 216, 216]);
        assert_eq!(palette.button_hover, [209, 209, 209]);
        assert_eq!(palette.recent_panel, [245, 245, 245]);
        assert_eq!(palette.recent_item, [237, 237, 237]);
        assert_eq!(palette.recent_text_hover, [50, 50, 50]);
        assert_eq!(change_lightness([10, 20, 30], 100), [10, 20, 30]);
    }

    #[test]
    fn logo_decodes_at_dialog_size() {
        let logo = welcome_logo().expect("embedded rme_icon.xpm decodes");
        assert_eq!((logo.width, logo.height), (48, 48));
        assert_eq!(logo.rgba.len(), 48 * 48 * 4);
        assert_eq!(
            welcome_logo_position(WELCOME_DIALOG_SIZE, logo.width as i32),
            (176, 40)
        );
        assert_eq!(welcome_title_anchor(WELCOME_DIALOG_SIZE), (200, 120));
    }

    #[test]
    fn click_hit_test_bounds_y_by_width() {
        // Below the 35px button height but inside its 150px
        // width: the original still counts the click.
        assert!(welcome_click_inside((75, 100), WELCOME_BUTTON_SIZE));
        assert!(!welcome_click_inside((75, 150), WELCOME_BUTTON_SIZE));
        assert!(!welcome_click_inside((0, 10), WELCOME_BUTTON_SIZE));
        assert!(!welcome_click_inside((10, 0), WELCOME_BUTTON_SIZE));
    }
    #[test]
    fn title_version_and_open_dialog_text() {
        assert_eq!(WELCOME_TITLE, "Canary's Map Editor");
        assert_eq!(welcome_version_text(), "Version 4.0.0");
        assert_eq!(WELCOME_OPEN_TITLE, "Open map file");
        assert_eq!(
            WELCOME_OPEN_WILDCARD,
            "OpenTibia Binary Map (*.otbm)|*.otbm"
        );
        assert_eq!(WelcomeButtonAction::default(), WelcomeButtonAction::Close);
        assert_eq!(
            WelcomeButtonAction::PANEL_BUTTONS.map(|(_, label)| label),
            ["New", "Open", "Preferences"]
        );
    }

    #[test]
    fn button_rects_follow_the_sizer() {
        assert_eq!(
            welcome_button_rects(WELCOME_DIALOG_SIZE),
            [
                (125, 250, 150, 35),
                (125, 295, 150, 35),
                (125, 340, 150, 35)
            ]
        );
        let palette = WelcomePalette::original();
        assert_eq!(welcome_button_face(&palette, false), [216, 216, 216]);
        assert_eq!(welcome_button_face(&palette, true), [209, 209, 209]);
        assert_eq!(welcome_recent_text(&palette, false), [100, 100, 100]);
        assert_eq!(welcome_recent_text(&palette, true), [50, 50, 50]);
    }

    #[test]
    fn recent_hover_needs_pointer_inside_on_enter_and_outside_on_leave() {
        // Enter with the pointer inside: hover on.
        assert!(welcome_recent_hover_update(false, true, true));
        // Enter already outside (label-to-label move): stays off.
        assert!(!welcome_recent_hover_update(false, true, false));
        // Leave while still inside (onto a child label): stays on.
        assert!(welcome_recent_hover_update(true, false, true));
        // Leave to outside: off.
        assert!(!welcome_recent_hover_update(true, false, false));
    }

    #[test]
    fn checkbox_is_exactly_one_and_recent_text_helpers() {
        assert!(welcome_checkbox_value(1));
        assert!(!welcome_checkbox_value(0));
        assert!(!welcome_checkbox_value(2));
        assert!(!welcome_checkbox_value(-1));
        assert_eq!(welcome_checkbox_setting(true), 1);
        assert_eq!(welcome_checkbox_setting(false), 0);
        assert_eq!(welcome_recent_title("/maps/canary.otbm"), "canary.otbm");
        assert_eq!(welcome_recent_title(r"C:\maps\canary.otbm"), "canary.otbm");
        assert_eq!(welcome_recent_title("canary.otbm"), "canary.otbm");
        assert_eq!(welcome_recent_title("/maps/"), "");
        assert_eq!(
            welcome_ellipsize_start("/maps/canary.otbm", 20),
            "/maps/canary.otbm"
        );
        assert_eq!(
            welcome_ellipsize_start("/maps/canary.otbm", 12),
            "...nary.otbm"
        );
        assert_eq!(welcome_ellipsize_start("/maps/canary.otbm", 3), "...");
        assert_eq!(welcome_ellipsize_start("/maps/canary.otbm", 0), "");
    }
}
