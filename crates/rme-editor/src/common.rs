//! Port of the original's small shared headers and helpers:
//! `gui_ids.h`, `const.h`, `definitions.h`, `enums.h`, `common.h/.cpp`
//! and `mt_rand.h/.cpp`.
//!
//! Quirks kept on purpose:
//! - `gui_ids.h` reuses the include guard `RME_COMMON_H_` (also used by
//!   nothing else, so it never actually suppressed `common.h`, whose
//!   guard is `RME_COMMONS_H_`); the id space itself is reproduced
//!   exactly, based on wxWidgets' `wxID_HIGHEST` = 5999.
//! - `rme::PI` is the truncated 3.14159265, not `f64::consts::PI`.
//! - `definitions.h` claims `OTGZ_SUPPORT 0` even though the OTGZ code
//!   paths exist; the wildcards for both variants are kept verbatim.
//! - `mt_rand` is the old (pre-2002 init) Mersenne Twister: seeding
//!   differs from `std::mt19937`, seed 0 silently becomes 4357, and an
//!   unseeded generator runs on a zeroed state. `common::random`
//!   scales one 32-bit draw by division instead of rejection sampling,
//!   returns `low` unchanged when `low > high` (unlike
//!   `uniform_random`, which swaps), and never draws at all when
//!   `low == high`.
//! - String helpers mirror the C library calls: `s2i`/`s2f` are
//!   glibc `atoi`/`atof` (C `isspace` incl. vertical tab, sign, stop
//!   at the first invalid character, 0 when nothing parses; `atoi`
//!   saturates to `long` then truncates to `int`, `atof` is full
//!   `strtod` incl. inf/nan/hex-float spellings), `ws2i`/`ws2f` are
//!   `wxString::ToLong`/`ToDouble` (leading whitespace parses,
//!   trailing junk and `long` overflow fail to 0, a fitting `long`
//!   truncates to `int`), `f2s` is the default `std::stringstream`
//!   formatting (6 significant digits), and the case conversions are
//!   byte-wise ASCII like `tolower`/`toupper` in the "C" locale.
//!   `trim_right`/`trim_left` erase through
//!   `find_last_not_of`/`find_first_not_of`, so an all-trimmed string
//!   becomes empty (the `npos + 1 == 0` wrap in the original); they
//!   match on chars, where the original matched on bytes of `t`
//!   (identical for ASCII, the only use in the original).
//! - Residuals: `replaceString` with an empty sought string loops
//!   forever in the original and is a no-op here;
//!   `string2wstring`/`wstring2string` have no Rust counterpart
//!   because paths and text are UTF-8 `String`s throughout (the
//!   original only used them for Windows `_wfopen`).
//! - `posToClipboard`'s two-position overload has no `default:` case:
//!   an unknown format still "succeeds" and puts an empty string on
//!   the clipboard, where the one-position overload fails. The
//!   formatting half is ported here; the clipboard itself stays with
//!   the GUI (parsing lives in [`crate::controls::parse_clipboard_position`]).

/// wxWidgets `wxID_HIGHEST`, the base of `EditorActionID`.
pub const WX_ID_HIGHEST: i32 = 5999;

// ---- gui_ids.h -------------------------------------------------------

/// Anonymous selection-floor enum (`SELECT_*_FLOOR(S)`).
pub const SELECT_CURRENT_FLOOR: i32 = 0;
pub const SELECT_ALL_FLOORS: i32 = 1;
pub const SELECT_VISIBLE_FLOORS: i32 = 2;

/// `BrushShape` (`gui_ids.h`); values match
/// [`crate::doodad::BrushShape`] discriminants.
pub const BRUSHSHAPE_CIRCLE: i32 = 0;
pub const BRUSHSHAPE_SQUARE: i32 = 1;

/// `EditorMode`.
pub const SELECTION_MODE: i32 = 0;
pub const DRAWING_MODE: i32 = 1;

pub const MAIN_FRAME_MENU: i32 = WX_ID_HIGHEST + 1;
pub const MAP_WINDOW_HSCROLL: i32 = MAIN_FRAME_MENU + 1000;
pub const MAP_WINDOW_VSCROLL: i32 = MAP_WINDOW_HSCROLL + 1;
pub const MAP_WINDOW_GEM: i32 = MAP_WINDOW_VSCROLL + 1;
pub const MAP_POPUP_MENU_CUT: i32 = MAP_WINDOW_GEM + 1;
pub const MAP_POPUP_MENU_COPY: i32 = MAP_POPUP_MENU_CUT + 1;
pub const MAP_POPUP_MENU_COPY_POSITION: i32 = MAP_POPUP_MENU_COPY + 1;
pub const MAP_POPUP_MENU_PASTE: i32 = MAP_POPUP_MENU_COPY_POSITION + 1;
pub const MAP_POPUP_MENU_DELETE: i32 = MAP_POPUP_MENU_PASTE + 1;
pub const MAP_POPUP_MENU_COPY_ITEM_ID: i32 = MAP_POPUP_MENU_DELETE + 1;
pub const MAP_POPUP_MENU_COPY_NAME: i32 = MAP_POPUP_MENU_COPY_ITEM_ID + 1;
pub const MAP_POPUP_MENU_BROWSE_TILE: i32 = MAP_POPUP_MENU_COPY_NAME + 1;
pub const MAP_POPUP_MENU_SWITCH_DOOR: i32 = MAP_POPUP_MENU_BROWSE_TILE + 1;
pub const MAP_POPUP_MENU_ROTATE: i32 = MAP_POPUP_MENU_SWITCH_DOOR + 1;
pub const MAP_POPUP_MENU_GOTO: i32 = MAP_POPUP_MENU_ROTATE + 1;
pub const MAP_POPUP_MENU_COPY_DESTINATION: i32 = MAP_POPUP_MENU_GOTO + 1;
pub const MAP_POPUP_MENU_SELECT_RAW_BRUSH: i32 = MAP_POPUP_MENU_COPY_DESTINATION + 1;
pub const MAP_POPUP_MENU_SELECT_MONSTER_BRUSH: i32 = MAP_POPUP_MENU_SELECT_RAW_BRUSH + 1;
pub const MAP_POPUP_MENU_SELECT_SPAWN_BRUSH: i32 = MAP_POPUP_MENU_SELECT_MONSTER_BRUSH + 1;
pub const MAP_POPUP_MENU_SELECT_NPC_BRUSH: i32 = MAP_POPUP_MENU_SELECT_SPAWN_BRUSH + 1;
pub const MAP_POPUP_MENU_SELECT_SPAWN_NPC_BRUSH: i32 = MAP_POPUP_MENU_SELECT_NPC_BRUSH + 1;
pub const MAP_POPUP_MENU_SELECT_GROUND_BRUSH: i32 = MAP_POPUP_MENU_SELECT_SPAWN_NPC_BRUSH + 1;
pub const MAP_POPUP_MENU_SELECT_DOODAD_BRUSH: i32 = MAP_POPUP_MENU_SELECT_GROUND_BRUSH + 1;
pub const MAP_POPUP_MENU_SELECT_DOOR_BRUSH: i32 = MAP_POPUP_MENU_SELECT_DOODAD_BRUSH + 1;
pub const MAP_POPUP_MENU_SELECT_WALL_BRUSH: i32 = MAP_POPUP_MENU_SELECT_DOOR_BRUSH + 1;
pub const MAP_POPUP_MENU_REPLACE_BUILDING_WALLS: i32 = MAP_POPUP_MENU_SELECT_WALL_BRUSH + 1;
pub const MAP_POPUP_MENU_SELECT_TABLE_BRUSH: i32 = MAP_POPUP_MENU_REPLACE_BUILDING_WALLS + 1;
pub const MAP_POPUP_MENU_SELECT_CARPET_BRUSH: i32 = MAP_POPUP_MENU_SELECT_TABLE_BRUSH + 1;
pub const MAP_POPUP_MENU_SELECT_HOUSE_BRUSH: i32 = MAP_POPUP_MENU_SELECT_CARPET_BRUSH + 1;
pub const MAP_POPUP_MENU_PROPERTIES: i32 = MAP_POPUP_MENU_SELECT_HOUSE_BRUSH + 1;
pub const MAP_POPUP_MENU_MOVE_TO_TILESET: i32 = MAP_POPUP_MENU_PROPERTIES + 1;
pub const CONTAINER_POPUP_MENU_ADD: i32 = MAP_POPUP_MENU_MOVE_TO_TILESET + 1;
pub const CONTAINER_POPUP_MENU_EDIT: i32 = CONTAINER_POPUP_MENU_ADD + 1;
pub const CONTAINER_POPUP_MENU_REMOVE: i32 = CONTAINER_POPUP_MENU_EDIT + 1;
pub const EDIT_TOWNS_LISTBOX: i32 = CONTAINER_POPUP_MENU_REMOVE + 1;
pub const EDIT_TOWNS_ADD: i32 = EDIT_TOWNS_LISTBOX + 1;
pub const EDIT_TOWNS_REMOVE: i32 = EDIT_TOWNS_ADD + 1;
pub const EDIT_TOWNS_SELECT_TEMPLE: i32 = EDIT_TOWNS_REMOVE + 1;
pub const JUMP_DIALOG_TEXT: i32 = EDIT_TOWNS_SELECT_TEMPLE + 1;
pub const JUMP_DIALOG_LIST: i32 = JUMP_DIALOG_TEXT + 1;
pub const REPLACE_DIALOG_FIND_TEXT: i32 = JUMP_DIALOG_LIST + 1;
pub const REPLACE_DIALOG_FIND_LIST: i32 = REPLACE_DIALOG_FIND_TEXT + 1;
pub const REPLACE_DIALOG_WITH_TEXT: i32 = REPLACE_DIALOG_FIND_LIST + 1;
pub const REPLACE_DIALOG_WITH_LIST: i32 = REPLACE_DIALOG_WITH_TEXT + 1;
pub const MAP_STATISTICS_EXPORT_XML: i32 = REPLACE_DIALOG_WITH_LIST + 1;
pub const SCRIPT_MANAGER_LIST: i32 = MAP_STATISTICS_EXPORT_XML + 1;
pub const SCRIPT_MANAGER_RELOAD: i32 = SCRIPT_MANAGER_LIST + 1;
pub const SCRIPT_MANAGER_OPEN_FOLDER: i32 = SCRIPT_MANAGER_RELOAD + 1;
pub const SCRIPT_MANAGER_CLEAR_CONSOLE: i32 = SCRIPT_MANAGER_OPEN_FOLDER + 1;
pub const SCRIPT_MANAGER_RUN_SCRIPT: i32 = SCRIPT_MANAGER_CLEAR_CONSOLE + 1;
pub const MAP_WINDOW_FILE_BUTTON: i32 = SCRIPT_MANAGER_RUN_SCRIPT + 1;
pub const TILESET_FILE_BUTTON: i32 = MAP_WINDOW_FILE_BUTTON + 1;
pub const PALETTE_ITEM_CHOICEBOOK: i32 = TILESET_FILE_BUTTON + 1;
pub const PALETTE_CHOICEBOOK: i32 = PALETTE_ITEM_CHOICEBOOK + 1;
pub const PALETTE_HOUSE_TOWN_CHOICE: i32 = PALETTE_CHOICEBOOK + 1;
pub const PALETTE_HOUSE_LISTBOX: i32 = PALETTE_HOUSE_TOWN_CHOICE + 1;
pub const PALETTE_HOUSE_ADD_HOUSE: i32 = PALETTE_HOUSE_LISTBOX + 1;
pub const PALETTE_HOUSE_EDIT_HOUSE: i32 = PALETTE_HOUSE_ADD_HOUSE + 1;
pub const PALETTE_HOUSE_REMOVE_HOUSE: i32 = PALETTE_HOUSE_EDIT_HOUSE + 1;
pub const PALETTE_HOUSE_BRUSH_BUTTON: i32 = PALETTE_HOUSE_REMOVE_HOUSE + 1;
pub const PALETTE_HOUSE_SELECT_EXIT_BUTTON: i32 = PALETTE_HOUSE_BRUSH_BUTTON + 1;
pub const PALETTE_WAYPOINT_LISTBOX: i32 = PALETTE_HOUSE_SELECT_EXIT_BUTTON + 1;
pub const PALETTE_WAYPOINT_ADD_WAYPOINT: i32 = PALETTE_WAYPOINT_LISTBOX + 1;
pub const PALETTE_WAYPOINT_REMOVE_WAYPOINT: i32 = PALETTE_WAYPOINT_ADD_WAYPOINT + 1;
pub const PALETTE_ZONES_LISTBOX: i32 = PALETTE_WAYPOINT_REMOVE_WAYPOINT + 1;
pub const PALETTE_ZONES_ADD_ZONE: i32 = PALETTE_ZONES_LISTBOX + 1;
pub const PALETTE_ZONES_REMOVE_ZONE: i32 = PALETTE_ZONES_ADD_ZONE + 1;
pub const PALETTE_ZONES_IMPORT_ZONE: i32 = PALETTE_ZONES_REMOVE_ZONE + 1;
pub const PALETTE_ZONES_EXPORT_ZONE: i32 = PALETTE_ZONES_IMPORT_ZONE + 1;
pub const PALETTE_DOODAD_USE_THICKNESS: i32 = PALETTE_ZONES_EXPORT_ZONE + 1;
pub const PALETTE_DOODAD_SLIDER: i32 = PALETTE_DOODAD_USE_THICKNESS + 1;
pub const PALETTE_BRUSHSHAPE_SQUARE: i32 = PALETTE_DOODAD_SLIDER + 1;
pub const PALETTE_BRUSHSHAPE_CIRCLE: i32 = PALETTE_BRUSHSHAPE_SQUARE + 1;
pub const PALETTE_TERRAIN_OPTIONAL_BORDER_TOOL: i32 = PALETTE_BRUSHSHAPE_CIRCLE + 1;
pub const PALETTE_TERRAIN_ERASER: i32 = PALETTE_TERRAIN_OPTIONAL_BORDER_TOOL + 1;
pub const PALETTE_TERRAIN_PZ_TOOL: i32 = PALETTE_TERRAIN_ERASER + 1;
pub const PALETTE_TERRAIN_NOPVP_TOOL: i32 = PALETTE_TERRAIN_PZ_TOOL + 1;
pub const PALETTE_TERRAIN_NOLOGOUT_TOOL: i32 = PALETTE_TERRAIN_NOPVP_TOOL + 1;
pub const PALETTE_TERRAIN_PVPZONE_TOOL: i32 = PALETTE_TERRAIN_NOLOGOUT_TOOL + 1;
pub const PALETTE_TERRAIN_ZONE_TOOL: i32 = PALETTE_TERRAIN_PVPZONE_TOOL + 1;
pub const PALETTE_MONSTER_TILESET_CHOICE: i32 = PALETTE_TERRAIN_ZONE_TOOL + 1;
pub const PALETTE_MONSTER_LISTBOX: i32 = PALETTE_MONSTER_TILESET_CHOICE + 1;
pub const PALETTE_MONSTER_SEARCH: i32 = PALETTE_MONSTER_LISTBOX + 1;
pub const PALETTE_MONSTER_BRUSH_BUTTON: i32 = PALETTE_MONSTER_SEARCH + 1;
pub const PALETTE_SPAWN_MONSTER_BRUSH_BUTTON: i32 = PALETTE_MONSTER_BRUSH_BUTTON + 1;
pub const PALETTE_MONSTER_SPAWN_TIME: i32 = PALETTE_SPAWN_MONSTER_BRUSH_BUTTON + 1;
pub const PALETTE_MONSTER_SPAWN_SIZE: i32 = PALETTE_MONSTER_SPAWN_TIME + 1;
pub const PALETTE_MONSTER_SPAWN_DENSITY: i32 = PALETTE_MONSTER_SPAWN_SIZE + 1;
pub const PALETTE_MONSTER_DEFAULT_WEIGHT: i32 = PALETTE_MONSTER_SPAWN_DENSITY + 1;
pub const PALETTE_MONSTER_TICKED_LISTBOX: i32 = PALETTE_MONSTER_DEFAULT_WEIGHT + 1;
pub const PALETTE_MONSTER_UNTICK_ALL: i32 = PALETTE_MONSTER_TICKED_LISTBOX + 1;
pub const PALETTE_NPC_TILESET_CHOICE: i32 = PALETTE_MONSTER_UNTICK_ALL + 1;
pub const PALETTE_NPC_LISTBOX: i32 = PALETTE_NPC_TILESET_CHOICE + 1;
pub const PALETTE_NPC_BRUSH_BUTTON: i32 = PALETTE_NPC_LISTBOX + 1;
pub const PALETTE_SPAWN_NPC_BRUSH_BUTTON: i32 = PALETTE_NPC_BRUSH_BUTTON + 1;
pub const PALETTE_SPAWN_NPC_TIME: i32 = PALETTE_SPAWN_NPC_BRUSH_BUTTON + 1;
pub const PALETTE_SPAWN_NPC_SIZE: i32 = PALETTE_SPAWN_NPC_TIME + 1;
pub const PALETTE_TERRAIN_NORMAL_DOOR: i32 = PALETTE_SPAWN_NPC_SIZE + 1;
pub const PALETTE_TERRAIN_LOCKED_DOOR: i32 = PALETTE_TERRAIN_NORMAL_DOOR + 1;
pub const PALETTE_TERRAIN_MAGIC_DOOR: i32 = PALETTE_TERRAIN_LOCKED_DOOR + 1;
pub const PALETTE_TERRAIN_QUEST_DOOR: i32 = PALETTE_TERRAIN_MAGIC_DOOR + 1;
pub const PALETTE_TERRAIN_HATCH_DOOR: i32 = PALETTE_TERRAIN_QUEST_DOOR + 1;
pub const PALETTE_TERRAIN_WINDOW_DOOR: i32 = PALETTE_TERRAIN_HATCH_DOOR + 1;
pub const PALETTE_TERRAIN_BRUSHSIZE_0: i32 = PALETTE_TERRAIN_WINDOW_DOOR + 1;
pub const PALETTE_TERRAIN_BRUSHSIZE_1: i32 = PALETTE_TERRAIN_BRUSHSIZE_0 + 1;
pub const PALETTE_TERRAIN_BRUSHSIZE_2: i32 = PALETTE_TERRAIN_BRUSHSIZE_1 + 1;
pub const PALETTE_TERRAIN_BRUSHSIZE_4: i32 = PALETTE_TERRAIN_BRUSHSIZE_2 + 1;
pub const PALETTE_TERRAIN_BRUSHSIZE_6: i32 = PALETTE_TERRAIN_BRUSHSIZE_4 + 1;
pub const PALETTE_TERRAIN_BRUSHSIZE_8: i32 = PALETTE_TERRAIN_BRUSHSIZE_6 + 1;
pub const PALETTE_TERRAIN_BRUSHSIZE_11: i32 = PALETTE_TERRAIN_BRUSHSIZE_8 + 1;
pub const MAP_PROPERTIES_VERSION: i32 = PALETTE_TERRAIN_BRUSHSIZE_11 + 1;
pub const ITEM_PROPERTIES_GENERAL_TAB: i32 = MAP_PROPERTIES_VERSION + 1;
pub const ITEM_PROPERTIES_CONTAINER_TAB: i32 = ITEM_PROPERTIES_GENERAL_TAB + 1;
pub const ITEM_PROPERTIES_ADVANCED_TAB: i32 = ITEM_PROPERTIES_CONTAINER_TAB + 1;
pub const ITEM_PROPERTIES_ADD_ATTRIBUTE: i32 = ITEM_PROPERTIES_ADVANCED_TAB + 1;
pub const ITEM_PROPERTIES_REMOVE_ATTRIBUTE: i32 = ITEM_PROPERTIES_ADD_ATTRIBUTE + 1;
pub const LIVE_CHAT_TEXTBOX: i32 = ITEM_PROPERTIES_REMOVE_ATTRIBUTE + 1;
pub const ABOUT_RUN_TETRIS: i32 = LIVE_CHAT_TEXTBOX + 1;
pub const ABOUT_RUN_SNAKE: i32 = ABOUT_RUN_TETRIS + 1;
pub const ABOUT_VIEW_LICENSE: i32 = ABOUT_RUN_SNAKE + 1;
pub const PANE_MAIN: i32 = ABOUT_VIEW_LICENSE + 1;
pub const PANE_PROPERTIES: i32 = PANE_MAIN + 1;
pub const PANE_ADVANCED_GRAPHICS: i32 = PANE_PROPERTIES + 1;
pub const PALETTE_DELAYED_REFRESH_TIMER: i32 = PANE_ADVANCED_GRAPHICS + 1;
pub const PALETTE_LAYOUT_FIX_TIMER: i32 = PALETTE_DELAYED_REFRESH_TIMER + 1;
pub const TOOLBAR_POSITION_GO: i32 = PALETTE_LAYOUT_FIX_TIMER + 1;
pub const TOOLBAR_SIZES_CIRCULAR: i32 = TOOLBAR_POSITION_GO + 1;
pub const TOOLBAR_SIZES_RECTANGULAR: i32 = TOOLBAR_SIZES_CIRCULAR + 1;
pub const TOOLBAR_SIZES_1: i32 = TOOLBAR_SIZES_RECTANGULAR + 1;
pub const TOOLBAR_SIZES_2: i32 = TOOLBAR_SIZES_1 + 1;
pub const TOOLBAR_SIZES_3: i32 = TOOLBAR_SIZES_2 + 1;
pub const TOOLBAR_SIZES_4: i32 = TOOLBAR_SIZES_3 + 1;
pub const TOOLBAR_SIZES_5: i32 = TOOLBAR_SIZES_4 + 1;
pub const TOOLBAR_SIZES_6: i32 = TOOLBAR_SIZES_5 + 1;
pub const TOOLBAR_SIZES_7: i32 = TOOLBAR_SIZES_6 + 1;
pub const TOOLBAR_HOOKS: i32 = TOOLBAR_SIZES_7 + 1;
pub const TOOLBAR_PICKUPABLES: i32 = TOOLBAR_HOOKS + 1;
pub const TOOLBAR_MOVEABLES: i32 = TOOLBAR_PICKUPABLES + 1;
pub const TOOLBAR_AVOIDABLES: i32 = TOOLBAR_MOVEABLES + 1;

/// Every `EditorActionID` in declaration order.
pub const EDITOR_ACTION_IDS: &[(&str, i32)] = &[
    ("MAIN_FRAME_MENU", MAIN_FRAME_MENU),
    ("MAP_WINDOW_HSCROLL", MAP_WINDOW_HSCROLL),
    ("MAP_WINDOW_VSCROLL", MAP_WINDOW_VSCROLL),
    ("MAP_WINDOW_GEM", MAP_WINDOW_GEM),
    ("MAP_POPUP_MENU_CUT", MAP_POPUP_MENU_CUT),
    ("MAP_POPUP_MENU_COPY", MAP_POPUP_MENU_COPY),
    ("MAP_POPUP_MENU_COPY_POSITION", MAP_POPUP_MENU_COPY_POSITION),
    ("MAP_POPUP_MENU_PASTE", MAP_POPUP_MENU_PASTE),
    ("MAP_POPUP_MENU_DELETE", MAP_POPUP_MENU_DELETE),
    ("MAP_POPUP_MENU_COPY_ITEM_ID", MAP_POPUP_MENU_COPY_ITEM_ID),
    ("MAP_POPUP_MENU_COPY_NAME", MAP_POPUP_MENU_COPY_NAME),
    ("MAP_POPUP_MENU_BROWSE_TILE", MAP_POPUP_MENU_BROWSE_TILE),
    ("MAP_POPUP_MENU_SWITCH_DOOR", MAP_POPUP_MENU_SWITCH_DOOR),
    ("MAP_POPUP_MENU_ROTATE", MAP_POPUP_MENU_ROTATE),
    ("MAP_POPUP_MENU_GOTO", MAP_POPUP_MENU_GOTO),
    (
        "MAP_POPUP_MENU_COPY_DESTINATION",
        MAP_POPUP_MENU_COPY_DESTINATION,
    ),
    (
        "MAP_POPUP_MENU_SELECT_RAW_BRUSH",
        MAP_POPUP_MENU_SELECT_RAW_BRUSH,
    ),
    (
        "MAP_POPUP_MENU_SELECT_MONSTER_BRUSH",
        MAP_POPUP_MENU_SELECT_MONSTER_BRUSH,
    ),
    (
        "MAP_POPUP_MENU_SELECT_SPAWN_BRUSH",
        MAP_POPUP_MENU_SELECT_SPAWN_BRUSH,
    ),
    (
        "MAP_POPUP_MENU_SELECT_NPC_BRUSH",
        MAP_POPUP_MENU_SELECT_NPC_BRUSH,
    ),
    (
        "MAP_POPUP_MENU_SELECT_SPAWN_NPC_BRUSH",
        MAP_POPUP_MENU_SELECT_SPAWN_NPC_BRUSH,
    ),
    (
        "MAP_POPUP_MENU_SELECT_GROUND_BRUSH",
        MAP_POPUP_MENU_SELECT_GROUND_BRUSH,
    ),
    (
        "MAP_POPUP_MENU_SELECT_DOODAD_BRUSH",
        MAP_POPUP_MENU_SELECT_DOODAD_BRUSH,
    ),
    (
        "MAP_POPUP_MENU_SELECT_DOOR_BRUSH",
        MAP_POPUP_MENU_SELECT_DOOR_BRUSH,
    ),
    (
        "MAP_POPUP_MENU_SELECT_WALL_BRUSH",
        MAP_POPUP_MENU_SELECT_WALL_BRUSH,
    ),
    (
        "MAP_POPUP_MENU_REPLACE_BUILDING_WALLS",
        MAP_POPUP_MENU_REPLACE_BUILDING_WALLS,
    ),
    (
        "MAP_POPUP_MENU_SELECT_TABLE_BRUSH",
        MAP_POPUP_MENU_SELECT_TABLE_BRUSH,
    ),
    (
        "MAP_POPUP_MENU_SELECT_CARPET_BRUSH",
        MAP_POPUP_MENU_SELECT_CARPET_BRUSH,
    ),
    (
        "MAP_POPUP_MENU_SELECT_HOUSE_BRUSH",
        MAP_POPUP_MENU_SELECT_HOUSE_BRUSH,
    ),
    ("MAP_POPUP_MENU_PROPERTIES", MAP_POPUP_MENU_PROPERTIES),
    (
        "MAP_POPUP_MENU_MOVE_TO_TILESET",
        MAP_POPUP_MENU_MOVE_TO_TILESET,
    ),
    ("CONTAINER_POPUP_MENU_ADD", CONTAINER_POPUP_MENU_ADD),
    ("CONTAINER_POPUP_MENU_EDIT", CONTAINER_POPUP_MENU_EDIT),
    ("CONTAINER_POPUP_MENU_REMOVE", CONTAINER_POPUP_MENU_REMOVE),
    ("EDIT_TOWNS_LISTBOX", EDIT_TOWNS_LISTBOX),
    ("EDIT_TOWNS_ADD", EDIT_TOWNS_ADD),
    ("EDIT_TOWNS_REMOVE", EDIT_TOWNS_REMOVE),
    ("EDIT_TOWNS_SELECT_TEMPLE", EDIT_TOWNS_SELECT_TEMPLE),
    ("JUMP_DIALOG_TEXT", JUMP_DIALOG_TEXT),
    ("JUMP_DIALOG_LIST", JUMP_DIALOG_LIST),
    ("REPLACE_DIALOG_FIND_TEXT", REPLACE_DIALOG_FIND_TEXT),
    ("REPLACE_DIALOG_FIND_LIST", REPLACE_DIALOG_FIND_LIST),
    ("REPLACE_DIALOG_WITH_TEXT", REPLACE_DIALOG_WITH_TEXT),
    ("REPLACE_DIALOG_WITH_LIST", REPLACE_DIALOG_WITH_LIST),
    ("MAP_STATISTICS_EXPORT_XML", MAP_STATISTICS_EXPORT_XML),
    ("SCRIPT_MANAGER_LIST", SCRIPT_MANAGER_LIST),
    ("SCRIPT_MANAGER_RELOAD", SCRIPT_MANAGER_RELOAD),
    ("SCRIPT_MANAGER_OPEN_FOLDER", SCRIPT_MANAGER_OPEN_FOLDER),
    ("SCRIPT_MANAGER_CLEAR_CONSOLE", SCRIPT_MANAGER_CLEAR_CONSOLE),
    ("SCRIPT_MANAGER_RUN_SCRIPT", SCRIPT_MANAGER_RUN_SCRIPT),
    ("MAP_WINDOW_FILE_BUTTON", MAP_WINDOW_FILE_BUTTON),
    ("TILESET_FILE_BUTTON", TILESET_FILE_BUTTON),
    ("PALETTE_ITEM_CHOICEBOOK", PALETTE_ITEM_CHOICEBOOK),
    ("PALETTE_CHOICEBOOK", PALETTE_CHOICEBOOK),
    ("PALETTE_HOUSE_TOWN_CHOICE", PALETTE_HOUSE_TOWN_CHOICE),
    ("PALETTE_HOUSE_LISTBOX", PALETTE_HOUSE_LISTBOX),
    ("PALETTE_HOUSE_ADD_HOUSE", PALETTE_HOUSE_ADD_HOUSE),
    ("PALETTE_HOUSE_EDIT_HOUSE", PALETTE_HOUSE_EDIT_HOUSE),
    ("PALETTE_HOUSE_REMOVE_HOUSE", PALETTE_HOUSE_REMOVE_HOUSE),
    ("PALETTE_HOUSE_BRUSH_BUTTON", PALETTE_HOUSE_BRUSH_BUTTON),
    (
        "PALETTE_HOUSE_SELECT_EXIT_BUTTON",
        PALETTE_HOUSE_SELECT_EXIT_BUTTON,
    ),
    ("PALETTE_WAYPOINT_LISTBOX", PALETTE_WAYPOINT_LISTBOX),
    (
        "PALETTE_WAYPOINT_ADD_WAYPOINT",
        PALETTE_WAYPOINT_ADD_WAYPOINT,
    ),
    (
        "PALETTE_WAYPOINT_REMOVE_WAYPOINT",
        PALETTE_WAYPOINT_REMOVE_WAYPOINT,
    ),
    ("PALETTE_ZONES_LISTBOX", PALETTE_ZONES_LISTBOX),
    ("PALETTE_ZONES_ADD_ZONE", PALETTE_ZONES_ADD_ZONE),
    ("PALETTE_ZONES_REMOVE_ZONE", PALETTE_ZONES_REMOVE_ZONE),
    ("PALETTE_ZONES_IMPORT_ZONE", PALETTE_ZONES_IMPORT_ZONE),
    ("PALETTE_ZONES_EXPORT_ZONE", PALETTE_ZONES_EXPORT_ZONE),
    ("PALETTE_DOODAD_USE_THICKNESS", PALETTE_DOODAD_USE_THICKNESS),
    ("PALETTE_DOODAD_SLIDER", PALETTE_DOODAD_SLIDER),
    ("PALETTE_BRUSHSHAPE_SQUARE", PALETTE_BRUSHSHAPE_SQUARE),
    ("PALETTE_BRUSHSHAPE_CIRCLE", PALETTE_BRUSHSHAPE_CIRCLE),
    (
        "PALETTE_TERRAIN_OPTIONAL_BORDER_TOOL",
        PALETTE_TERRAIN_OPTIONAL_BORDER_TOOL,
    ),
    ("PALETTE_TERRAIN_ERASER", PALETTE_TERRAIN_ERASER),
    ("PALETTE_TERRAIN_PZ_TOOL", PALETTE_TERRAIN_PZ_TOOL),
    ("PALETTE_TERRAIN_NOPVP_TOOL", PALETTE_TERRAIN_NOPVP_TOOL),
    (
        "PALETTE_TERRAIN_NOLOGOUT_TOOL",
        PALETTE_TERRAIN_NOLOGOUT_TOOL,
    ),
    ("PALETTE_TERRAIN_PVPZONE_TOOL", PALETTE_TERRAIN_PVPZONE_TOOL),
    ("PALETTE_TERRAIN_ZONE_TOOL", PALETTE_TERRAIN_ZONE_TOOL),
    (
        "PALETTE_MONSTER_TILESET_CHOICE",
        PALETTE_MONSTER_TILESET_CHOICE,
    ),
    ("PALETTE_MONSTER_LISTBOX", PALETTE_MONSTER_LISTBOX),
    ("PALETTE_MONSTER_SEARCH", PALETTE_MONSTER_SEARCH),
    ("PALETTE_MONSTER_BRUSH_BUTTON", PALETTE_MONSTER_BRUSH_BUTTON),
    (
        "PALETTE_SPAWN_MONSTER_BRUSH_BUTTON",
        PALETTE_SPAWN_MONSTER_BRUSH_BUTTON,
    ),
    ("PALETTE_MONSTER_SPAWN_TIME", PALETTE_MONSTER_SPAWN_TIME),
    ("PALETTE_MONSTER_SPAWN_SIZE", PALETTE_MONSTER_SPAWN_SIZE),
    (
        "PALETTE_MONSTER_SPAWN_DENSITY",
        PALETTE_MONSTER_SPAWN_DENSITY,
    ),
    (
        "PALETTE_MONSTER_DEFAULT_WEIGHT",
        PALETTE_MONSTER_DEFAULT_WEIGHT,
    ),
    (
        "PALETTE_MONSTER_TICKED_LISTBOX",
        PALETTE_MONSTER_TICKED_LISTBOX,
    ),
    ("PALETTE_MONSTER_UNTICK_ALL", PALETTE_MONSTER_UNTICK_ALL),
    ("PALETTE_NPC_TILESET_CHOICE", PALETTE_NPC_TILESET_CHOICE),
    ("PALETTE_NPC_LISTBOX", PALETTE_NPC_LISTBOX),
    ("PALETTE_NPC_BRUSH_BUTTON", PALETTE_NPC_BRUSH_BUTTON),
    (
        "PALETTE_SPAWN_NPC_BRUSH_BUTTON",
        PALETTE_SPAWN_NPC_BRUSH_BUTTON,
    ),
    ("PALETTE_SPAWN_NPC_TIME", PALETTE_SPAWN_NPC_TIME),
    ("PALETTE_SPAWN_NPC_SIZE", PALETTE_SPAWN_NPC_SIZE),
    ("PALETTE_TERRAIN_NORMAL_DOOR", PALETTE_TERRAIN_NORMAL_DOOR),
    ("PALETTE_TERRAIN_LOCKED_DOOR", PALETTE_TERRAIN_LOCKED_DOOR),
    ("PALETTE_TERRAIN_MAGIC_DOOR", PALETTE_TERRAIN_MAGIC_DOOR),
    ("PALETTE_TERRAIN_QUEST_DOOR", PALETTE_TERRAIN_QUEST_DOOR),
    ("PALETTE_TERRAIN_HATCH_DOOR", PALETTE_TERRAIN_HATCH_DOOR),
    ("PALETTE_TERRAIN_WINDOW_DOOR", PALETTE_TERRAIN_WINDOW_DOOR),
    ("PALETTE_TERRAIN_BRUSHSIZE_0", PALETTE_TERRAIN_BRUSHSIZE_0),
    ("PALETTE_TERRAIN_BRUSHSIZE_1", PALETTE_TERRAIN_BRUSHSIZE_1),
    ("PALETTE_TERRAIN_BRUSHSIZE_2", PALETTE_TERRAIN_BRUSHSIZE_2),
    ("PALETTE_TERRAIN_BRUSHSIZE_4", PALETTE_TERRAIN_BRUSHSIZE_4),
    ("PALETTE_TERRAIN_BRUSHSIZE_6", PALETTE_TERRAIN_BRUSHSIZE_6),
    ("PALETTE_TERRAIN_BRUSHSIZE_8", PALETTE_TERRAIN_BRUSHSIZE_8),
    ("PALETTE_TERRAIN_BRUSHSIZE_11", PALETTE_TERRAIN_BRUSHSIZE_11),
    ("MAP_PROPERTIES_VERSION", MAP_PROPERTIES_VERSION),
    ("ITEM_PROPERTIES_GENERAL_TAB", ITEM_PROPERTIES_GENERAL_TAB),
    (
        "ITEM_PROPERTIES_CONTAINER_TAB",
        ITEM_PROPERTIES_CONTAINER_TAB,
    ),
    ("ITEM_PROPERTIES_ADVANCED_TAB", ITEM_PROPERTIES_ADVANCED_TAB),
    (
        "ITEM_PROPERTIES_ADD_ATTRIBUTE",
        ITEM_PROPERTIES_ADD_ATTRIBUTE,
    ),
    (
        "ITEM_PROPERTIES_REMOVE_ATTRIBUTE",
        ITEM_PROPERTIES_REMOVE_ATTRIBUTE,
    ),
    ("LIVE_CHAT_TEXTBOX", LIVE_CHAT_TEXTBOX),
    ("ABOUT_RUN_TETRIS", ABOUT_RUN_TETRIS),
    ("ABOUT_RUN_SNAKE", ABOUT_RUN_SNAKE),
    ("ABOUT_VIEW_LICENSE", ABOUT_VIEW_LICENSE),
    ("PANE_MAIN", PANE_MAIN),
    ("PANE_PROPERTIES", PANE_PROPERTIES),
    ("PANE_ADVANCED_GRAPHICS", PANE_ADVANCED_GRAPHICS),
    (
        "PALETTE_DELAYED_REFRESH_TIMER",
        PALETTE_DELAYED_REFRESH_TIMER,
    ),
    ("PALETTE_LAYOUT_FIX_TIMER", PALETTE_LAYOUT_FIX_TIMER),
    ("TOOLBAR_POSITION_GO", TOOLBAR_POSITION_GO),
    ("TOOLBAR_SIZES_CIRCULAR", TOOLBAR_SIZES_CIRCULAR),
    ("TOOLBAR_SIZES_RECTANGULAR", TOOLBAR_SIZES_RECTANGULAR),
    ("TOOLBAR_SIZES_1", TOOLBAR_SIZES_1),
    ("TOOLBAR_SIZES_2", TOOLBAR_SIZES_2),
    ("TOOLBAR_SIZES_3", TOOLBAR_SIZES_3),
    ("TOOLBAR_SIZES_4", TOOLBAR_SIZES_4),
    ("TOOLBAR_SIZES_5", TOOLBAR_SIZES_5),
    ("TOOLBAR_SIZES_6", TOOLBAR_SIZES_6),
    ("TOOLBAR_SIZES_7", TOOLBAR_SIZES_7),
    ("TOOLBAR_HOOKS", TOOLBAR_HOOKS),
    ("TOOLBAR_PICKUPABLES", TOOLBAR_PICKUPABLES),
    ("TOOLBAR_MOVEABLES", TOOLBAR_MOVEABLES),
    ("TOOLBAR_AVOIDABLES", TOOLBAR_AVOIDABLES),
];

/// `ToolBarID`.
pub const TOOLBAR_STANDARD: i32 = 0;
pub const TOOLBAR_BRUSHES: i32 = 1;
pub const TOOLBAR_POSITION: i32 = 2;
pub const TOOLBAR_SIZES: i32 = 3;
pub const TOOLBAR_INDICATORS: i32 = 4;

// ---- const.h (namespace rme) ----------------------------------------

#[allow(clippy::approx_constant)] // the truncated original value
pub const PI: f64 = 3.14159265;
pub const MAP_LAYERS: i32 = 16;
pub const MAP_MIN_WIDTH: i32 = 256;
pub const MAP_MAX_WIDTH: i32 = 65000;
pub const MAP_MIN_HEIGHT: i32 = 256;
pub const MAP_MAX_HEIGHT: i32 = 65000;
pub const MAP_MIN_LAYER: i32 = 0;
pub const MAP_MAX_LAYER: i32 = 15;
/// The sea layer.
pub const MAP_GROUND_LAYER: i32 = 7;
pub const CLIENT_MAP_WIDTH: i32 = 18;
pub const CLIENT_MAP_HEIGHT: i32 = 14;
pub const TILE_SIZE: i32 = 32;
pub const SPRITE_PIXELS: i32 = 32;
pub const SPRITE_PIXELS_SIZE: i32 = SPRITE_PIXELS * SPRITE_PIXELS;
pub const MAX_LIGHT_INTENSITY: i32 = 8;
pub const PIXEL_FORMAT_RGB: i32 = 3;
pub const PIXEL_FORMAT_RGBA: i32 = 4;
pub const MIN_UNIQUE_ID: i32 = 1000;
pub const MAX_UNIQUE_ID: i32 = 65535;
pub const MIN_ACTION_ID: i32 = 100;
pub const MAX_ACTION_ID: i32 = 65535;
pub const POSITION_INDICATOR_DURATION: i32 = 5000;

// ---- definitions.h ---------------------------------------------------

pub const APPLICATION_NAME: &str = "Canary's Map Editor";
pub const VERSION_MAJOR: i32 = 4;
pub const VERSION_MINOR: i32 = 0;
pub const SUBVERSION: i32 = 0;
pub const LIVE_NET_VERSION: i32 = 5;

/// `MAKE_VERSION_ID(major, minor, subversion)`.
pub const fn make_version_id(major: i32, minor: i32, subversion: i32) -> i32 {
    major * 10_000_000 + minor * 100_000 + subversion * 1000
}

pub const VERSION_ID: i32 = make_version_id(VERSION_MAJOR, VERSION_MINOR, SUBVERSION);
/// `__RME_VERSION__` in a release build (no BETA/SNAPSHOT suffix).
pub const VERSION: &str = "4.0.0";
/// `OTGZ_SUPPORT` as defined (0), despite the OTGZ paths existing.
pub const OTGZ_SUPPORT: i32 = 0;
pub const CLIENT_VERSION: i32 = 1100;
pub const ASSETS_NAME: &str = "Tibia";
pub const MAP_LOAD_FILE_WILDCARD_OTGZ: &str = "OpenTibia Binary Map (*.otbm;*.otgz)|*.otbm;*.otgz";
pub const MAP_SAVE_FILE_WILDCARD_OTGZ: &str =
    "OpenTibia Binary Map (*.otbm)|*.otbm|Compressed OpenTibia Binary Map (*.otgz)|*.otgz";
pub const MAP_LOAD_FILE_WILDCARD: &str = "OpenTibia Binary Map (*.otbm)|*.otbm";
pub const MAP_SAVE_FILE_WILDCARD: &str = "OpenTibia Binary Map (*.otbm)|*.otbm";

// ---- enums.h ----------------------------------------------------------

/// `Direction`; the original's `IMPLEMENT_INCREMENT_OP` wraps nothing,
/// it just adds 1, so `West.next()` is the invalid 4 like in C++.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(i32)]
pub enum Direction {
    North = 0,
    East = 1,
    South = 2,
    West = 3,
}

impl Direction {
    pub const FIRST: Direction = Direction::North;
    pub const LAST: Direction = Direction::West;
    pub const ALL: [Direction; 4] = [
        Direction::North,
        Direction::East,
        Direction::South,
        Direction::West,
    ];

    pub fn from_i32(value: i32) -> Option<Direction> {
        Direction::ALL.get(usize::try_from(value).ok()?).copied()
    }

    /// Prefix `operator++`: plain +1, `None` past `West` where C++
    /// would produce an out-of-range enum value.
    pub fn incremented(self) -> Option<Direction> {
        Direction::from_i32(self as i32 + 1)
    }
}

/// `Item_t` (uint16_t).
pub const ITEM_STAIRS: u16 = 469;
pub const ITEM_NOTHING_SPECIAL: u16 = 470;
pub const ITEM_FIRST: u16 = ITEM_STAIRS;
pub const ITEM_LAST: u16 = ITEM_NOTHING_SPECIAL;

// ---- mt_rand.h/.cpp ---------------------------------------------------

const MT_N: usize = 624;
const MT_M: usize = 397;
const MT_UPPER_MASK: u32 = 0x8000_0000;
const MT_LOWER_MASK: u32 = 0x7fff_ffff;

/// The original's global Mersenne Twister state as a value type.
/// `MtRand::default()` is the zeroed, never-seeded state the C++
/// static starts in; the application seeds it with `time(nullptr)`
/// on startup (`application.cpp`), which the GUI mirrors.
#[derive(Clone)]
pub struct MtRand {
    mt: [u32; MT_N],
    mti: usize,
}

impl Default for MtRand {
    fn default() -> Self {
        MtRand {
            mt: [0; MT_N],
            mti: 0,
        }
    }
}

impl MtRand {
    pub fn seeded(seed: u32) -> MtRand {
        let mut rng = MtRand::default();
        rng.seed(seed);
        rng
    }

    /// `mt_seed`/`mt_set`: seed 0 becomes 4357; the old Knuth
    /// multiplier recurrence, not the `std::mt19937` seeding.
    pub fn seed(&mut self, seed: u32) {
        let seed = if seed == 0 { 4357 } else { seed };
        self.mt[0] = seed;
        for i in 1..MT_N {
            self.mt[i] = 1_812_433_253u32
                .wrapping_mul(self.mt[i - 1] ^ (self.mt[i - 1] >> 30))
                .wrapping_add(i as u32);
        }
        self.mti = MT_N;
    }

    /// `mt_randi`.
    pub fn next_u32(&mut self) -> u32 {
        if self.mti >= MT_N {
            for kk in 0..MT_N - MT_M {
                let y = (self.mt[kk] & MT_UPPER_MASK) | (self.mt[kk + 1] & MT_LOWER_MASK);
                self.mt[kk] = self.mt[kk + MT_M] ^ (y >> 1) ^ magic(y);
            }
            for kk in MT_N - MT_M..MT_N - 1 {
                let y = (self.mt[kk] & MT_UPPER_MASK) | (self.mt[kk + 1] & MT_LOWER_MASK);
                self.mt[kk] = self.mt[kk + MT_M - MT_N] ^ (y >> 1) ^ magic(y);
            }
            let y = (self.mt[MT_N - 1] & MT_UPPER_MASK) | (self.mt[0] & MT_LOWER_MASK);
            self.mt[MT_N - 1] = self.mt[MT_M - 1] ^ (y >> 1) ^ magic(y);
            self.mti = 0;
        }
        let mut k = self.mt[self.mti];
        self.mti += 1;
        k ^= k >> 11;
        k ^= (k << 7) & 0x9d2c_5680;
        k ^= (k << 15) & 0xefc6_0000;
        k ^= k >> 18;
        k
    }

    /// `mt_randd`: one draw over 2^32, so the result is in [0, 1).
    pub fn next_f64(&mut self) -> f64 {
        f64::from(self.next_u32()) / 4_294_967_296.0
    }

    /// `random(low, high)` from `common.cpp`: no draw when
    /// `low >= high` (returns `low`), otherwise one draw scaled by
    /// `mt_randi() / 0xFFFFFFFF` and clamped to the range.
    pub fn random_range(&mut self, low: i32, high: i32) -> i32 {
        if low >= high {
            return low;
        }
        let range = i64::from(high) - i64::from(low);
        let dist = f64::from(self.next_u32()) / f64::from(u32::MAX);
        low + (range.min(((1 + range) as f64 * dist) as i64)) as i32
    }

    /// `random(high)` = `random(0, high)`.
    pub fn random_up_to(&mut self, high: i32) -> i32 {
        self.random_range(0, high)
    }
}

/// `getRandomGenerator()` + `uniform_random` from `common.cpp`: a
/// `std::mt19937` (the shared port in `rme_data::mt19937`, bit-exact
/// against libstdc++) behind the wrapper that returns equal bounds
/// without drawing and swaps reversed bounds. The original keeps one
/// process-global generator seeded from `std::random_device`; that is
/// [`uniform_random`] / [`uniform_random_up_to`] below, while this
/// value type is the same generator with an explicit seed for tests
/// and headless callers.
#[derive(Debug, Clone)]
pub struct UniformRandom {
    rng: rme_data::Mt19937,
}

impl UniformRandom {
    pub fn seeded(seed: u32) -> UniformRandom {
        UniformRandom {
            rng: rme_data::Mt19937::new(seed),
        }
    }

    /// `uniform_random(min, max)`.
    pub fn uniform_random(&mut self, min: i32, max: i32) -> i32 {
        self.rng.uniform_random(min, max)
    }

    /// `uniform_random(max)` = `uniform_random(0, max)`.
    pub fn uniform_random_up_to(&mut self, max: i32) -> i32 {
        self.rng.uniform_random_up_to(max)
    }
}

/// The process-global generator, seeded once from the OS entropy
/// source (`std::random_device` in the original; `/dev/urandom`
/// where available, time+pid otherwise).
fn global_uniform_random() -> &'static std::sync::Mutex<UniformRandom> {
    static GENERATOR: std::sync::OnceLock<std::sync::Mutex<UniformRandom>> =
        std::sync::OnceLock::new();
    GENERATOR.get_or_init(|| std::sync::Mutex::new(UniformRandom::seeded(random_device_seed())))
}

fn random_device_seed() -> u32 {
    use std::io::Read;
    let mut bytes = [0u8; 4];
    if let Ok(mut file) = std::fs::File::open("/dev/urandom") {
        if file.read_exact(&mut bytes).is_ok() {
            return u32::from_le_bytes(bytes);
        }
    }
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos() as u64);
    (nanos ^ u64::from(std::process::id()).wrapping_mul(0x9E37_79B9)) as u32
}

/// `uniform_random(min, max)` over the process-global generator.
pub fn uniform_random(min: i32, max: i32) -> i32 {
    global_uniform_random()
        .lock()
        .expect("uniform_random generator poisoned")
        .uniform_random(min, max)
}

/// `uniform_random(max)` over the process-global generator.
pub fn uniform_random_up_to(max: i32) -> i32 {
    uniform_random(0, max)
}

fn magic(y: u32) -> u32 {
    if y & 1 != 0 {
        0x9908_b0df
    } else {
        0
    }
}

// ---- common.h/.cpp ----------------------------------------------------

/// `testFlags`.
pub fn test_flags(flags: usize, test: usize) -> bool {
    flags & test != 0
}

/// `i2s`.
pub fn i2s(i: i32) -> String {
    i.to_string()
}

/// `i2ws`: `wxString << int`, the same decimal text as `i2s`.
pub fn i2ws(i: i32) -> String {
    i2s(i)
}

/// `f2s`/`f2ws`: default `std::stringstream << double` formatting,
/// i.e. `%g` with 6 significant digits (trailing zeros removed,
/// exponent outside [1e-4, 1e6), `inf`/`-inf`/`nan` as in libstdc++).
pub fn f2s(value: f64) -> String {
    if value.is_nan() {
        // libstdc++ prints the sign bit: "-nan" for a negative NaN.
        return if value.is_sign_negative() {
            "-nan"
        } else {
            "nan"
        }
        .to_string();
    }
    if value.is_infinite() {
        return if value > 0.0 { "inf" } else { "-inf" }.to_string();
    }
    if value == 0.0 {
        return if value.is_sign_negative() { "-0" } else { "0" }.to_string();
    }
    // %g chooses fixed vs scientific from the decimal exponent of the
    // value rounded to 6 significant digits.
    let sci = format!("{value:.5e}");
    let exponent: i32 = sci
        .rsplit('e')
        .next()
        .and_then(|e| e.parse().ok())
        .unwrap_or(0);
    if (-4..6).contains(&exponent) {
        let decimals = (5 - exponent).max(0) as usize;
        trim_g_zeros(format!("{value:.decimals$}"))
    } else {
        let (mantissa, _) = sci.split_once('e').unwrap_or((&sci, "0"));
        format!("{}e{:+03}", trim_g_zeros(mantissa.to_string()), exponent)
    }
}

/// `f2ws`: `wxString << double`, stream-style insertion with the
/// same default 6-significant-digit formatting as `f2s` (and
/// unused in the original).
pub fn f2ws(value: f64) -> String {
    f2s(value)
}

fn trim_g_zeros(mut text: String) -> String {
    if text.contains('.') {
        while text.ends_with('0') {
            text.pop();
        }
        if text.ends_with('.') {
            text.pop();
        }
    }
    text
}

/// C `isspace` in the "C" locale (note the vertical tab, which
/// Rust's `is_ascii_whitespace` omits).
fn is_c_space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r')
}

/// `s2i`: glibc `atoi`, i.e. `(int)strtol(s, NULL, 10)` — leading
/// C whitespace and sign, digits until the first invalid byte,
/// saturation to `long` on overflow, then truncation to `int`
/// (so "3000000000" is -1294967296 and a huge positive is -1).
pub fn s2i(s: &str) -> i32 {
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() && is_c_space(bytes[i]) {
        i += 1;
    }
    let mut negative = false;
    if i < bytes.len() && (bytes[i] == b'+' || bytes[i] == b'-') {
        negative = bytes[i] == b'-';
        i += 1;
    }
    let limit: u64 = if negative { 1 << 63 } else { i64::MAX as u64 };
    let mut value: u64 = 0;
    let mut any = false;
    let mut overflow = false;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        any = true;
        let digit = u64::from(bytes[i] - b'0');
        if !overflow {
            match value.checked_mul(10).and_then(|v| v.checked_add(digit)) {
                Some(v) if v <= limit => value = v,
                _ => overflow = true,
            }
        }
        i += 1;
    }
    if !any {
        return 0;
    }
    let long_value: i64 = if overflow {
        if negative {
            i64::MIN
        } else {
            i64::MAX
        }
    } else if negative {
        (value as i64).wrapping_neg()
    } else {
        value as i64
    };
    long_value as i32
}

/// `strtod` prefix parse: returns the value and the byte index one
/// past the consumed token, or `None` when no conversion is
/// performed. Covers the decimal, hexadecimal-float, `inf`/
/// `infinity` and `nan`/`nan(chars)` forms (case-insensitive),
/// with the longest-valid-token rule ("infi" parses as inf,
/// "0x" as 0, "1e" as 1, "0x1p" as 1).
fn strtod_prefix(s: &str) -> Option<(f64, usize)> {
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() && is_c_space(bytes[i]) {
        i += 1;
    }
    let start = i;
    let mut negative = false;
    if i < bytes.len() && (bytes[i] == b'+' || bytes[i] == b'-') {
        negative = bytes[i] == b'-';
        i += 1;
    }
    let rest = &s[i..];
    let lower = rest.to_ascii_lowercase();
    if lower.starts_with("infinity") {
        return Some((signed(f64::INFINITY, negative), i + 8));
    }
    if lower.starts_with("inf") {
        return Some((signed(f64::INFINITY, negative), i + 3));
    }
    if lower.starts_with("nan") {
        let mut end = i + 3;
        // Optional parenthesised n-char-sequence, only consumed
        // when it is properly closed.
        if bytes.get(end) == Some(&b'(') {
            let mut j = end + 1;
            while j < bytes.len() && (bytes[j].is_ascii_alphanumeric() || bytes[j] == b'_') {
                j += 1;
            }
            if bytes.get(j) == Some(&b')') {
                end = j + 1;
            }
        }
        return Some((signed(f64::NAN, negative), end));
    }
    if lower.starts_with("0x") {
        if let Some(parsed) = hex_float_prefix(s, i, negative) {
            return Some(parsed);
        }
        // "0x" with no hex digits parses as plain 0 below.
    }
    // Decimal: digits with optional fraction, or fraction alone.
    let mut j = i;
    let mut digits = false;
    while j < bytes.len() && bytes[j].is_ascii_digit() {
        digits = true;
        j += 1;
    }
    if j < bytes.len() && bytes[j] == b'.' {
        let mut k = j + 1;
        let mut frac_digits = false;
        while k < bytes.len() && bytes[k].is_ascii_digit() {
            frac_digits = true;
            k += 1;
        }
        if digits || frac_digits {
            digits = true;
            j = k;
        }
    }
    if !digits {
        return None;
    }
    if j < bytes.len() && (bytes[j] == b'e' || bytes[j] == b'E') {
        let mut k = j + 1;
        if k < bytes.len() && (bytes[k] == b'+' || bytes[k] == b'-') {
            k += 1;
        }
        let exp_start = k;
        while k < bytes.len() && bytes[k].is_ascii_digit() {
            k += 1;
        }
        if k > exp_start {
            j = k;
        }
    }
    // Rust's parser is correctly rounded like strtod, including
    // overflow to infinity and underflow to subnormal/zero.
    s[start..j].parse::<f64>().ok().map(|v| (v, j))
}

fn signed(value: f64, negative: bool) -> f64 {
    if negative {
        -value
    } else {
        value
    }
}

/// Hexadecimal float at `s[i..]` (which starts with `0x`/`0X`):
/// hex digits with optional fraction and optional binary `p`
/// exponent. `None` when there is no hex digit at all, so the
/// caller falls back to parsing the leading 0.
fn hex_float_prefix(s: &str, i: usize, negative: bool) -> Option<(f64, usize)> {
    let bytes = s.as_bytes();
    let mut j = i + 2;
    let mut nibbles: Vec<u8> = Vec::new();
    while j < bytes.len() && bytes[j].is_ascii_hexdigit() {
        nibbles.push(hex_value(bytes[j]));
        j += 1;
    }
    let mut frac_digits: i64 = 0;
    if j < bytes.len() && bytes[j] == b'.' {
        let mut k = j + 1;
        let mut frac: Vec<u8> = Vec::new();
        while k < bytes.len() && bytes[k].is_ascii_hexdigit() {
            frac.push(hex_value(bytes[k]));
            k += 1;
        }
        if !nibbles.is_empty() || !frac.is_empty() {
            frac_digits = frac.len() as i64;
            nibbles.extend(frac);
            j = k;
        }
    }
    if nibbles.is_empty() {
        return None;
    }
    let mut exponent: i64 = -4 * frac_digits;
    if j < bytes.len() && (bytes[j] == b'p' || bytes[j] == b'P') {
        let mut k = j + 1;
        let mut exp_negative = false;
        if k < bytes.len() && (bytes[k] == b'+' || bytes[k] == b'-') {
            exp_negative = bytes[k] == b'-';
            k += 1;
        }
        let exp_start = k;
        let mut value: i64 = 0;
        while k < bytes.len() && bytes[k].is_ascii_digit() {
            value = value
                .saturating_mul(10)
                .saturating_add(i64::from(bytes[k] - b'0'))
                .min(1_000_000);
            k += 1;
        }
        if k > exp_start {
            exponent += if exp_negative { -value } else { value };
            j = k;
        }
    }
    Some((hex_nibbles_to_f64(&nibbles, exponent, negative), j))
}

fn hex_value(byte: u8) -> u8 {
    match byte {
        b'0'..=b'9' => byte - b'0',
        b'a'..=b'f' => byte - b'a' + 10,
        _ => byte - b'A' + 10,
    }
}

/// Value of `nibbles` (a big-endian hex integer) times
/// 2^`exponent`, rounded to nearest-even like strtod, including
/// subnormal results and overflow to infinity.
fn hex_nibbles_to_f64(nibbles: &[u8], exponent: i64, negative: bool) -> f64 {
    let sign_bit: u64 = if negative { 1 << 63 } else { 0 };
    // Significant bits, most significant first.
    let mut bits: Vec<bool> = Vec::new();
    for &nibble in nibbles {
        for shift in (0..4).rev() {
            let bit = nibble & (1 << shift) != 0;
            if bit || !bits.is_empty() {
                bits.push(bit);
            }
        }
    }
    if bits.is_empty() {
        return f64::from_bits(sign_bit);
    }
    let len = bits.len() as i64;
    // Value is in [2^e, 2^(e+1)).
    let mut e = len - 1 + exponent;
    if e > 1023 {
        return f64::from_bits(sign_bit | (0x7ff << 52));
    }
    // Round the integer mantissa to the target precision: 53 bits
    // for normals, fewer (down to the 2^-1074 quantum) for
    // subnormals. `shift` low bits are dropped with rounding.
    let shift = if e >= -1022 {
        len - 53
    } else {
        -(exponent + 1074)
    };
    let mut mantissa = round_shift(&bits, shift);
    if e >= -1022 {
        if mantissa == 1 << 53 {
            mantissa >>= 1;
            e += 1;
            if e > 1023 {
                return f64::from_bits(sign_bit | (0x7ff << 52));
            }
        }
        let exp_field = ((e + 1023) as u64) << 52;
        f64::from_bits(sign_bit | exp_field | (mantissa - (1 << 52)))
    } else {
        // Subnormal (or the smallest normal when rounding carries
        // mantissa to 2^52, which is exactly its bit pattern).
        f64::from_bits(sign_bit | mantissa)
    }
}

/// `bits` as a binary integer, shifted right by `shift` (left when
/// negative) with round-to-nearest-even on the dropped bits.
fn round_shift(bits: &[bool], shift: i64) -> u64 {
    if shift <= 0 {
        let mut value: u64 = 0;
        for &bit in bits {
            value = (value << 1) | u64::from(bit);
        }
        return value << (-shift) as u32;
    }
    let shift = shift as usize;
    if shift > bits.len() {
        return 0;
    }
    let keep = bits.len() - shift;
    let mut value: u64 = 0;
    for &bit in &bits[..keep] {
        value = (value << 1) | u64::from(bit);
    }
    let guard = bits[keep];
    let sticky = bits[keep + 1..].iter().any(|&bit| bit);
    if guard && (sticky || value & 1 == 1) {
        value += 1;
    }
    value
}

/// `s2f`: `atof`, i.e. `strtod` prefix parsing (see
/// [`strtod_prefix`]); 0 when nothing parses.
pub fn s2f(s: &str) -> f64 {
    strtod_prefix(s).map_or(0.0, |(value, _)| value)
}

/// `ws2i`: `wxString::ToLong` then truncation to `int` — leading
/// C whitespace parses, but trailing junk (including trailing
/// whitespace), a lone sign, or a value outside `long` fails to 0;
/// a value that fits `long` but not `int` truncates. The original
/// reads through `c_str()`, so an embedded NUL ends the string.
pub fn ws2i(s: &str) -> i32 {
    let s = s.split('\0').next().unwrap_or(s);
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() && is_c_space(bytes[i]) {
        i += 1;
    }
    let rest = &s[i..];
    // Rust's i64 parser rejects trailing junk and overflow, and
    // accepts exactly an optional sign plus digits.
    rest.parse::<i64>().map_or(0, |v| v as i32)
}

/// `ws2f`: `wxString::ToDouble` — a `strtod` token (leading
/// whitespace allowed) that must consume the whole string,
/// else 0. Overflow yields infinity, as in the original (no
/// errno check); an embedded NUL ends the string.
pub fn ws2f(s: &str) -> f64 {
    let s = s.split('\0').next().unwrap_or(s);
    match strtod_prefix(s) {
        Some((value, end)) if end == s.len() => value,
        _ => 0.0,
    }
}

/// `replaceString`: replaces all non-overlapping occurrences,
/// continuing after each inserted replacement (so a replacement
/// containing the sought text is not rescanned). An empty sought
/// string loops forever in the original; here it is a no-op.
pub fn replace_string(text: &mut String, sought: &str, replacement: &str) {
    if sought.is_empty() {
        return;
    }
    let mut start = 0;
    while let Some(found) = text[start..].find(sought) {
        let pos = start + found;
        text.replace_range(pos..pos + sought.len(), replacement);
        start = pos + replacement.len();
    }
}

/// `trim_right(source, t)`: erase everything after the last
/// character not in `t`; all-trimmed becomes empty.
pub fn trim_right(source: &mut String, t: &str) {
    match source.rfind(|c: char| !t.contains(c)) {
        Some(pos) => {
            let end = pos + source[pos..].chars().next().map_or(0, char::len_utf8);
            source.truncate(end);
        }
        None => source.clear(),
    }
}

/// `trim_left(source, t)`.
pub fn trim_left(source: &mut String, t: &str) {
    match source.find(|c: char| !t.contains(c)) {
        Some(pos) => {
            source.drain(..pos);
        }
        None => source.clear(),
    }
}

/// `trim`: C `std::isspace` both ends (including vertical tab).
pub fn trim(text: &mut String) {
    let trimmed = text.trim_matches(|c: char| c.is_ascii() && is_c_space(c as u8));
    if trimmed.len() != text.len() {
        *text = trimmed.to_string();
    }
}

/// `to_lower_str`: byte-wise ASCII like `tolower` in the "C" locale.
pub fn to_lower_str(source: &mut str) {
    source.make_ascii_lowercase();
}

/// `to_upper_str`.
pub fn to_upper_str(source: &mut str) {
    source.make_ascii_uppercase();
}

/// `as_lower_str`.
pub fn as_lower_str(other: &str) -> String {
    other.to_ascii_lowercase()
}

/// `as_upper_str`.
pub fn as_upper_str(other: &str) -> String {
    other.to_ascii_uppercase()
}

/// `isFalseString`: exactly "false", "0", "", "no" or "not"
/// (case-sensitive, no trimming).
pub fn is_false_string(s: &str) -> bool {
    matches!(s, "false" | "0" | "" | "no" | "not")
}

/// `isTrueString`.
pub fn is_true_string(s: &str) -> bool {
    !is_false_string(s)
}

/// `b2yn`.
pub fn b2yn(value: bool) -> &'static str {
    if value {
        "Yes"
    } else {
        "No"
    }
}

/// `colorFromEightBit`: the 6x6x6 cube; 0 and >= 216 are black
/// (so cube entry 0 is unreachable, as in the original).
pub fn color_from_eight_bit(color: i32) -> (u8, u8, u8) {
    rme_core::color_from_eight_bit(color)
}

/// Formatting half of `posToClipboard(x, y, z, format)`; `None` for
/// the formats where the original returns false without touching
/// the clipboard.
pub fn format_clipboard_position(x: i32, y: i32, z: i32, format: i32) -> Option<String> {
    Some(match format {
        0 => format!("{{x = {x}, y = {y}, z = {z}}}"),
        1 => format!("{{\"x\":{x}, \"y\":{y}, \"z\":{z}}}"),
        2 => format!("{x}, {y}, {z}"),
        3 => format!("({x}, {y}, {z})"),
        4 => format!("Position({x}, {y}, {z})"),
        _ => return None,
    })
}

/// Formatting half of the two-position `posToClipboard` overload.
/// No `default:` case in the original: unknown formats produce an
/// empty string and still report success, hence no `Option`.
pub fn format_clipboard_positions(
    from: (i32, i32, i32),
    to: (i32, i32, i32),
    format: i32,
) -> String {
    let (fromx, fromy, fromz) = from;
    let (tox, toy, toz) = to;
    match format {
        0 => format!(
            "{{fromx = {fromx}, tox = {tox}, fromy = {fromy}, toy = {toy}, fromz = {fromz}, toz = {toz}}}"
        ),
        1 => format!(
            "{{ x = {fromx}, y = {fromy}, z = {fromz} }}, {{ x = {tox}, y = {toy}, z = {toz} }}"
        ),
        2 => format!("Position({fromx}, {fromy}, {fromz}), Position({tox}, {toy}, {toz})"),
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uniform_random_wrapper_matches_common_cpp() {
        // g++ reference sequence for seed 42 (see rme_data::mt19937).
        let mut rng = UniformRandom::seeded(42);
        let got: Vec<i32> = (0..8).map(|_| rng.uniform_random(0, 3)).collect();
        assert_eq!(got, [1, 3, 3, 0, 2, 3, 2, 2]);
        assert_eq!(rng.uniform_random(7, 7), 7);
        // The equal-bounds call consumed no draw.
        assert_eq!(rng.uniform_random(100, 200), 115);
        // Global generator: bounds respected, equal bounds exact.
        assert_eq!(uniform_random(5, 5), 5);
        for _ in 0..64 {
            assert!((-3..=9).contains(&uniform_random(9, -3)));
            assert!((0..=4).contains(&uniform_random_up_to(4)));
        }
    }

    #[test]
    fn gui_ids_match_wx_based_enum() {
        assert_eq!(MAIN_FRAME_MENU, 6000);
        assert_eq!(MAP_WINDOW_HSCROLL, 7000);
        assert_eq!(MAP_WINDOW_VSCROLL, 7001);
        assert_eq!(EDITOR_ACTION_IDS.len(), 139);
        // Strictly sequential after the +1000 jump, no duplicates.
        for pair in EDITOR_ACTION_IDS.windows(2) {
            let expected = if pair[0].0 == "MAIN_FRAME_MENU" {
                pair[0].1 + 1000
            } else {
                pair[0].1 + 1
            };
            assert_eq!(pair[1].1, expected, "{}", pair[1].0);
        }
        assert_eq!(TOOLBAR_AVOIDABLES, 7137);
        assert_eq!(
            (
                SELECT_CURRENT_FLOOR,
                SELECT_ALL_FLOORS,
                SELECT_VISIBLE_FLOORS
            ),
            (0, 1, 2)
        );
        assert_eq!((TOOLBAR_STANDARD, TOOLBAR_INDICATORS), (0, 4));
    }

    #[test]
    fn constants_and_definitions() {
        assert_eq!(format!("{PI:.8}"), "3.14159265");
        assert_eq!(MAP_LAYERS, MAP_MAX_LAYER - MAP_MIN_LAYER + 1);
        assert_eq!(SPRITE_PIXELS_SIZE, 1024);
        assert_eq!(VERSION_ID, 40_000_000);
        assert_eq!(make_version_id(3, 7, 2), 30_702_000);
        assert_eq!(VERSION, "4.0.0");
        assert_eq!(CLIENT_VERSION, 1100);
        assert_eq!(Direction::North.incremented(), Some(Direction::East));
        assert_eq!(Direction::West.incremented(), None);
        assert_eq!(Direction::from_i32(4), None);
        assert_eq!((ITEM_FIRST, ITEM_LAST), (469, 470));
    }

    #[test]
    #[allow(clippy::excessive_precision)]
    fn mt_rand_matches_compiled_original() {
        // Reference values from compiling the original mt_rand.cpp.
        let cases: [(u32, [u32; 8]); 4] = [
            (
                0,
                [
                    4293858116, 699692587, 1213834231, 4068197670, 994957275, 2082945813,
                    4112332215, 3196767107,
                ],
            ),
            (
                1,
                [
                    1791095845, 4282876139, 3093770124, 4005303368, 491263, 550290313, 1298508491,
                    4290846341,
                ],
            ),
            (
                12345,
                [
                    3992670690, 3823185381, 1358822685, 561383553, 789925284, 170765737, 878579710,
                    3549516158,
                ],
            ),
            (
                u32::MAX,
                [
                    419326371, 479346978, 3918654476, 2416749639, 3388880820, 2260532800,
                    3350089942, 3309765114,
                ],
            ),
        ];
        for (seed, expected) in cases {
            let mut rng = MtRand::seeded(seed);
            let got: Vec<u32> = (0..8).map(|_| rng.next_u32()).collect();
            assert_eq!(got, expected, "seed {seed}");
        }
        // Seed 0 is seed 4357.
        assert_eq!(
            MtRand::seeded(0).next_u32(),
            MtRand::seeded(4357).next_u32()
        );
        let mut rng = MtRand::seeded(42);
        assert_eq!(rng.next_f64(), 0.37454011430963874);
        assert_eq!(rng.next_f64(), 0.79654298420064151);
        assert_eq!(rng.next_f64(), 0.95071431156247854);
        // Long run crosses several 624-word regenerations.
        let mut rng = MtRand::seeded(7);
        let mut last = 0;
        for _ in 0..5000 {
            last = rng.next_u32();
        }
        assert_ne!(last, 0);
    }

    #[test]
    fn random_range_quirks() {
        let mut rng = MtRand::seeded(1);
        // low == high and low > high return low without drawing.
        assert_eq!(rng.random_range(5, 5), 5);
        assert_eq!(rng.random_range(9, 3), 9);
        assert_eq!(rng.next_u32(), 1791095845);
        // First draw for seed 1 is 1791095845 / 0xFFFFFFFF ~= 0.417,
        // so random(1, 100) = 1 + min(99, int(100 * 0.417)) = 42.
        let mut rng = MtRand::seeded(1);
        assert_eq!(rng.random_range(1, 100), 42);
        let mut rng = MtRand::seeded(12345);
        for _ in 0..1000 {
            let value = rng.random_range(-3, 3);
            assert!((-3..=3).contains(&value));
        }
    }

    #[test]
    fn string_helpers_match_c_semantics() {
        assert_eq!(i2s(-42), "-42");
        assert_eq!(f2s(1.5), "1.5");
        assert_eq!(f2s(100000.0), "100000");
        assert_eq!(f2s(1000000.0), "1e+06");
        assert_eq!(f2s(0.0001), "0.0001");
        assert_eq!(f2s(0.00001), "1e-05");
        assert_eq!(f2s(1234567.0), "1.23457e+06");
        assert_eq!(f2s(-0.0), "-0");
        assert_eq!(f2s(f64::INFINITY), "inf");
        assert_eq!(f2s(1.0 / 3.0), "0.333333");
        assert_eq!(f2s(999999.5), "1e+06");
        assert_eq!(f2s(99999.95), "99999.9");
        assert_eq!(f2s(2.5e20), "2.5e+20");
        assert_eq!(s2i("  -12abc"), -12);
        assert_eq!(s2i("abc"), 0);
        assert_eq!(s2i("+7"), 7);
        assert_eq!(s2f(" 2.5x"), 2.5);
        assert_eq!(s2f(".5"), 0.5);
        assert_eq!(s2f("1e3"), 1000.0);
        assert_eq!(s2f("nope"), 0.0);
        assert_eq!(ws2i("12x"), 0);
        assert_eq!(ws2i("-12"), -12);
        assert_eq!(ws2f("1.25"), 1.25);
        assert_eq!(ws2f("1.25x"), 0.0);
        // glibc atoi: vertical tab is whitespace, long saturation
        // then int truncation on overflow.
        assert_eq!(s2i("\u{b}12"), 12);
        assert_eq!(s2i("3000000000"), -1294967296);
        assert_eq!(s2i("99999999999999999999"), -1);
        assert_eq!(s2i("-99999999999999999999"), 0);
        assert_eq!(s2i("-"), 0);
        // strtod spellings through atof.
        assert_eq!(s2f("inf"), f64::INFINITY);
        assert_eq!(s2f("infi"), f64::INFINITY);
        assert_eq!(s2f("-infinityx"), f64::NEG_INFINITY);
        assert!(s2f("nan").is_nan());
        assert!(s2f("-nan(abc)x").is_nan());
        assert_eq!(s2f("0x1.8p1"), 3.0);
        assert_eq!(s2f("0x"), 0.0);
        assert_eq!(s2f("0x1p"), 1.0);
        assert_eq!(s2f("1e"), 1.0);
        assert_eq!(s2f("1e999"), f64::INFINITY);
        assert_eq!(s2f("0x1p-1074"), f64::from_bits(1));
        assert_eq!(s2f("0x1p-1075"), 0.0);
        assert_eq!(s2f("0x1.8p-1074"), f64::from_bits(2));
        assert_eq!(s2f("-0x0"), -0.0);
        // ToLong/ToDouble: leading whitespace ok, trailing not,
        // long overflow fails, int truncation applies.
        assert_eq!(ws2i("  -12"), -12);
        assert_eq!(ws2i("12 "), 0);
        assert_eq!(ws2i("3000000000"), -1294967296);
        assert_eq!(ws2i("99999999999999999999"), 0);
        assert_eq!(ws2i("+"), 0);
        assert_eq!(ws2f(" 1.5"), 1.5);
        assert_eq!(ws2f("1.5 "), 0.0);
        assert_eq!(ws2f("0x1p4"), 16.0);
        assert_eq!(ws2f("inf"), f64::INFINITY);
        assert_eq!(i2ws(-3), "-3");
        assert_eq!(f2ws(1.5), "1.5");

        let mut text = "aaa".to_string();
        replace_string(&mut text, "a", "aa");
        assert_eq!(text, "aaaaaa");
        let mut text = "hello".to_string();
        replace_string(&mut text, "", "x");
        assert_eq!(text, "hello");

        let mut text = "xxhixx".to_string();
        trim_right(&mut text, "x");
        assert_eq!(text, "xxhi");
        trim_left(&mut text, "x");
        assert_eq!(text, "hi");
        let mut text = "xxx".to_string();
        trim_right(&mut text, "x");
        assert_eq!(text, "");
        let mut text = " \t hi \n".to_string();
        trim(&mut text);
        assert_eq!(text, "hi");
        let mut text = "\u{b}hi\u{c}".to_string();
        trim(&mut text);
        assert_eq!(text, "hi");

        assert_eq!(as_lower_str("AbC"), "abc");
        assert_eq!(as_upper_str("AbC"), "ABC");
        for falsey in ["false", "0", "", "no", "not"] {
            assert!(is_false_string(falsey), "{falsey:?}");
        }
        for truthy in ["False", "1", "yes", "true", " no"] {
            assert!(is_true_string(truthy), "{truthy:?}");
        }
        assert_eq!(b2yn(true), "Yes");
        assert_eq!(b2yn(false), "No");
        assert!(test_flags(0b1010, 0b0010));
        assert!(!test_flags(0b1010, 0b0100));
    }

    #[test]
    fn eight_bit_colour_and_clipboard_formats() {
        assert_eq!(color_from_eight_bit(0), (0, 0, 0));
        assert_eq!(color_from_eight_bit(216), (0, 0, 0));
        assert_eq!(color_from_eight_bit(-1), (0, 0, 0));
        assert_eq!(color_from_eight_bit(215), (255, 255, 255));
        assert_eq!(color_from_eight_bit(36), (51, 0, 0));
        assert_eq!(color_from_eight_bit(7), (0, 51, 51));

        assert_eq!(
            format_clipboard_position(100, 200, 7, 0).unwrap(),
            "{x = 100, y = 200, z = 7}"
        );
        assert_eq!(
            format_clipboard_position(100, 200, 7, 1).unwrap(),
            "{\"x\":100, \"y\":200, \"z\":7}"
        );
        assert_eq!(format_clipboard_position(1, 2, 3, 5), None);
        assert_eq!(
            format_clipboard_positions((1, 2, 3), (4, 5, 6), 0),
            "{fromx = 1, tox = 4, fromy = 2, toy = 5, fromz = 3, toz = 6}"
        );
        assert_eq!(format_clipboard_positions((1, 2, 3), (4, 5, 6), 9), "");
    }
}
