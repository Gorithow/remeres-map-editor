//! File → Reload/Exit, View → Toolbars/New View/Fullscreen/Screenshot
//! and Window-menu pure decisions (`MainMenuBar::OnReloadDataFiles`,
//! `OnQuit`, `OnToolbars`, `OnNewView`, `OnToggleFullscreen`,
//! `OnTakeScreenshot`, `OnMinimapWindow`, `OnActionsHistoryWindow`,
//! `OnSQLiteMaterialsInspector`, `OnNewPalette` in `main_menubar.cpp`,
//! plus the five `MainToolBar` bars in `main_toolbar.cpp`).
//!
//! The GUI owns the actual windows; everything that can be decided
//! headlessly lives here: which setting each toolbar check-action
//! flips, the brush-size steps the Sizes toolbar offers, where a
//! screenshot lands and under what name, and whether the Position
//! toolbar's Go button accepts its coordinates.

use std::path::PathBuf;

use rme_core::{ConfigKey, Position, Settings};

use crate::controls::PositionCtrl;

/// One `VIEW_TOOLBARS_*` check-action (`MainMenuBar::OnToolbars`):
/// flipping it shows/hides the bar and writes the `SHOW_TOOLBAR_*`
/// setting as an integer, exactly as the original does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ToolbarToggle {
    /// Menubar action name (`MAKE_ACTION` in the original).
    pub action: &'static str,
    /// Label in the shipped `data/menubar.xml` View → Toolbars
    /// submenu. The Indicators bar has a registered action and a
    /// setting but no entry in that submenu, so it can only be
    /// toggled from settings there; it is listed last.
    pub label: &'static str,
    /// AUI pane name (`MainToolBar::*_BAR_NAME`).
    pub pane_name: &'static str,
    pub key: ConfigKey,
}

/// The five toolbars, in menubar.xml order (Brushes, Position,
/// Sizes, Standard) with Indicators last (absent from the submenu).
pub const TOOLBAR_TOGGLES: &[ToolbarToggle] = &[
    ToolbarToggle {
        action: "VIEW_TOOLBARS_BRUSHES",
        label: "Brushes",
        pane_name: "brushes_toolbar",
        key: ConfigKey::ShowToolbarBrushes,
    },
    ToolbarToggle {
        action: "VIEW_TOOLBARS_POSITION",
        label: "Position",
        pane_name: "position_toolbar",
        key: ConfigKey::ShowToolbarPosition,
    },
    ToolbarToggle {
        action: "VIEW_TOOLBARS_SIZES",
        label: "Sizes",
        pane_name: "sizes_toolbar",
        key: ConfigKey::ShowToolbarSizes,
    },
    ToolbarToggle {
        action: "VIEW_TOOLBARS_STANDARD",
        label: "Standard",
        pane_name: "standard_toolbar",
        key: ConfigKey::ShowToolbarStandard,
    },
    ToolbarToggle {
        action: "VIEW_TOOLBARS_INDICATORS",
        label: "Indicators",
        pane_name: "indicators_toolbar",
        key: ConfigKey::ShowToolbarIndicators,
    },
];

pub fn toolbar_toggle(action: &str) -> Option<&'static ToolbarToggle> {
    TOOLBAR_TOGGLES
        .iter()
        .find(|toggle| toggle.action == action)
}

pub fn toolbar_checked(settings: &Settings, toggle: &ToolbarToggle) -> bool {
    settings.get_boolean(toggle.key)
}

pub fn set_toolbar_checked(settings: &mut Settings, toggle: &ToolbarToggle, checked: bool) {
    settings.set_integer(toggle.key, i32::from(checked));
}

/// Flip one toolbar check-action; returns the new checked state, or
/// `None` when the action is not a toolbar toggle.
pub fn toggle_toolbar_action(settings: &mut Settings, action: &str) -> Option<bool> {
    let toggle = toolbar_toggle(action)?;
    let checked = !toolbar_checked(settings, toggle);
    set_toolbar_checked(settings, toggle, checked);
    Some(checked)
}

/// One Sizes-toolbar step (`MainToolBar::OnSizesButtonClick` /
/// `UpdateBrushSize`): the original brush size is a radius-like
/// value (0 = single tile); our GUI brush size is the footprint
/// diameter, so the step maps to `2 * size + 1`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BrushSizeStep {
    pub label: &'static str,
    /// `GUI::brush_size` in the original.
    pub original_size: i32,
    /// Footprint diameter in this rewrite.
    pub diameter: i32,
}

pub const BRUSH_SIZE_STEPS: &[BrushSizeStep] = &[
    BrushSizeStep {
        label: "Size 1",
        original_size: 0,
        diameter: 1,
    },
    BrushSizeStep {
        label: "Size 2",
        original_size: 1,
        diameter: 3,
    },
    BrushSizeStep {
        label: "Size 3",
        original_size: 2,
        diameter: 5,
    },
    BrushSizeStep {
        label: "Size 4",
        original_size: 4,
        diameter: 9,
    },
    BrushSizeStep {
        label: "Size 5",
        original_size: 6,
        diameter: 13,
    },
    BrushSizeStep {
        label: "Size 6",
        original_size: 8,
        diameter: 17,
    },
    BrushSizeStep {
        label: "Size 7",
        original_size: 11,
        diameter: 23,
    },
];

/// `Position::isValid` (`position.h`): the all-zero position is the
/// invalid sentinel, x/y run to `MapMaxWidth`/`MapMaxHeight`
/// (65000) and z to `MapMaxLayer` (15). The Position toolbar's Go
/// button and Enter key jump only when this holds; otherwise the
/// original silently does nothing.
pub fn toolbar_position_valid(x: i32, y: i32, z: i32) -> bool {
    if x == 0 && y == 0 && z == 0 {
        return false;
    }
    (0..=15).contains(&z) && (0..=65000).contains(&x) && (0..=65000).contains(&y)
}

/// Which Position-toolbar control has focus, for the Tab chain in
/// `MainToolBar::OnPositionKeyUp`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolbarPositionField {
    X,
    Y,
    Z,
    Go,
}

/// The Position toolbar's controls (`MainToolBar`'s `x_control` /
/// `y_control` / `z_control` / `go_button`): three separate
/// `NumberTextCtrl`s starting at 0 with `MapMaxWidth` /
/// `MapMaxHeight` / `MapMaxLayer` maxima and X/Y/Z Coordinate
/// tooltips, plus the Go button ("Go To Position"). Unlike a
/// `PositionCtrl` the fields enable individually, and
/// `UpdateButtons` re-points the X/Y maxima at the current map's
/// width/height (Z keeps `MapMaxLayer`); with no map the fields
/// disable but the maxima stay at the last map's. Go itself
/// never disables: `UpdateButtons` calls
/// `EnableTool(TOOLBAR_POSITION_GO, ...)`, but the button is an
/// `AddControl` wxButton, not a tool, so the lookup finds
/// nothing and the call is a no-op (the click handler still
/// returns without an editor).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolbarPosition {
    pub ctrl: PositionCtrl,
    pub go_enabled: bool,
}

/// Field tooltips from the `MainToolBar` constructor, X/Y/Z order.
pub const TOOLBAR_POSITION_TOOLTIPS: [&str; 3] = ["X Coordinate", "Y Coordinate", "Z Coordinate"];
/// The Go button's tooltip.
pub const TOOLBAR_POSITION_GO_TOOLTIP: &str = "Go To Position";

impl Default for ToolbarPosition {
    fn default() -> Self {
        Self::new()
    }
}

impl ToolbarPosition {
    pub fn new() -> Self {
        Self {
            ctrl: PositionCtrl::new("", 0, 0, 0),
            go_enabled: true,
        }
    }

    /// The position-bar slice of `MainToolBar::UpdateButtons`:
    /// each field enables only with a map open, and the
    /// X/Y maxima follow that map's width/height
    /// (`SetMaxValue`, so a value past the new maximum re-clamps
    /// immediately; an unchanged maximum is a no-op, so typing
    /// past it still waits for Enter/focus loss). Go stays
    /// enabled either way (see the struct docs).
    pub fn update_buttons(&mut self, map_size: Option<(i32, i32)>) {
        let has_map = map_size.is_some();
        self.go_enabled = true;
        self.ctrl.x_field.enable(has_map);
        self.ctrl.y_field.enable(has_map);
        self.ctrl.z_field.enable(has_map);
        if let Some((width, height)) = map_size {
            self.ctrl.x_field.set_max_value(i64::from(width));
            self.ctrl.y_field.set_max_value(i64::from(height));
        }
    }

    /// `OnPositionKeyUp` Tab: X → Y → Z → Go, selecting all of
    /// the target field. Shift+Tab also walks forward (the
    /// handler only sees `WXK_TAB`); Tab on Go itself is not
    /// bound, so it falls through to normal focus traversal.
    pub fn tab_next(field: ToolbarPositionField) -> Option<ToolbarPositionField> {
        match field {
            ToolbarPositionField::X => Some(ToolbarPositionField::Y),
            ToolbarPositionField::Y => Some(ToolbarPositionField::Z),
            ToolbarPositionField::Z => Some(ToolbarPositionField::Go),
            ToolbarPositionField::Go => None,
        }
    }

    /// `OnPositionButtonClick` / Enter in a field: the jump
    /// target when an editor is open and `Position::isValid`
    /// holds, else nothing (the original silently does nothing;
    /// Enter reaches here even without an editor, where
    /// `SetScreenCenterPosition` finds no tab).
    pub fn go_target(&self, has_map: bool) -> Option<Position> {
        let pos = self.ctrl.get_position();
        (has_map && toolbar_position_valid(pos.x, pos.y, pos.z)).then_some(pos)
    }
}

/// Where a toolbar tool's 16x16 bitmap comes from in the
/// `MainToolBar` constructor: the art provider (`wxART_TOOLBAR`),
/// an embedded `pngfiles` array loaded with `loadPNGFile`, or a
/// wxWidgets stock art id (`wxART_NEW` and friends — those bitmaps
/// belong to wxWidgets, not this repo, so the GUI keeps a text
/// label for them).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolbarIcon {
    Art(&'static str),
    Png(&'static str),
    WxStock(&'static str),
}

/// One `AddTool` call of the `MainToolBar` constructor: the
/// original tool id name, its short-help tooltip (the only label;
/// the tool label itself is `wxEmptyString`), whether it is a
/// `wxITEM_CHECK` toggle, whether an `AddSeparator` precedes it,
/// and its bitmap source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ToolbarTool {
    pub id: &'static str,
    pub tooltip: &'static str,
    pub check: bool,
    pub separator_before: bool,
    pub icon: ToolbarIcon,
}

const fn tool(
    id: &'static str,
    tooltip: &'static str,
    check: bool,
    separator_before: bool,
    icon: ToolbarIcon,
) -> ToolbarTool {
    ToolbarTool {
        id,
        tooltip,
        check,
        separator_before,
        icon,
    }
}

/// AUI pane order (`AddPane(...).Top().Row(1).Position(n)`):
/// Standard, Brushes, Sizes, Position, Indicators — Sizes sits
/// before Position even though the constructor builds Position
/// first.
pub const TOOLBAR_PANE_ORDER: [&str; 5] = [
    "VIEW_TOOLBARS_STANDARD",
    "VIEW_TOOLBARS_BRUSHES",
    "VIEW_TOOLBARS_SIZES",
    "VIEW_TOOLBARS_POSITION",
    "VIEW_TOOLBARS_INDICATORS",
];

/// The Standard bar: stock-art normal tools, separators after
/// Save As and Redo.
pub const STANDARD_TOOLS: &[ToolbarTool] = &[
    tool(
        "wxID_NEW",
        "New Map",
        false,
        false,
        ToolbarIcon::WxStock("wxART_NEW"),
    ),
    tool(
        "wxID_OPEN",
        "Open Map",
        false,
        false,
        ToolbarIcon::WxStock("wxART_FILE_OPEN"),
    ),
    tool(
        "wxID_SAVE",
        "Save Map",
        false,
        false,
        ToolbarIcon::WxStock("wxART_FILE_SAVE"),
    ),
    tool(
        "wxID_SAVEAS",
        "Save Map As...",
        false,
        false,
        ToolbarIcon::WxStock("wxART_FILE_SAVE_AS"),
    ),
    tool(
        "wxID_UNDO",
        "Undo",
        false,
        true,
        ToolbarIcon::WxStock("wxART_UNDO"),
    ),
    tool(
        "wxID_REDO",
        "Redo",
        false,
        false,
        ToolbarIcon::WxStock("wxART_REDO"),
    ),
    tool(
        "wxID_CUT",
        "Cut",
        false,
        true,
        ToolbarIcon::WxStock("wxART_CUT"),
    ),
    tool(
        "wxID_COPY",
        "Copy",
        false,
        false,
        ToolbarIcon::WxStock("wxART_COPY"),
    ),
    tool(
        "wxID_PASTE",
        "Paste",
        false,
        false,
        ToolbarIcon::WxStock("wxART_PASTE"),
    ),
];

/// The Brushes bar: all check tools; border/eraser/door bitmaps
/// are `pngfiles` small PNGs, the zone brushes art-provider XPMs.
/// Separators after Eraser and PvP Zone.
pub const BRUSHES_TOOLS: &[ToolbarTool] = &[
    tool(
        "PALETTE_TERRAIN_OPTIONAL_BORDER_TOOL",
        "Border",
        true,
        false,
        ToolbarIcon::Png("optional_border_small_png"),
    ),
    tool(
        "PALETTE_TERRAIN_ERASER",
        "Eraser",
        true,
        false,
        ToolbarIcon::Png("eraser_small_png"),
    ),
    tool(
        "PALETTE_TERRAIN_PZ_TOOL",
        "Protected Zone",
        true,
        true,
        ToolbarIcon::Art("ART_PZ_BRUSH"),
    ),
    tool(
        "PALETTE_TERRAIN_NOPVP_TOOL",
        "No PvP Zone",
        true,
        false,
        ToolbarIcon::Art("ART_NOPVP_BRUSH"),
    ),
    tool(
        "PALETTE_TERRAIN_NOLOGOUT_TOOL",
        "No Logout Zone",
        true,
        false,
        ToolbarIcon::Art("ART_NOLOOUT_BRUSH"),
    ),
    tool(
        "PALETTE_TERRAIN_PVPZONE_TOOL",
        "PvP Zone",
        true,
        false,
        ToolbarIcon::Art("ART_PVP_BRUSH"),
    ),
    tool(
        "PALETTE_TERRAIN_NORMAL_DOOR",
        "Normal Door",
        true,
        true,
        ToolbarIcon::Png("door_normal_small_png"),
    ),
    tool(
        "PALETTE_TERRAIN_LOCKED_DOOR",
        "Locked Door",
        true,
        false,
        ToolbarIcon::Png("door_locked_small_png"),
    ),
    tool(
        "PALETTE_TERRAIN_MAGIC_DOOR",
        "Magic Door",
        true,
        false,
        ToolbarIcon::Png("door_magic_small_png"),
    ),
    tool(
        "PALETTE_TERRAIN_QUEST_DOOR",
        "Quest Door",
        true,
        false,
        ToolbarIcon::Png("door_quest_small_png"),
    ),
    tool(
        "PALETTE_TERRAIN_HATCH_DOOR",
        "Hatch Window",
        true,
        false,
        ToolbarIcon::Png("window_hatch_small_png"),
    ),
    tool(
        "PALETTE_TERRAIN_WINDOW_DOOR",
        "Window",
        true,
        false,
        ToolbarIcon::Png("window_normal_small_png"),
    ),
];

/// The Sizes bar shape tools (Rectangular before Circular, as
/// added); the seven size tools follow a separator and their
/// bitmaps swap with the shape (`UpdateBrushSize`), see
/// [`toolbar_size_art_id`]. Rectangular and Size 1 start toggled.
pub const SIZES_SHAPE_TOOLS: &[ToolbarTool] = &[
    tool(
        "TOOLBAR_SIZES_RECTANGULAR",
        "Rectangular Brush",
        true,
        false,
        ToolbarIcon::Art("ART_RECTANGULAR"),
    ),
    tool(
        "TOOLBAR_SIZES_CIRCULAR",
        "Circular Brush",
        true,
        false,
        ToolbarIcon::Art("ART_CIRCULAR"),
    ),
];

/// Art id of Sizes tool `index` (1..=7) for the current shape:
/// `ART_CIRCULAR_n` while circular, `ART_RECTANGULAR_n`
/// otherwise (`UpdateBrushSize`'s else branch covers every
/// non-circle shape). Out-of-range indexes give `None`.
pub fn toolbar_size_art_id(circular: bool, index: usize) -> Option<&'static str> {
    let ids: [&str; 7] = if circular {
        [
            "ART_CIRCULAR_1",
            "ART_CIRCULAR_2",
            "ART_CIRCULAR_3",
            "ART_CIRCULAR_4",
            "ART_CIRCULAR_5",
            "ART_CIRCULAR_6",
            "ART_CIRCULAR_7",
        ]
    } else {
        [
            "ART_RECTANGULAR_1",
            "ART_RECTANGULAR_2",
            "ART_RECTANGULAR_3",
            "ART_RECTANGULAR_4",
            "ART_RECTANGULAR_5",
            "ART_RECTANGULAR_6",
            "ART_RECTANGULAR_7",
        ]
    };
    ids.get(index.checked_sub(1)?).copied()
}

/// The Indicators bar: only three tools are ever added. The
/// constructor and `UpdateIndicators` also `ToggleTool(
/// TOOLBAR_AVOIDABLES, SHOW_AVOIDABLES)` and the click handler
/// has an avoidables case, but no such tool exists on the bar,
/// so avoidables cannot be toggled from here.
pub const INDICATORS_TOOLS: &[ToolbarTool] = &[
    tool(
        "TOOLBAR_HOOKS",
        "Wall Hooks",
        true,
        false,
        ToolbarIcon::Art("ART_HOOKS_TOOLBAR"),
    ),
    tool(
        "TOOLBAR_PICKUPABLES",
        "Pickupables",
        true,
        false,
        ToolbarIcon::Art("ART_PICKUPABLE_TOOLBAR"),
    ),
    tool(
        "TOOLBAR_MOVEABLES",
        "Moveables",
        true,
        false,
        ToolbarIcon::Art("ART_MOVEABLE_TOOLBAR"),
    ),
];

/// Tool bitmap size in the `MainToolBar` constructor
/// (`FROM_DIP(parent, wxSize(16, 16))`, set on every bar;
/// `UpdateBrushSize` re-fetches size bitmaps at a plain
/// non-DIP 16x16).
pub const TOOLBAR_ICON_SIZE: (i32, i32) = (16, 16);
/// Position-bar control sizes (`FROM_DIP`): X/Y fields, Z
/// field and the Go button, in constructor order.
pub const TOOLBAR_POSITION_FIELD_SIZES: [(i32, i32); 3] = [(60, 20), (60, 20), (35, 20)];
pub const TOOLBAR_POSITION_GO_SIZE: (i32, i32) = (22, 20);

/// One AUI pane of the `MainToolBar` constructor:
/// `ToolbarPane().Top().Row(1).Position(n).Floatable(false)`
/// under its `*_BAR_NAME`, shown/hidden by its `SHOW_TOOLBAR_*`
/// setting and persisted through its `TOOLBAR_*_LAYOUT` string.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ToolbarPane {
    /// `ToolBarID` enumerator name (`gui_ids.h`).
    pub id: &'static str,
    pub pane_name: &'static str,
    /// AUI row (always 1) and position within it.
    pub row: i32,
    pub position: i32,
    pub show_key: ConfigKey,
    pub layout_key: ConfigKey,
}

/// The five panes in `LoadPerspective`/`SavePerspective` order
/// — Standard, Brushes, Position, Sizes, Indicators (Position
/// before Sizes here, unlike the pane positions 3/4).
pub const TOOLBAR_PANES: &[ToolbarPane] = &[
    ToolbarPane {
        id: "TOOLBAR_STANDARD",
        pane_name: "standard_toolbar",
        row: 1,
        position: 1,
        show_key: ConfigKey::ShowToolbarStandard,
        layout_key: ConfigKey::ToolbarStandardLayout,
    },
    ToolbarPane {
        id: "TOOLBAR_BRUSHES",
        pane_name: "brushes_toolbar",
        row: 1,
        position: 2,
        show_key: ConfigKey::ShowToolbarBrushes,
        layout_key: ConfigKey::ToolbarBrushesLayout,
    },
    ToolbarPane {
        id: "TOOLBAR_POSITION",
        pane_name: "position_toolbar",
        row: 1,
        position: 4,
        show_key: ConfigKey::ShowToolbarPosition,
        layout_key: ConfigKey::ToolbarPositionLayout,
    },
    ToolbarPane {
        id: "TOOLBAR_SIZES",
        pane_name: "sizes_toolbar",
        row: 1,
        position: 3,
        show_key: ConfigKey::ShowToolbarSizes,
        layout_key: ConfigKey::ToolbarSizesLayout,
    },
    ToolbarPane {
        id: "TOOLBAR_INDICATORS",
        pane_name: "indicators_toolbar",
        row: 1,
        position: 5,
        show_key: ConfigKey::ShowToolbarIndicators,
        layout_key: ConfigKey::ToolbarIndicatorsLayout,
    },
];

/// `MainToolBar::GetPane`: the pane for a `ToolBarID`, or
/// `None` for anything else (the original returns
/// `wxAuiNullPaneInfo`, whose `IsOk()` is false).
pub fn toolbar_pane(id: &str) -> Option<&'static ToolbarPane> {
    TOOLBAR_PANES.iter().find(|pane| pane.id == id)
}

/// `MainToolBar::Show`: show/hide one bar's pane; an unknown
/// id resolves to the null pane and does nothing.
pub fn show_toolbar_pane(id: &str, show: bool) -> Option<(&'static str, bool)> {
    toolbar_pane(id).map(|pane| (pane.pane_name, show))
}

/// `MainToolBar::HideAll`: hides every pane that is *not* a
/// toolbar pane (the condition is not negated by mistake in
/// our reading — toolbars are exactly what stays). The
/// constructor calls it when only the five toolbar panes
/// exist, so at startup it hides nothing; visibility is
/// decided later by `LoadPerspective`. Returns the pane names
/// it hides, in manager order.
pub fn hide_all_toolbar_panes<'a>(panes: &[(&'a str, bool)]) -> Vec<&'a str> {
    panes
        .iter()
        .filter(|(_, is_toolbar)| !is_toolbar)
        .map(|(name, _)| *name)
        .collect()
}

/// One bar's slice of `MainToolBar::LoadPerspective`: when its
/// `SHOW_TOOLBAR_*` setting is on, a non-empty saved layout is
/// loaded into the pane and the pane is shown; when off, the
/// pane is hidden and the layout string is not even read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolbarLoadEntry {
    pub pane: &'static ToolbarPane,
    pub load_layout: Option<String>,
    pub show: bool,
}

pub fn load_toolbar_perspective(settings: &Settings) -> Vec<ToolbarLoadEntry> {
    TOOLBAR_PANES
        .iter()
        .map(|pane| {
            if settings.get_boolean(pane.show_key) {
                let info = settings.get_string(pane.layout_key);
                ToolbarLoadEntry {
                    pane,
                    load_layout: (!info.is_empty()).then(|| info.to_string()),
                    show: true,
                }
            } else {
                ToolbarLoadEntry {
                    pane,
                    load_layout: None,
                    show: false,
                }
            }
        })
        .collect()
}

/// `MainToolBar::SavePerspective`: the current pane-info
/// string is written to `TOOLBAR_*_LAYOUT` only for bars
/// whose `SHOW_TOOLBAR_*` setting is on; a hidden bar keeps
/// its stale saved layout untouched. `layouts` pairs
/// `ToolBarID` names with their `SavePaneInfo` strings.
pub fn save_toolbar_perspective(settings: &mut Settings, layouts: &[(&str, &str)]) {
    for pane in TOOLBAR_PANES {
        if settings.get_boolean(pane.show_key) {
            if let Some((_, info)) = layouts.iter().find(|(id, _)| *id == pane.id) {
                settings.set_string(pane.layout_key, *info);
            }
        }
    }
}

/// Tool enablement from `MainToolBar::UpdateButtons`. New/Open
/// are never touched (always enabled); Save/Save As need a
/// host editor (not a live client); Undo/Redo/Paste need an
/// editor and their history/clipboard state; Cut/Copy, every
/// Brushes and Sizes tool and the Position fields need only a
/// map. The Go button and the Indicators tools are never
/// disabled (`EnableTool(TOOLBAR_POSITION_GO)` finds no tool;
/// indicators are not mentioned at all).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ToolbarEnablement {
    pub new: bool,
    pub open: bool,
    pub save: bool,
    pub save_as: bool,
    pub undo: bool,
    pub redo: bool,
    pub cut: bool,
    pub copy: bool,
    pub paste: bool,
    pub brushes: bool,
    pub sizes: bool,
    pub position_fields: bool,
    pub position_go: bool,
    pub indicators: bool,
}

pub fn toolbar_enablement(
    has_map: bool,
    is_live_client: bool,
    can_undo: bool,
    can_redo: bool,
    can_paste: bool,
) -> ToolbarEnablement {
    let is_host = has_map && !is_live_client;
    ToolbarEnablement {
        new: true,
        open: true,
        save: is_host,
        save_as: is_host,
        undo: has_map && can_undo,
        redo: has_map && can_redo,
        cut: has_map,
        copy: has_map,
        paste: has_map && can_paste,
        brushes: has_map,
        sizes: has_map,
        position_fields: has_map,
        position_go: true,
        indicators: true,
    }
}

/// The `GUI` brush singleton each Brushes-bar tool selects
/// (`OnBrushesButtonClick`) and toggles against
/// (`UpdateBrushButtons`), aligned with [`BRUSHES_TOOLS`].
/// Note the no-PvP tool is `rook_brush` and no-logout is
/// `nolog_brush`.
pub const BRUSHES_TOOL_BRUSHES: [&str; 12] = [
    "optional_brush",
    "eraser",
    "pz_brush",
    "rook_brush",
    "nolog_brush",
    "pvp_brush",
    "normal_door_brush",
    "locked_door_brush",
    "magic_door_brush",
    "quest_door_brush",
    "hatch_door_brush",
    "window_door_brush",
];

/// `MainToolBar::UpdateBrushButtons`: each Brushes tool is
/// toggled exactly when the current brush is its singleton;
/// no current brush untoggles all twelve. Mode switches do
/// not call this, so the toggles survive selection mode.
pub fn toolbar_brush_toggles(current_brush: Option<&str>) -> [bool; 12] {
    BRUSHES_TOOL_BRUSHES.map(|brush| current_brush == Some(brush))
}

/// `MainToolBar::UpdateIndicators` (and the constructor's
/// initial toggles): hooks/pickupables/moveables/avoidables
/// read straight from their `SHOW_*` settings. The avoidables
/// toggle targets a tool that was never added, so only the
/// first three are visible.
pub fn toolbar_indicator_toggles(settings: &Settings) -> [bool; 4] {
    [
        settings.get_boolean(ConfigKey::ShowWallHooks),
        settings.get_boolean(ConfigKey::ShowPickupables),
        settings.get_boolean(ConfigKey::ShowMoveables),
        settings.get_boolean(ConfigKey::ShowAvoidables),
    ]
}

/// `MainToolBar::OnIndicatorsButtonClick`: write the tool's
/// new toggled state back as an integer setting (the caller
/// then updates the indicators menu and refreshes the view).
/// No editor is required. The avoidables case exists even
/// though its tool does not; unknown ids do nothing.
pub fn toolbar_indicator_click(settings: &mut Settings, tool_id: &str, toggled: bool) -> bool {
    let key = match tool_id {
        "TOOLBAR_HOOKS" => ConfigKey::ShowWallHooks,
        "TOOLBAR_PICKUPABLES" => ConfigKey::ShowPickupables,
        "TOOLBAR_MOVEABLES" => ConfigKey::ShowMoveables,
        "TOOLBAR_AVOIDABLES" => ConfigKey::ShowAvoidables,
        _ => return false,
    };
    settings.set_integer(key, i32::from(toggled));
    true
}

/// `MainToolBar::UpdateBrushSize` toggles: (rectangular,
/// circular, size tools 1..=7). Every non-circle shape takes
/// the rectangular branch, and a size outside the seven steps
/// (0/1/2/4/6/8/11) untoggles all size tools. The constructor
/// starts at rectangular + Size 1, i.e. `(false, 0)`.
pub fn toolbar_size_toggles(circular: bool, size: i32) -> (bool, bool, [bool; 7]) {
    (
        !circular,
        circular,
        std::array::from_fn(|index| BRUSH_SIZE_STEPS[index].original_size == size),
    )
}

/// `MainToolBar::OnStandardButtonClick` dispatch: the GUI
/// action each Standard tool runs (Paste is `PreparePaste`,
/// not a direct paste). No editor guard — disabled tools
/// simply never fire. Unknown ids do nothing.
pub fn toolbar_standard_action(tool_id: &str) -> Option<&'static str> {
    Some(match tool_id {
        "wxID_NEW" => "NEW",
        "wxID_OPEN" => "OPEN",
        "wxID_SAVE" => "SAVE",
        "wxID_SAVEAS" => "SAVE_AS",
        "wxID_UNDO" => "UNDO",
        "wxID_REDO" => "REDO",
        "wxID_CUT" => "CUT",
        "wxID_COPY" => "COPY",
        "wxID_PASTE" => "PASTE",
        _ => return None,
    })
}

/// `MainToolBar::OnBrushesButtonClick`: with no editor open
/// the handler returns before dispatching; otherwise the
/// clicked tool's brush singleton is selected.
pub fn toolbar_brush_click(tool_id: &str, editor_open: bool) -> Option<&'static str> {
    if !editor_open {
        return None;
    }
    BRUSHES_TOOLS
        .iter()
        .position(|tool| tool.id == tool_id)
        .map(|index| BRUSHES_TOOL_BRUSHES[index])
}

/// One `MainToolBar::OnSizesButtonClick` outcome.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolbarSizesClick {
    /// `GUI::SetBrushShape` (true = `BRUSHSHAPE_CIRCLE`).
    Shape(bool),
    /// `GUI::SetBrushSize` with the original radius-like size.
    Size(i32),
}

/// `MainToolBar::OnSizesButtonClick`: guarded on an open
/// editor like the Brushes handler.
pub fn toolbar_sizes_click(tool_id: &str, editor_open: bool) -> Option<ToolbarSizesClick> {
    if !editor_open {
        return None;
    }
    Some(match tool_id {
        "TOOLBAR_SIZES_CIRCULAR" => ToolbarSizesClick::Shape(true),
        "TOOLBAR_SIZES_RECTANGULAR" => ToolbarSizesClick::Shape(false),
        "TOOLBAR_SIZES_1" => ToolbarSizesClick::Size(0),
        "TOOLBAR_SIZES_2" => ToolbarSizesClick::Size(1),
        "TOOLBAR_SIZES_3" => ToolbarSizesClick::Size(2),
        "TOOLBAR_SIZES_4" => ToolbarSizesClick::Size(4),
        "TOOLBAR_SIZES_5" => ToolbarSizesClick::Size(6),
        "TOOLBAR_SIZES_6" => ToolbarSizesClick::Size(8),
        "TOOLBAR_SIZES_7" => ToolbarSizesClick::Size(11),
        _ => return None,
    })
}

/// Screenshot image format from `SCREENSHOT_FORMAT`
/// (`MapCanvas::TakeScreenshot`): bmp/png/jpg/jpeg/tga are known,
/// anything else falls back to png with the original status text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScreenshotFormat {
    Bmp,
    Png,
    Jpeg,
    Tga,
}

impl ScreenshotFormat {
    /// File extension the original sets (`wxFileName::SetExt` with
    /// the configured string, so "jpeg" stays "jpeg").
    pub fn extension(self, configured: &str) -> &str {
        match self {
            ScreenshotFormat::Bmp => "bmp",
            ScreenshotFormat::Png => "png",
            ScreenshotFormat::Tga => "tga",
            ScreenshotFormat::Jpeg => {
                if configured == "jpeg" {
                    "jpeg"
                } else {
                    "jpg"
                }
            }
        }
    }
}

/// Resolve the configured format; the second element is the
/// original's fallback status text when the format is unknown.
pub fn screenshot_format(configured: &str) -> (ScreenshotFormat, Option<String>) {
    match configured {
        "bmp" => (ScreenshotFormat::Bmp, None),
        "png" => (ScreenshotFormat::Png, None),
        "jpg" | "jpeg" => (ScreenshotFormat::Jpeg, None),
        "tga" => (ScreenshotFormat::Tga, None),
        other => (
            ScreenshotFormat::Png,
            Some(format!(
                "Unknown screenshot format '{other}', switching to default (png)"
            )),
        ),
    }
}

/// `screenshot_YYYY-M-D-H-M-S` file stem (`MapCanvas::TakeScreenshot`
/// builds it from `localtime`, zero-padding only the month).
/// `local_seconds` is the wall-clock time as seconds since the
/// epoch would read in UTC — the caller adds the local UTC
/// offset (see [`tzif_utc_offset_seconds`]). The shape,
/// including the unpadded day/hour/minute/second, matches the
/// original.
pub fn screenshot_file_stem(local_seconds: i64) -> String {
    let days = local_seconds.div_euclid(86_400);
    let seconds_of_day = local_seconds.rem_euclid(86_400);
    let (hour, minute, second) = (
        seconds_of_day / 3600,
        (seconds_of_day % 3600) / 60,
        seconds_of_day % 60,
    );
    // Civil-from-days (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let day_of_era = z.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_prime + 2) / 5 + 1;
    let month = if month_prime < 10 {
        month_prime + 3
    } else {
        month_prime - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    // The original pads the month to two digits and nothing else.
    format!("screenshot_{year}-{month:02}-{day}-{hour}-{minute}-{second}")
}

/// Where a screenshot lands, preserving the original's
/// `wxFileName` quirk: `OnTakeScreenshot` appends "/" only when
/// `SCREENSHOT_DIRECTORY` already ends in a slash, and
/// `wxFileName(path).SetName(stem)` then treats a slash-less value
/// as a file name to replace — so only a trailing-slash directory
/// (or the empty default, meaning the working directory) is
/// honoured; "shots" without a slash writes to the working
/// directory, not into `shots/`.
pub fn screenshot_path(
    directory_setting: &str,
    format_setting: &str,
    local_seconds: i64,
) -> (PathBuf, ScreenshotFormat, Option<String>) {
    let (format, warning) = screenshot_format(format_setting);
    let file_name = format!(
        "{}.{}",
        screenshot_file_stem(local_seconds),
        format.extension(format_setting)
    );
    let path = if directory_setting.ends_with('/') || directory_setting.ends_with('\\') {
        // The original appends another "/" here; PathBuf joining
        // normalises the doubled separator away.
        PathBuf::from(directory_setting).join(file_name)
    } else {
        PathBuf::from(file_name)
    };
    (path, format, warning)
}

/// Wall-clock seconds (the `local_seconds` shape
/// [`screenshot_file_stem`] takes) for a civil date/time as a
/// platform local-time call reports it — on Windows,
/// `GetLocalTime`'s `SYSTEMTIME` fields, the OS-side equivalent
/// of the original's `localtime_s`. `None` for a date/time that
/// does not exist (month outside 1..=12, a day past the month's
/// end including leap years, hour/minute/second out of range),
/// so a bogus platform reading falls back instead of naming a
/// screenshot after a normalized date.
pub fn civil_local_seconds(
    year: i64,
    month: u32,
    day: u32,
    hour: u32,
    minute: u32,
    second: u32,
) -> Option<i64> {
    let leap = year.rem_euclid(4) == 0 && (year.rem_euclid(100) != 0 || year.rem_euclid(400) == 0);
    let days_in_month = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return None,
    };
    if day == 0 || day > days_in_month || hour >= 24 || minute >= 60 || second >= 60 {
        return None;
    }
    Some(
        days_from_civil(year, month, day) * 86_400
            + i64::from(hour) * 3600
            + i64::from(minute) * 60
            + i64::from(second),
    )
}

/// The UTC offset in effect at `unix_seconds` in a TZif zone
/// file (`/etc/localtime`, `/usr/share/zoneinfo/...`), the data
/// `localtime_r` reads for the screenshot file name. Parses
/// version 1 and the 64-bit version 2/3 block when present;
/// before the first transition the first standard-time type (or
/// the first type) applies, as in the reference implementation.
/// At and after the last transition of a version 2/3 file the
/// POSIX footer rule (the `\nTZ\n` after the 64-bit block)
/// takes over, evaluated by [`posix_tz_utc_offset_seconds`];
/// with no transitions the footer is ignored, again as in the
/// reference implementation. `None` for anything that is not a
/// well-formed TZif file.
pub fn tzif_utc_offset_seconds(data: &[u8], unix_seconds: i64) -> Option<i32> {
    fn be_u32(data: &[u8], at: usize) -> Option<u32> {
        Some(u32::from_be_bytes(data.get(at..at + 4)?.try_into().ok()?))
    }
    fn be_i32(data: &[u8], at: usize) -> Option<i32> {
        Some(i32::from_be_bytes(data.get(at..at + 4)?.try_into().ok()?))
    }
    fn be_i64(data: &[u8], at: usize) -> Option<i64> {
        Some(i64::from_be_bytes(data.get(at..at + 8)?.try_into().ok()?))
    }
    // One header + data block; returns the offset and the end of
    // the block, so a v2 file's second block can follow.
    fn block(
        data: &[u8],
        at: usize,
        wide: bool,
        unix_seconds: i64,
    ) -> Option<(Option<i32>, usize, Option<i64>)> {
        if data.get(at..at + 4)? != b"TZif" {
            return None;
        }
        let counts = |i: usize| be_u32(data, at + 20 + 4 * i).map(|v| v as usize);
        let (isutcnt, isstdcnt, leapcnt, timecnt, typecnt, charcnt) = (
            counts(0)?,
            counts(1)?,
            counts(2)?,
            counts(3)?,
            counts(4)?,
            counts(5)?,
        );
        if typecnt == 0 {
            return None;
        }
        let time_size = if wide { 8 } else { 4 };
        let times_at = at + 44;
        let types_at = times_at + timecnt * time_size;
        let ttinfo_at = types_at + timecnt;
        let end =
            ttinfo_at + typecnt * 6 + charcnt + leapcnt * (time_size + 4) + isstdcnt + isutcnt;
        if end > data.len() {
            return None;
        }
        let offset_of = |type_index: usize| -> Option<i32> {
            if type_index >= typecnt {
                return None;
            }
            be_i32(data, ttinfo_at + type_index * 6)
        };
        let is_dst = |type_index: usize| data[ttinfo_at + type_index * 6 + 4] != 0;
        // The type in effect: the last transition at or before
        // the time, else the first standard-time type.
        let mut chosen = (0..typecnt).find(|&i| !is_dst(i)).unwrap_or(0);
        let mut last_transition = None;
        for i in 0..timecnt {
            let transition = if wide {
                be_i64(data, times_at + i * 8)?
            } else {
                i64::from(be_i32(data, times_at + i * 4)?)
            };
            last_transition = Some(transition);
            if transition <= unix_seconds {
                chosen = data[types_at + i] as usize;
            } else {
                break;
            }
        }
        Some((offset_of(chosen), end, last_transition))
    }
    let version = *data.get(4)?;
    let (offset, end, _) = block(data, 0, false, unix_seconds)?;
    if version >= b'2' {
        // The 64-bit block supersedes the 32-bit one.
        if let Some((wide_offset, wide_end, last_transition)) = block(data, end, true, unix_seconds)
        {
            if let Some(last) = last_transition {
                if unix_seconds >= last {
                    // The footer is a newline, a POSIX TZ string
                    // and a newline; it governs from the last
                    // transition on.
                    if let Some(footer) = data
                        .get(wide_end..)
                        .and_then(|rest| rest.strip_prefix(b"\n"))
                        .and_then(|rest| rest.strip_suffix(b"\n"))
                        .and_then(|rest| std::str::from_utf8(rest).ok())
                        .filter(|footer| !footer.is_empty())
                    {
                        if let Some(footer_offset) =
                            posix_tz_utc_offset_seconds(footer, unix_seconds)
                        {
                            return Some(footer_offset);
                        }
                    }
                }
            }
            return wide_offset;
        }
    }
    offset
}

/// A parsed POSIX `TZ` string: `std offset[dst[offset]
/// [,start[/time],end[/time]]]`, the form the `TZ` environment
/// variable and the TZif footer carry. Offsets are stored as
/// UTC offsets (the written value is what is added to local
/// time to get UTC, so the sign flips on parse).
struct PosixTz {
    std_offset: i32,
    /// DST UTC offset and the start/end rules, when a DST name
    /// is present.
    dst: Option<(i32, PosixTzRule, PosixTzRule)>,
}

#[derive(Clone, Copy, PartialEq)]
struct PosixTzRule {
    date: PosixTzDate,
    /// Seconds into the rule day; may be negative or past
    /// 24:00 (`/-1`, `/24`), as the reference allows.
    time: i64,
    /// What `time` is measured in: wall clock in effect before
    /// the transition (the default), standard time (`s`
    /// suffix) or UTC (`u`/`g`/`z` suffix, a TZif-footer
    /// extension).
    basis: PosixTzBasis,
}

#[derive(Clone, Copy, PartialEq)]
enum PosixTzDate {
    /// `Jn`, 1..=365 with 29 February never counted.
    JulianNoLeap(u32),
    /// `n`, 0..=365 zero-based day of the year, leap day
    /// counted.
    DayOfYear(u32),
    /// `Mm.w.d`: month 1..=12, week 1..=5 (5 = last), weekday
    /// 0..=6 with Sunday 0.
    MonthWeekDay { month: u32, week: u32, weekday: u32 },
}

#[derive(Clone, Copy, PartialEq)]
enum PosixTzBasis {
    Wall,
    Standard,
    Utc,
}

fn parse_posix_tz(tz: &str) -> Option<PosixTz> {
    fn name(rest: &str) -> Option<&str> {
        if let Some(stripped) = rest.strip_prefix('<') {
            let end = stripped.find('>')?;
            if end == 0 {
                return None;
            }
            return Some(&stripped[end + 1..]);
        }
        let name_len = rest
            .find(|c: char| !c.is_ascii_alphabetic())
            .unwrap_or(rest.len());
        if name_len < 3 {
            return None;
        }
        Some(&rest[name_len..])
    }
    // `[-+]hh[:mm[:ss]]` as written (added to local time to
    // get UTC); returns the UTC offset and the rest.
    fn offset(rest: &str) -> Option<(i32, &str)> {
        let (sign, rest) = match rest.strip_prefix('-') {
            Some(rest) => (1, rest),
            None => (-1, rest.strip_prefix('+').unwrap_or(rest)),
        };
        let hms_len = rest
            .find(|c: char| !(c.is_ascii_digit() || c == ':'))
            .unwrap_or(rest.len());
        let (hms, rest) = rest.split_at(hms_len);
        let mut fields = hms.split(':');
        let hours: i32 = fields.next()?.parse().ok()?;
        let minutes: i32 = fields.next().map_or(Ok(0), str::parse).ok()?;
        let seconds: i32 = fields.next().map_or(Ok(0), str::parse).ok()?;
        if fields.next().is_some() || hours > 24 || minutes > 59 || seconds > 59 {
            return None;
        }
        Some((sign * (hours * 3600 + minutes * 60 + seconds), rest))
    }
    fn rule(text: &str) -> Option<PosixTzRule> {
        let (date_text, time) = match text.split_once('/') {
            Some((date, time)) => (date, Some(time)),
            None => (text, None),
        };
        let date = if let Some(rest) = date_text.strip_prefix('M') {
            let mut fields = rest.split('.');
            let month: u32 = fields.next()?.parse().ok()?;
            let week: u32 = fields.next()?.parse().ok()?;
            let weekday: u32 = fields.next()?.parse().ok()?;
            if fields.next().is_some()
                || !(1..=12).contains(&month)
                || !(1..=5).contains(&week)
                || weekday > 6
            {
                return None;
            }
            PosixTzDate::MonthWeekDay {
                month,
                week,
                weekday,
            }
        } else if let Some(rest) = date_text.strip_prefix('J') {
            let day: u32 = rest.parse().ok()?;
            if !(1..=365).contains(&day) {
                return None;
            }
            PosixTzDate::JulianNoLeap(day)
        } else {
            let day: u32 = date_text.parse().ok()?;
            if day > 365 {
                return None;
            }
            PosixTzDate::DayOfYear(day)
        };
        // The transition time defaults to 02:00 wall clock.
        let (time, basis) = match time {
            None => (2 * 3600, PosixTzBasis::Wall),
            Some(time) => {
                let (time, basis) = match time.chars().last() {
                    Some('w') => (&time[..time.len() - 1], PosixTzBasis::Wall),
                    Some('s') => (&time[..time.len() - 1], PosixTzBasis::Standard),
                    Some('u' | 'g' | 'z') => (&time[..time.len() - 1], PosixTzBasis::Utc),
                    _ => (time, PosixTzBasis::Wall),
                };
                let (sign, time) = match time.strip_prefix('-') {
                    Some(time) => (-1i64, time),
                    None => (1, time.strip_prefix('+').unwrap_or(time)),
                };
                let mut fields = time.split(':');
                let hours: i64 = fields.next()?.parse().ok()?;
                let minutes: i64 = fields.next().map_or(Ok(0), str::parse).ok()?;
                let seconds: i64 = fields.next().map_or(Ok(0), str::parse).ok()?;
                if fields.next().is_some() || hours > 167 || minutes > 59 || seconds > 59 {
                    return None;
                }
                (sign * (hours * 3600 + minutes * 60 + seconds), basis)
            }
        };
        Some(PosixTzRule { date, time, basis })
    }

    let (std_offset, rest) = offset(name(tz)?)?;
    if rest.is_empty() {
        return Some(PosixTz {
            std_offset,
            dst: None,
        });
    }
    let rest = name(rest)?;
    // The DST offset defaults to one hour ahead of standard.
    let (dst_offset, rest) = if rest.starts_with(',') || rest.is_empty() {
        (std_offset + 3600, rest)
    } else {
        offset(rest)?
    };
    let (start, end) = if rest.is_empty() {
        // A DST name with no rule takes the reference
        // implementation's default (current United States)
        // rule.
        (rule("M3.2.0")?, rule("M11.1.0")?)
    } else {
        let mut parts = rest.strip_prefix(',')?.split(',');
        let start = rule(parts.next()?)?;
        let end = rule(parts.next()?)?;
        if parts.next().is_some() {
            return None;
        }
        (start, end)
    };
    Some(PosixTz {
        std_offset,
        dst: Some((dst_offset, start, end)),
    })
}

impl PosixTz {
    fn offset_at(&self, unix_seconds: i64) -> i32 {
        let Some((dst_offset, start, end)) = self.dst else {
            return self.std_offset;
        };
        if start == end {
            // Identical start and end rules keep DST in effect
            // all year in the reference implementation.
            return dst_offset;
        }
        // The transitions of the surrounding years, so a DST
        // season spanning the year boundary (southern
        // hemisphere) resolves from its start in the previous
        // year.
        let year = civil_year(unix_seconds.div_euclid(86_400));
        let mut transitions = Vec::with_capacity(6);
        for year in year - 1..=year + 1 {
            transitions.push((self.rule_instant(year, start, true, dst_offset), dst_offset));
            transitions.push((
                self.rule_instant(year, end, false, dst_offset),
                self.std_offset,
            ));
        }
        transitions.sort_by_key(|&(instant, _)| instant);
        transitions
            .iter()
            .rev()
            .find(|&&(instant, _)| instant <= unix_seconds)
            .map_or(self.std_offset, |&(_, offset)| offset)
    }

    /// The UTC instant a rule fires in `year`: the rule date
    /// plus its time, measured in wall clock before the
    /// transition (standard for the start, DST for the end),
    /// standard time or UTC per the suffix.
    fn rule_instant(&self, year: i64, rule: PosixTzRule, is_start: bool, dst_offset: i32) -> i64 {
        let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
        let january_first = days_from_civil(year, 1, 1);
        let day = match rule.date {
            PosixTzDate::JulianNoLeap(day) => {
                january_first + i64::from(day) - 1 + i64::from(leap && day > 59)
            }
            PosixTzDate::DayOfYear(day) => january_first + i64::from(day),
            PosixTzDate::MonthWeekDay {
                month,
                week,
                weekday,
            } => {
                let first = days_from_civil(year, month, 1);
                // Epoch day 0 was a Thursday; Sunday is 0.
                let first_weekday = (first + 4).rem_euclid(7);
                let mut day = first
                    + (i64::from(weekday) - first_weekday).rem_euclid(7)
                    + i64::from(week - 1) * 7;
                let month_days = match month {
                    2 if leap => 29,
                    2 => 28,
                    4 | 6 | 9 | 11 => 30,
                    _ => 31,
                };
                if day - first >= month_days {
                    day -= 7;
                }
                day
            }
        };
        let basis_offset = match rule.basis {
            PosixTzBasis::Wall if is_start => self.std_offset,
            PosixTzBasis::Wall => dst_offset,
            PosixTzBasis::Standard => self.std_offset,
            PosixTzBasis::Utc => 0,
        };
        day * 86_400 + rule.time - i64::from(basis_offset)
    }
}

/// Days since the epoch for a civil date (Howard Hinnant's
/// algorithm, the inverse of the one in
/// [`screenshot_file_stem`]).
fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year.rem_euclid(400);
    let month_prime = if month > 2 { month - 3 } else { month + 9 };
    let day_of_year = (153 * i64::from(month_prime) + 2) / 5 + i64::from(day) - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

/// The civil year containing an epoch day.
fn civil_year(days: i64) -> i64 {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let day_of_era = z.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let month = if month_prime < 10 {
        month_prime + 3
    } else {
        month_prime - 9
    };
    year_of_era + era * 400 + i64::from(month <= 2)
}

/// The UTC offset in effect at `unix_seconds` under a POSIX
/// `TZ` string (`EST5`, `CET-1CEST,M3.5.0,M10.5.0/3`,
/// `CST6CDT`, `<+0545>-5:45`): the standard/DST offsets and
/// the start/end rules are all evaluated, as `localtime`
/// evaluates them for the screenshot file name. Zone-name
/// values (`Europe/Warsaw`) return `None` and are the
/// caller's to resolve through the zoneinfo database.
pub fn posix_tz_utc_offset_seconds(tz: &str, unix_seconds: i64) -> Option<i32> {
    Some(parse_posix_tz(tz)?.offset_at(unix_seconds))
}

/// The standard-time UTC offset of a POSIX `TZ` string,
/// ignoring any DST rule.
pub fn posix_tz_std_offset_seconds(tz: &str) -> Option<i32> {
    Some(parse_posix_tz(tz)?.std_offset)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toolbar_toggles_flip_their_settings() {
        let mut settings = Settings::new();
        // Shipped defaults: only Standard starts shown.
        for toggle in TOOLBAR_TOGGLES {
            assert_eq!(
                toolbar_checked(&settings, toggle),
                toggle.action == "VIEW_TOOLBARS_STANDARD",
                "{}",
                toggle.action
            );
        }
        assert_eq!(
            toggle_toolbar_action(&mut settings, "VIEW_TOOLBARS_BRUSHES"),
            Some(true)
        );
        assert_eq!(
            toggle_toolbar_action(&mut settings, "VIEW_TOOLBARS_BRUSHES"),
            Some(false)
        );
        assert_eq!(toggle_toolbar_action(&mut settings, "SHOW_GRID"), None);
        // Indicators has an action but no menubar.xml submenu entry.
        assert!(toolbar_toggle("VIEW_TOOLBARS_INDICATORS").is_some());
    }

    #[test]
    fn brush_size_steps_map_radius_to_diameter() {
        let original: Vec<i32> = BRUSH_SIZE_STEPS.iter().map(|s| s.original_size).collect();
        assert_eq!(original, [0, 1, 2, 4, 6, 8, 11]);
        for step in BRUSH_SIZE_STEPS {
            assert_eq!(step.diameter, 2 * step.original_size + 1);
        }
    }

    #[test]
    fn toolbar_position_validation_matches_position_is_valid() {
        assert!(!toolbar_position_valid(0, 0, 0));
        assert!(toolbar_position_valid(0, 0, 7));
        assert!(toolbar_position_valid(65000, 65000, 15));
        assert!(!toolbar_position_valid(65001, 0, 7));
        assert!(!toolbar_position_valid(100, 100, 16));
        assert!(!toolbar_position_valid(-1, 100, 7));
    }

    #[test]
    fn toolbar_position_syncs_enable_and_maxima_to_the_map() {
        let mut bar = ToolbarPosition::new();
        // Constructor maxima before any UpdateButtons.
        assert_eq!(bar.ctrl.x_field.max_value, 65000);
        assert_eq!(bar.ctrl.y_field.max_value, 65000);
        assert_eq!(bar.ctrl.z_field.max_value, 15);
        assert_eq!(
            TOOLBAR_POSITION_TOOLTIPS,
            ["X Coordinate", "Y Coordinate", "Z Coordinate"]
        );
        assert_eq!(TOOLBAR_POSITION_GO_TOOLTIP, "Go To Position");

        // No map: fields disabled, maxima untouched; Go stays
        // enabled (EnableTool finds no such tool).
        bar.update_buttons(None);
        assert!(bar.go_enabled);
        assert!(!bar.ctrl.x_field.enabled);
        assert!(!bar.ctrl.y_field.enabled);
        assert!(!bar.ctrl.z_field.enabled);
        assert_eq!(bar.ctrl.x_field.max_value, 65000);

        // A map enables everything and re-points X/Y maxima;
        // a value past the new maximum re-clamps at once.
        assert!(bar.ctrl.paste_clipboard_text("{x = 5000, y = 300, z = 7}"));
        bar.update_buttons(Some((1024, 1024)));
        assert!(bar.go_enabled);
        assert!(bar.ctrl.x_field.enabled && bar.ctrl.y_field.enabled && bar.ctrl.z_field.enabled);
        assert_eq!(bar.ctrl.x_field.max_value, 1024);
        assert_eq!(bar.ctrl.y_field.max_value, 1024);
        assert_eq!(bar.ctrl.z_field.max_value, 15);
        assert_eq!(bar.ctrl.get_position(), Position::new(1024, 300, 7));

        // Same-size sync is a no-op: typing past the maximum is
        // not clamped until Enter/focus loss.
        bar.ctrl.x_field.user_edit("9999");
        bar.update_buttons(Some((1024, 1024)));
        assert_eq!(bar.ctrl.x_field.text, "9999");

        // Closing the map disables the fields but keeps the
        // last maxima (and Go enabled).
        bar.update_buttons(None);
        assert!(bar.go_enabled);
        assert_eq!(bar.ctrl.x_field.max_value, 1024);

        // Tab chain X → Y → Z → Go, unbound on Go.
        assert_eq!(
            ToolbarPosition::tab_next(ToolbarPositionField::X),
            Some(ToolbarPositionField::Y)
        );
        assert_eq!(
            ToolbarPosition::tab_next(ToolbarPositionField::Y),
            Some(ToolbarPositionField::Z)
        );
        assert_eq!(
            ToolbarPosition::tab_next(ToolbarPositionField::Z),
            Some(ToolbarPositionField::Go)
        );
        assert_eq!(ToolbarPosition::tab_next(ToolbarPositionField::Go), None);

        // Go/Enter jump only with a map and a valid position.
        bar.ctrl.set_position(Position::new(100, 200, 7));
        assert_eq!(bar.go_target(true), Some(Position::new(100, 200, 7)));
        assert_eq!(bar.go_target(false), None);
        bar.ctrl.set_position(Position::new(0, 0, 0));
        assert_eq!(bar.go_target(true), None);
    }

    #[test]
    fn screenshot_names_pad_only_the_month() {
        // 2026-12-18 22:25:04 UTC.
        assert_eq!(
            screenshot_file_stem(1_797_632_704),
            "screenshot_2026-12-18-22-25-4"
        );
        // 2027-01-05 03:04:05 UTC: month padded, the rest not.
        assert_eq!(
            screenshot_file_stem(1_799_118_245),
            "screenshot_2027-01-5-3-4-5"
        );
    }

    #[test]
    fn screenshot_path_preserves_the_wxfilename_quirk() {
        let (path, format, warning) = screenshot_path("", "png", 1_797_632_704);
        assert_eq!(path, PathBuf::from("screenshot_2026-12-18-22-25-4.png"));
        assert_eq!(format, ScreenshotFormat::Png);
        assert!(warning.is_none());

        let (path, _, _) = screenshot_path("shots/", "jpg", 1_797_632_704);
        assert_eq!(
            path,
            PathBuf::from("shots/screenshot_2026-12-18-22-25-4.jpg")
        );

        // No trailing slash: the directory is treated as a file
        // name and replaced, landing in the working directory.
        let (path, _, _) = screenshot_path("shots", "jpeg", 1_797_632_704);
        assert_eq!(path, PathBuf::from("screenshot_2026-12-18-22-25-4.jpeg"));

        let (path, format, warning) = screenshot_path("", "gif", 1_797_632_704);
        assert_eq!(format, ScreenshotFormat::Png);
        assert_eq!(
            warning.as_deref(),
            Some("Unknown screenshot format 'gif', switching to default (png)")
        );
        assert!(path.to_string_lossy().ends_with(".png"));
    }
    #[test]
    fn civil_local_seconds_round_trips_the_screenshot_stem() {
        // The SYSTEMTIME-shaped fields convert to exactly the
        // local_seconds the stem formatter reads back.
        assert_eq!(
            civil_local_seconds(2026, 12, 18, 22, 25, 4),
            Some(1_797_632_704)
        );
        assert_eq!(
            screenshot_file_stem(civil_local_seconds(2027, 1, 5, 3, 4, 5).unwrap()),
            "screenshot_2027-01-5-3-4-5"
        );
        // Leap day exists in 2024 and 2000, not in 2026 or 1900.
        assert!(civil_local_seconds(2024, 2, 29, 0, 0, 0).is_some());
        assert!(civil_local_seconds(2000, 2, 29, 0, 0, 0).is_some());
        assert_eq!(civil_local_seconds(2026, 2, 29, 0, 0, 0), None);
        assert_eq!(civil_local_seconds(1900, 2, 29, 0, 0, 0), None);
        // Out-of-range fields are rejected, never normalized.
        assert_eq!(civil_local_seconds(2026, 0, 1, 0, 0, 0), None);
        assert_eq!(civil_local_seconds(2026, 13, 1, 0, 0, 0), None);
        assert_eq!(civil_local_seconds(2026, 4, 31, 0, 0, 0), None);
        assert_eq!(civil_local_seconds(2026, 1, 0, 0, 0, 0), None);
        assert_eq!(civil_local_seconds(2026, 1, 1, 24, 0, 0), None);
        assert_eq!(civil_local_seconds(2026, 1, 1, 0, 60, 0), None);
        assert_eq!(civil_local_seconds(2026, 1, 1, 0, 0, 60), None);
    }

    #[test]
    fn toolbar_tool_specs_match_the_constructor() {
        // Pane order: Sizes (Position 3) before Position (4).
        assert_eq!(
            TOOLBAR_PANE_ORDER,
            [
                "VIEW_TOOLBARS_STANDARD",
                "VIEW_TOOLBARS_BRUSHES",
                "VIEW_TOOLBARS_SIZES",
                "VIEW_TOOLBARS_POSITION",
                "VIEW_TOOLBARS_INDICATORS",
            ]
        );
        // Standard: normal tools, stock art, separators before
        // Undo and Cut, short-help tooltips.
        assert_eq!(STANDARD_TOOLS.len(), 9);
        assert!(STANDARD_TOOLS.iter().all(|t| !t.check));
        assert!(STANDARD_TOOLS
            .iter()
            .all(|t| matches!(t.icon, ToolbarIcon::WxStock(_))));
        let separators: Vec<&str> = STANDARD_TOOLS
            .iter()
            .filter(|t| t.separator_before)
            .map(|t| t.id)
            .collect();
        assert_eq!(separators, ["wxID_UNDO", "wxID_CUT"]);
        assert_eq!(STANDARD_TOOLS[3].tooltip, "Save Map As...");

        // Brushes: twelve check tools, separators before the zone
        // group and the door group; the no-logout art id keeps
        // the original ART_NOLOOUT_BRUSH typo.
        assert_eq!(BRUSHES_TOOLS.len(), 12);
        assert!(BRUSHES_TOOLS.iter().all(|t| t.check));
        let separators: Vec<&str> = BRUSHES_TOOLS
            .iter()
            .filter(|t| t.separator_before)
            .map(|t| t.id)
            .collect();
        assert_eq!(
            separators,
            ["PALETTE_TERRAIN_PZ_TOOL", "PALETTE_TERRAIN_NORMAL_DOOR"]
        );
        assert_eq!(BRUSHES_TOOLS[4].icon, ToolbarIcon::Art("ART_NOLOOUT_BRUSH"));
        assert_eq!(BRUSHES_TOOLS[0].tooltip, "Border");

        // Sizes: Rectangular added before Circular; size bitmaps
        // swap with the shape.
        assert_eq!(SIZES_SHAPE_TOOLS[0].id, "TOOLBAR_SIZES_RECTANGULAR");
        assert_eq!(toolbar_size_art_id(true, 1), Some("ART_CIRCULAR_1"));
        assert_eq!(toolbar_size_art_id(true, 7), Some("ART_CIRCULAR_7"));
        assert_eq!(toolbar_size_art_id(false, 4), Some("ART_RECTANGULAR_4"));
        assert_eq!(toolbar_size_art_id(true, 0), None);
        assert_eq!(toolbar_size_art_id(false, 8), None);

        // Indicators: three tools only — no avoidables tool was
        // ever added, despite the ToggleTool call for it.
        assert_eq!(INDICATORS_TOOLS.len(), 3);
        assert!(INDICATORS_TOOLS
            .iter()
            .all(|t| !t.id.contains("AVOIDABLES")));
    }

    #[test]
    fn main_toolbar_perspective_enablement_and_dispatch() {
        // Constructor sizes.
        assert_eq!(TOOLBAR_ICON_SIZE, (16, 16));
        assert_eq!(TOOLBAR_POSITION_FIELD_SIZES, [(60, 20), (60, 20), (35, 20)]);
        assert_eq!(TOOLBAR_POSITION_GO_SIZE, (22, 20));

        // Panes: perspective order puts Position before Sizes,
        // pane positions put Sizes (3) before Position (4).
        let ids: Vec<&str> = TOOLBAR_PANES.iter().map(|pane| pane.id).collect();
        assert_eq!(
            ids,
            [
                "TOOLBAR_STANDARD",
                "TOOLBAR_BRUSHES",
                "TOOLBAR_POSITION",
                "TOOLBAR_SIZES",
                "TOOLBAR_INDICATORS"
            ]
        );
        assert!(TOOLBAR_PANES.iter().all(|pane| pane.row == 1));
        assert_eq!(toolbar_pane("TOOLBAR_SIZES").unwrap().position, 3);
        assert_eq!(toolbar_pane("TOOLBAR_POSITION").unwrap().position, 4);
        assert_eq!(toolbar_pane("TOOLBAR_NOPE"), None);
        assert_eq!(
            show_toolbar_pane("TOOLBAR_BRUSHES", true),
            Some(("brushes_toolbar", true))
        );
        assert_eq!(show_toolbar_pane("TOOLBAR_NOPE", true), None);

        // HideAll hides non-toolbar panes only; with just the
        // five toolbars (the constructor call) it hides none.
        let ctor_panes: Vec<(&str, bool)> = TOOLBAR_PANES
            .iter()
            .map(|pane| (pane.pane_name, true))
            .collect();
        assert!(hide_all_toolbar_panes(&ctor_panes).is_empty());
        assert_eq!(
            hide_all_toolbar_panes(&[("palette", false), ("standard_toolbar", true)]),
            ["palette"]
        );

        // LoadPerspective: shown bars load a non-empty layout
        // then show; hidden bars hide without reading theirs.
        let mut settings = Settings::new();
        settings.set_string(
            ConfigKey::ToolbarStandardLayout,
            "name=standard_toolbar;dir=1",
        );
        settings.set_string(ConfigKey::ToolbarBrushesLayout, "stale");
        let entries = load_toolbar_perspective(&settings);
        assert!(entries[0].show);
        assert_eq!(
            entries[0].load_layout.as_deref(),
            Some("name=standard_toolbar;dir=1")
        );
        assert!(!entries[1].show);
        assert_eq!(entries[1].load_layout, None);
        // Shown but empty layout: show without loading.
        settings.set_integer(ConfigKey::ShowToolbarBrushes, 1);
        settings.set_string(ConfigKey::ToolbarBrushesLayout, "");
        let entries = load_toolbar_perspective(&settings);
        assert!(entries[1].show);
        assert_eq!(entries[1].load_layout, None);

        // SavePerspective writes only shown bars; a hidden
        // bar's stale layout survives.
        settings.set_string(ConfigKey::ToolbarSizesLayout, "stale-sizes");
        save_toolbar_perspective(
            &mut settings,
            &[
                ("TOOLBAR_STANDARD", "saved-standard"),
                ("TOOLBAR_BRUSHES", "saved-brushes"),
                ("TOOLBAR_SIZES", "saved-sizes"),
            ],
        );
        assert_eq!(
            settings.get_string(ConfigKey::ToolbarStandardLayout),
            "saved-standard"
        );
        assert_eq!(
            settings.get_string(ConfigKey::ToolbarBrushesLayout),
            "saved-brushes"
        );
        assert_eq!(
            settings.get_string(ConfigKey::ToolbarSizesLayout),
            "stale-sizes"
        );

        // UpdateButtons enablement.
        let none = toolbar_enablement(false, false, true, true, true);
        assert!(none.new && none.open && none.position_go && none.indicators);
        assert!(!none.save && !none.undo && !none.paste && !none.cut);
        assert!(!none.brushes && !none.sizes && !none.position_fields);
        let host = toolbar_enablement(true, false, true, false, true);
        assert!(host.save && host.save_as && host.undo && !host.redo && host.paste);
        assert!(host.cut && host.copy && host.brushes && host.sizes && host.position_fields);
        let client = toolbar_enablement(true, true, false, false, false);
        assert!(!client.save && !client.save_as && client.cut && client.brushes);

        // UpdateBrushButtons: singleton identity, none clears.
        assert_eq!(BRUSHES_TOOL_BRUSHES.len(), BRUSHES_TOOLS.len());
        let toggles = toolbar_brush_toggles(Some("rook_brush"));
        assert_eq!(toggles.iter().filter(|on| **on).count(), 1);
        assert!(toggles[3]);
        assert!(toolbar_brush_toggles(None).iter().all(|on| !on));
        assert!(toolbar_brush_toggles(Some("grass")).iter().all(|on| !on));

        // Indicators: toggles from settings (avoidables
        // included), click writes back, unknown id is a no-op.
        assert_eq!(toolbar_indicator_toggles(&settings), [false; 4]);
        assert!(toolbar_indicator_click(
            &mut settings,
            "TOOLBAR_HOOKS",
            true
        ));
        assert!(toolbar_indicator_click(
            &mut settings,
            "TOOLBAR_AVOIDABLES",
            true
        ));
        assert_eq!(
            toolbar_indicator_toggles(&settings),
            [true, false, false, true]
        );
        assert!(!toolbar_indicator_click(
            &mut settings,
            "TOOLBAR_NOPE",
            true
        ));

        // UpdateBrushSize toggles, incl. the constructor state
        // and a non-step size untoggling every size tool.
        assert_eq!(
            toolbar_size_toggles(false, 0),
            (
                true,
                false,
                [true, false, false, false, false, false, false]
            )
        );
        assert_eq!(
            toolbar_size_toggles(true, 11),
            (
                false,
                true,
                [false, false, false, false, false, false, true]
            )
        );
        assert_eq!(toolbar_size_toggles(true, 3).2, [false; 7]);

        // Click dispatch.
        assert_eq!(toolbar_standard_action("wxID_PASTE"), Some("PASTE"));
        assert_eq!(toolbar_standard_action("wxID_SAVEAS"), Some("SAVE_AS"));
        assert_eq!(toolbar_standard_action("TOOLBAR_HOOKS"), None);
        assert_eq!(
            toolbar_brush_click("PALETTE_TERRAIN_NOPVP_TOOL", true),
            Some("rook_brush")
        );
        assert_eq!(
            toolbar_brush_click("PALETTE_TERRAIN_NOPVP_TOOL", false),
            None
        );
        assert_eq!(toolbar_brush_click("wxID_NEW", true), None);
        assert_eq!(
            toolbar_sizes_click("TOOLBAR_SIZES_CIRCULAR", true),
            Some(ToolbarSizesClick::Shape(true))
        );
        assert_eq!(
            toolbar_sizes_click("TOOLBAR_SIZES_7", true),
            Some(ToolbarSizesClick::Size(11))
        );
        assert_eq!(toolbar_sizes_click("TOOLBAR_SIZES_7", false), None);
        assert_eq!(toolbar_sizes_click("TOOLBAR_HOOKS", true), None);
    }
    #[test]
    fn tzif_offsets_follow_transitions() {
        // Synthetic v2 zone: standard +1h, DST +2h from
        // 2026-03-29T01:00Z to 2026-10-25T01:00Z, then back.
        fn header(version: u8, timecnt: u32) -> Vec<u8> {
            let mut out = b"TZif".to_vec();
            out.push(version);
            out.extend_from_slice(&[0; 15]);
            for count in [0, 0, 0, timecnt, 2, 8] {
                out.extend_from_slice(&count.to_be_bytes());
            }
            out
        }
        fn ttinfo(out: &mut Vec<u8>) {
            for (offset, dst) in [(3600i32, 0u8), (7200, 1)] {
                out.extend_from_slice(&offset.to_be_bytes());
                out.push(dst);
                out.push(0);
            }
            out.extend_from_slice(b"CET\0CEST");
        }
        let spring = 1_774_746_000i64; // 2026-03-29 01:00 UTC
        let autumn = 1_792_890_000i64; // 2026-10-25 01:00 UTC
        let mut data = header(b'2', 0);
        ttinfo(&mut data);
        data.extend_from_slice(&header(b'2', 2));
        for t in [spring, autumn] {
            data.extend_from_slice(&t.to_be_bytes());
        }
        data.extend_from_slice(&[1, 0]);
        ttinfo(&mut data);
        data.extend_from_slice(b"\nCET-1CEST,M3.5.0,M10.5.0/3\n");

        assert_eq!(tzif_utc_offset_seconds(&data, spring - 1), Some(3600));
        assert_eq!(tzif_utc_offset_seconds(&data, spring), Some(7200));
        assert_eq!(tzif_utc_offset_seconds(&data, autumn - 1), Some(7200));
        assert_eq!(tzif_utc_offset_seconds(&data, autumn), Some(3600));
        // Not a TZif file, and a truncated one.
        assert_eq!(tzif_utc_offset_seconds(b"nope", spring), None);
        assert_eq!(tzif_utc_offset_seconds(&data[..60], spring), None);

        // POSIX TZ standard offsets flip sign; zone names are
        // not offsets.
        assert_eq!(posix_tz_std_offset_seconds("EST5"), Some(-5 * 3600));
        assert_eq!(posix_tz_std_offset_seconds("CET-1"), Some(3600));
        assert_eq!(
            posix_tz_std_offset_seconds("CST6CDT,M3.2.0,M11.1.0"),
            Some(-6 * 3600)
        );
        assert_eq!(posix_tz_std_offset_seconds("<+0545>-5:45"), Some(20_700));
        assert_eq!(posix_tz_std_offset_seconds("Europe/Warsaw"), None);
        assert_eq!(posix_tz_std_offset_seconds("UTC0"), Some(0));

        // Past the last transition the footer rule governs:
        // summer 2027 is DST again, winter standard, even
        // though the transition table ends in autumn 2026.
        assert_eq!(tzif_utc_offset_seconds(&data, 1_815_652_800), Some(7200));
        assert_eq!(tzif_utc_offset_seconds(&data, 1_800_014_400), Some(3600));
    }

    #[test]
    fn posix_tz_dst_rules_evaluate_like_localtime() {
        // Epochs and offsets cross-checked against the system
        // `localtime` (glibc) for the same TZ strings.
        let at = |tz: &str, unix: i64| posix_tz_utc_offset_seconds(tz, unix);
        // No DST name: the standard offset all year.
        assert_eq!(at("EST5", 1_784_116_800), Some(-5 * 3600));
        assert_eq!(at("<+0545>-5:45", 1_784_116_800), Some(20_700));
        // Explicit rule, DST offset defaulting an hour ahead:
        // 2026-03-29 02:00 CET (= 01:00 UTC) to 2026-10-25
        // 03:00 CEST (= 01:00 UTC).
        let cet = "CET-1CEST,M3.5.0,M10.5.0/3";
        assert_eq!(at(cet, 1_774_745_999), Some(3600));
        assert_eq!(at(cet, 1_774_746_000), Some(7200));
        assert_eq!(at(cet, 1_792_889_999), Some(7200));
        assert_eq!(at(cet, 1_792_890_000), Some(3600));
        // A DST name with no rule takes the default United
        // States rule: second Sunday of March 02:00 standard
        // to first Sunday of November 02:00 DST.
        assert_eq!(at("CST6CDT", 1_772_956_799), Some(-6 * 3600));
        assert_eq!(at("CST6CDT", 1_772_956_800), Some(-5 * 3600));
        assert_eq!(at("CST6CDT", 1_793_516_399), Some(-5 * 3600));
        assert_eq!(at("CST6CDT", 1_793_516_400), Some(-6 * 3600));
        // Southern hemisphere: the season spans the year
        // boundary, so January is DST and July standard.
        let nz = "NZST-12NZDT,M9.5.0,M4.1.0/3";
        assert_eq!(at(nz, 1_768_478_400), Some(13 * 3600));
        assert_eq!(at(nz, 1_784_116_800), Some(12 * 3600));
        // Jn never counts 29 February (J60 is 1 March even in
        // leap 2028); the zero-based day count does (day 59 is
        // 29 February).
        assert_eq!(at("EST5EDT,J60,J300", 1_835_506_799), Some(-5 * 3600));
        assert_eq!(at("EST5EDT,J60,J300", 1_835_506_800), Some(-4 * 3600));
        assert_eq!(at("EST5EDT,59,300", 1_835_420_399), Some(-5 * 3600));
        assert_eq!(at("EST5EDT,59,300", 1_835_420_400), Some(-4 * 3600));
        // Transition times past midnight and before it:
        // /24 fires at the end of the rule day, /-1 an hour
        // before it starts (2026-03-08 04:00 UTC here).
        assert_eq!(
            at("EST5EDT,M3.2.0/24,M11.1.0/0", 1_773_032_399),
            Some(-5 * 3600)
        );
        assert_eq!(
            at("EST5EDT,M3.2.0/24,M11.1.0/0", 1_773_032_400),
            Some(-4 * 3600)
        );
        assert_eq!(
            at("EST5EDT,M3.2.0/-1,M11.1.0", 1_772_942_399),
            Some(-5 * 3600)
        );
        assert_eq!(
            at("EST5EDT,M3.2.0/-1,M11.1.0", 1_772_942_400),
            Some(-4 * 3600)
        );
        // Footer suffixes: `u` measures the time in UTC, `s`
        // in standard time (the end rule then fires an hour
        // later than the wall-clock reading).
        assert_eq!(
            at("CET-1CEST,M3.5.0/1u,M10.5.0/1u", 1_774_745_999),
            Some(3600)
        );
        assert_eq!(
            at("CET-1CEST,M3.5.0/1u,M10.5.0/1u", 1_774_746_000),
            Some(7200)
        );
        assert_eq!(
            at("CET-1CEST,M3.5.0/2s,M10.5.0/3s", 1_792_893_599),
            Some(7200)
        );
        assert_eq!(
            at("CET-1CEST,M3.5.0/2s,M10.5.0/3s", 1_792_893_600),
            Some(3600)
        );
        // Identical start and end rules keep DST all year.
        assert_eq!(at("EST5EDT,M3.2.0,M3.2.0", 1_768_478_400), Some(-4 * 3600));
        // Zone names and malformed strings are not POSIX TZ.
        assert_eq!(at("Europe/Warsaw", 1_784_116_800), None);
        assert_eq!(at("EST", 1_784_116_800), None);
        assert_eq!(at("EST5EDT,M13.2.0,M11.1.0", 1_784_116_800), None);
        assert_eq!(at("EST5EDT,M3.2.0", 1_784_116_800), None);
        assert_eq!(at("EST5EDT,M3.2.0,M11.1.0,junk", 1_784_116_800), None);
    }
}
