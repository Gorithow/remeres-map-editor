//! `data/menubar.xml` (`MainMenuBar::Load` / `LoadItem`): the menu
//! tree, the action registry with each action's item kind, and the
//! hotkeys wxWidgets would turn into accelerators.
//!
//! Semantics mirrored from the original:
//! - only `<menu>` children of `<menubar>` become top-level menus,
//!   anything else is dropped with a warning;
//! - `$` in a name marks the mnemonic (`&` in wxWidgets labels);
//! - an `<item>` needs a parent menu, a `name` and a known `action`,
//!   otherwise it is dropped (unknown actions warn);
//! - a `special="RECENT_FILES"` menu ignores its XML children (the
//!   recent-files list fills it at runtime);
//! - an unparseable hotkey warns (`Invalid hotkey.`) but the item
//!   itself is kept, exactly like the original appending it anyway;
//!   an item with no hotkey at all warns too, because the original
//!   still runs `wxAcceleratorEntry::Create("")` on it (the caller
//!   in `MainFrame` ignores the warnings either way);
//! - the root element must be exactly `<menubar>` (pugixml
//!   `doc.child("menubar")` is case-sensitive), while node names
//!   inside are lower-cased before matching, so `<MENU>`/`<Item>`
//!   load fine;
//! - a non-menu child of the root is dropped silently: `LoadItem`
//!   returns null for items/separators without a parent, so the
//!   "Only menus can be subitems of main menu" warning in `Load`
//!   is unreachable dead code.

use std::fmt;

use crate::{parse_xml, Error, Result, XmlElement};

/// `wxITEM_NORMAL` / `wxITEM_CHECK` / `wxITEM_RADIO` as registered
/// for the action in the `MainMenuBar` constructor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuItemKind {
    Normal,
    Check,
    Radio,
}

/// Every action the original registers (`MAKE_ACTION` in
/// `main_menubar.cpp`), in registration order, with its kind. An
/// `<item action="...">` naming anything else is invalid.
pub const MENU_ACTIONS: &[(&str, MenuItemKind)] = &[
    ("NEW", MenuItemKind::Normal),
    ("OPEN", MenuItemKind::Normal),
    ("SAVE", MenuItemKind::Normal),
    ("SAVE_AS", MenuItemKind::Normal),
    ("GENERATE_MAP", MenuItemKind::Normal),
    ("CLOSE", MenuItemKind::Normal),
    ("IMPORT_MAP", MenuItemKind::Normal),
    ("IMPORT_MONSTERS", MenuItemKind::Normal),
    ("IMPORT_NPCS", MenuItemKind::Normal),
    ("IMPORT_MINIMAP", MenuItemKind::Normal),
    ("IMPORT_BITMAP_TO_MAP", MenuItemKind::Normal),
    ("EXPORT_MINIMAP", MenuItemKind::Normal),
    ("EXPORT_STATIC_HOUSE_DATA", MenuItemKind::Normal),
    ("EXPORT_CYCLOPEDIA_MAP", MenuItemKind::Normal),
    ("REVERT_CYCLOPEDIA_ASSETS", MenuItemKind::Normal),
    ("EXPORT_TILESETS", MenuItemKind::Normal),
    ("RELOAD_DATA", MenuItemKind::Normal),
    ("PREFERENCES", MenuItemKind::Normal),
    ("EXIT", MenuItemKind::Normal),
    ("UNDO", MenuItemKind::Normal),
    ("REDO", MenuItemKind::Normal),
    ("FIND_ITEM", MenuItemKind::Normal),
    ("FIND_MONSTER", MenuItemKind::Normal),
    ("REPLACE_ITEMS", MenuItemKind::Normal),
    ("SEARCH_ON_MAP_EVERYTHING", MenuItemKind::Normal),
    ("SEARCH_ON_MAP_UNIQUE", MenuItemKind::Normal),
    ("SEARCH_ON_MAP_ACTION", MenuItemKind::Normal),
    ("SEARCH_ON_MAP_CONTAINER", MenuItemKind::Normal),
    ("SEARCH_ON_MAP_WRITEABLE", MenuItemKind::Normal),
    ("SEARCH_ON_SELECTION_EVERYTHING", MenuItemKind::Normal),
    ("SEARCH_ON_SELECTION_UNIQUE", MenuItemKind::Normal),
    ("SEARCH_ON_SELECTION_ACTION", MenuItemKind::Normal),
    ("SEARCH_ON_SELECTION_CONTAINER", MenuItemKind::Normal),
    ("SEARCH_ON_SELECTION_WRITEABLE", MenuItemKind::Normal),
    ("SEARCH_ON_SELECTION_ITEM", MenuItemKind::Normal),
    ("REPLACE_ON_SELECTION_ITEMS", MenuItemKind::Normal),
    ("REMOVE_ON_SELECTION_ITEM", MenuItemKind::Normal),
    ("REMOVE_ON_SELECTION_MONSTER", MenuItemKind::Normal),
    ("COUNT_ON_SELECTION_MONSTER", MenuItemKind::Normal),
    ("ON_EDIT_EDIT_MONSTER_SPAWN_TIME", MenuItemKind::Normal),
    ("SELECT_MODE_COMPENSATE", MenuItemKind::Radio),
    ("SELECT_MODE_LOWER", MenuItemKind::Radio),
    ("SELECT_MODE_CURRENT", MenuItemKind::Radio),
    ("SELECT_MODE_VISIBLE", MenuItemKind::Radio),
    ("AUTOMAGIC", MenuItemKind::Check),
    ("BORDERIZE_SELECTION", MenuItemKind::Normal),
    ("BORDERIZE_MAP", MenuItemKind::Normal),
    ("RANDOMIZE_SELECTION", MenuItemKind::Normal),
    ("RANDOMIZE_MAP", MenuItemKind::Normal),
    ("GOTO_PREVIOUS_POSITION", MenuItemKind::Normal),
    ("GOTO_POSITION", MenuItemKind::Normal),
    ("JUMP_TO_BRUSH", MenuItemKind::Normal),
    ("JUMP_TO_ITEM_BRUSH", MenuItemKind::Normal),
    ("CUT", MenuItemKind::Normal),
    ("COPY", MenuItemKind::Normal),
    ("PASTE", MenuItemKind::Normal),
    ("EDIT_TOWNS", MenuItemKind::Normal),
    ("EDIT_ITEMS", MenuItemKind::Normal),
    ("EDIT_MONSTERS", MenuItemKind::Normal),
    ("CLEAR_INVALID_HOUSES", MenuItemKind::Normal),
    ("CLEAR_MODIFIED_STATE", MenuItemKind::Normal),
    ("MAP_REMOVE_ITEMS", MenuItemKind::Normal),
    ("MAP_REMOVE_CORPSES", MenuItemKind::Normal),
    ("MAP_REMOVE_UNREACHABLE_TILES", MenuItemKind::Normal),
    ("MAP_REMOVE_EMPTY_MONSTERS_SPAWNS", MenuItemKind::Normal),
    ("MAP_REMOVE_EMPTY_NPCS_SPAWNS", MenuItemKind::Normal),
    ("MAP_CLEANUP", MenuItemKind::Normal),
    ("MAP_CLEAN_HOUSE_ITEMS", MenuItemKind::Normal),
    ("MAP_PROPERTIES", MenuItemKind::Normal),
    ("MAP_STATISTICS", MenuItemKind::Normal),
    ("VIEW_TOOLBARS_BRUSHES", MenuItemKind::Check),
    ("VIEW_TOOLBARS_POSITION", MenuItemKind::Check),
    ("VIEW_TOOLBARS_SIZES", MenuItemKind::Check),
    ("VIEW_TOOLBARS_INDICATORS", MenuItemKind::Check),
    ("VIEW_TOOLBARS_STANDARD", MenuItemKind::Check),
    ("NEW_VIEW", MenuItemKind::Normal),
    ("TOGGLE_FULLSCREEN", MenuItemKind::Normal),
    ("ZOOM_IN", MenuItemKind::Normal),
    ("ZOOM_OUT", MenuItemKind::Normal),
    ("ZOOM_NORMAL", MenuItemKind::Normal),
    ("SHOW_SHADE", MenuItemKind::Check),
    ("SHOW_ALL_FLOORS", MenuItemKind::Check),
    ("GHOST_ITEMS", MenuItemKind::Check),
    ("GHOST_HIGHER_FLOORS", MenuItemKind::Check),
    ("HIGHLIGHT_ITEMS", MenuItemKind::Check),
    ("SHOW_EXTRA", MenuItemKind::Check),
    ("SHOW_INGAME_BOX", MenuItemKind::Check),
    ("SHOW_LIGHTS", MenuItemKind::Check),
    ("SHOW_LIGHT_STRENGTH", MenuItemKind::Check),
    ("SHOW_GRID", MenuItemKind::Check),
    ("SHOW_MONSTERS", MenuItemKind::Check),
    ("SHOW_SPAWNS_MONSTER", MenuItemKind::Check),
    ("SHOW_NPCS", MenuItemKind::Check),
    ("SHOW_SPAWNS_NPC", MenuItemKind::Check),
    ("SHOW_SPECIAL", MenuItemKind::Check),
    ("SHOW_AS_MINIMAP", MenuItemKind::Check),
    ("SHOW_ONLY_COLORS", MenuItemKind::Check),
    ("SHOW_ONLY_MODIFIED", MenuItemKind::Check),
    ("SHOW_HOUSES", MenuItemKind::Check),
    ("SHOW_PATHING", MenuItemKind::Check),
    ("SHOW_TOOLTIPS", MenuItemKind::Check),
    ("SHOW_PREVIEW", MenuItemKind::Check),
    ("SHOW_WALL_HOOKS", MenuItemKind::Check),
    ("SHOW_PICKUPABLES", MenuItemKind::Check),
    ("SHOW_MOVEABLES", MenuItemKind::Check),
    ("SHOW_AVOIDABLES", MenuItemKind::Check),
    ("WIN_MINIMAP", MenuItemKind::Normal),
    ("WIN_ACTIONS_HISTORY", MenuItemKind::Normal),
    ("WIN_SQLITE_MATERIALS_INSPECTOR", MenuItemKind::Normal),
    ("NEW_PALETTE", MenuItemKind::Normal),
    ("TAKE_SCREENSHOT", MenuItemKind::Normal),
    ("LIVE_START", MenuItemKind::Normal),
    ("LIVE_JOIN", MenuItemKind::Normal),
    ("LIVE_CLOSE", MenuItemKind::Normal),
    ("SELECT_TERRAIN", MenuItemKind::Normal),
    ("SELECT_DOODAD", MenuItemKind::Normal),
    ("SELECT_ITEM", MenuItemKind::Normal),
    ("SELECT_MONSTER", MenuItemKind::Normal),
    ("SELECT_NPC", MenuItemKind::Normal),
    ("SELECT_HOUSE", MenuItemKind::Normal),
    ("SELECT_WAYPOINT", MenuItemKind::Normal),
    ("SELECT_ZONES", MenuItemKind::Normal),
    ("SELECT_RAW", MenuItemKind::Normal),
    ("FLOOR_0", MenuItemKind::Radio),
    ("FLOOR_1", MenuItemKind::Radio),
    ("FLOOR_2", MenuItemKind::Radio),
    ("FLOOR_3", MenuItemKind::Radio),
    ("FLOOR_4", MenuItemKind::Radio),
    ("FLOOR_5", MenuItemKind::Radio),
    ("FLOOR_6", MenuItemKind::Radio),
    ("FLOOR_7", MenuItemKind::Radio),
    ("FLOOR_8", MenuItemKind::Radio),
    ("FLOOR_9", MenuItemKind::Radio),
    ("FLOOR_10", MenuItemKind::Radio),
    ("FLOOR_11", MenuItemKind::Radio),
    ("FLOOR_12", MenuItemKind::Radio),
    ("FLOOR_13", MenuItemKind::Radio),
    ("FLOOR_14", MenuItemKind::Radio),
    ("FLOOR_15", MenuItemKind::Radio),
    ("DEBUG_VIEW_DAT", MenuItemKind::Normal),
    ("GOTO_WEBSITE", MenuItemKind::Normal),
    ("ABOUT", MenuItemKind::Normal),
    ("SEARCH_ON_MAP_DUPLICATED_ITEMS", MenuItemKind::Normal),
    ("SEARCH_ON_SELECTION_DUPLICATED_ITEMS", MenuItemKind::Normal),
    ("REMOVE_ON_MAP_DUPLICATED_ITEMS", MenuItemKind::Normal),
    ("REMOVE_ON_SELECTION_DUPLICATED_ITEMS", MenuItemKind::Normal),
    ("SEARCH_ON_MAP_WALLS_UPON_WALLS", MenuItemKind::Normal),
    ("SEARCH_ON_SELECTION_WALLS_UPON_WALLS", MenuItemKind::Normal),
];

/// The registered kind of an action name, if it exists.
pub fn menu_action_kind(action: &str) -> Option<MenuItemKind> {
    MENU_ACTIONS
        .iter()
        .find(|(name, _)| *name == action)
        .map(|(_, kind)| *kind)
}

/// The editor state `MainMenuBar::Update` reads to enable and
/// disable menu items.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MenuUpdateState {
    /// The welcome dialog is up: the whole menubar is disabled
    /// and `Update` returns before touching any item.
    pub welcome_shown: bool,
    /// A map editor is open (`g_gui.GetCurrentEditor()`).
    pub has_editor: bool,
    pub can_undo: bool,
    pub can_redo: bool,
    pub can_paste: bool,
    /// Client assets are loaded (`ClientAssets::isLoaded()`).
    pub assets_loaded: bool,
    pub has_selection: bool,
    /// The current editor is in a live session (host or client).
    pub is_live: bool,
    /// The current editor joined someone else's live session.
    pub is_live_client: bool,
    /// `Config::USE_SQLITE_MATERIALS`.
    pub sqlite_materials: bool,
    /// The async SQLite materials bootstrap is still running.
    pub sqlite_bootstrap_running: bool,
}

/// Whether `MainMenuBar::Update` leaves an action's menu items
/// enabled in this state. Actions `Update` never touches (NEW,
/// OPEN, IMPORT_NPCS, IMPORT_BITMAP_TO_MAP, RELOAD_DATA,
/// PREFERENCES, EXIT, AUTOMAGIC, the SELECT_MODE_* and
/// VIEW_TOOLBARS_* checks, TOGGLE_FULLSCREEN, TAKE_SCREENSHOT,
/// every SHOW_*/GHOST_*/HIGHLIGHT_ITEMS check,
/// WIN_ACTIONS_HISTORY, GOTO_WEBSITE, ABOUT, FLOOR_0..15,
/// MAP_CLEAN_HOUSE_ITEMS and ON_EDIT_EDIT_MONSTER_SPAWN_TIME)
/// stay enabled, as do their handlers' own guards; unknown
/// actions have no items and report disabled. GENERATE_MAP,
/// IMPORT_MINIMAP, EDIT_ITEMS and EDIT_MONSTERS are disabled
/// unconditionally (empty/commented-out handlers), while
/// REVERT_CYCLOPEDIA_ASSETS is enabled unconditionally.
pub fn menu_action_enabled(action: &str, state: &MenuUpdateState) -> bool {
    if menu_action_kind(action).is_none() || state.welcome_shown {
        return false;
    }
    let has_map = state.has_editor;
    let is_live = has_map && state.is_live;
    let is_host = has_map && !state.is_live_client;
    let is_local = has_map && !is_live;
    let loaded = state.assets_loaded;
    let selection = state.has_selection;
    match action {
        "UNDO" => has_map && state.can_undo,
        "REDO" => has_map && state.can_redo,
        "PASTE" => has_map && state.can_paste,
        "CLOSE"
        | "IMPORT_MAP"
        | "IMPORT_MONSTERS"
        | "EXPORT_MINIMAP"
        | "EXPORT_STATIC_HOUSE_DATA"
        | "EXPORT_CYCLOPEDIA_MAP"
        | "REPLACE_ITEMS"
        | "BORDERIZE_MAP"
        | "RANDOMIZE_MAP"
        | "MAP_REMOVE_CORPSES"
        | "MAP_REMOVE_UNREACHABLE_TILES"
        | "MAP_REMOVE_EMPTY_MONSTERS_SPAWNS"
        | "MAP_REMOVE_EMPTY_NPCS_SPAWNS"
        | "CLEAR_INVALID_HOUSES"
        | "CLEAR_MODIFIED_STATE"
        | "EDIT_TOWNS"
        | "MAP_CLEANUP"
        | "MAP_PROPERTIES"
        | "MAP_STATISTICS"
        | "REMOVE_ON_MAP_DUPLICATED_ITEMS"
        | "LIVE_START" => is_local,
        "SAVE"
        | "SAVE_AS"
        | "FIND_ITEM"
        | "FIND_MONSTER"
        | "SEARCH_ON_MAP_EVERYTHING"
        | "SEARCH_ON_MAP_UNIQUE"
        | "SEARCH_ON_MAP_ACTION"
        | "SEARCH_ON_MAP_CONTAINER"
        | "SEARCH_ON_MAP_WRITEABLE"
        | "MAP_REMOVE_ITEMS"
        | "SEARCH_ON_MAP_DUPLICATED_ITEMS"
        | "SEARCH_ON_MAP_WALLS_UPON_WALLS" => is_host,
        "SEARCH_ON_SELECTION_EVERYTHING"
        | "SEARCH_ON_SELECTION_UNIQUE"
        | "SEARCH_ON_SELECTION_ACTION"
        | "SEARCH_ON_SELECTION_CONTAINER"
        | "SEARCH_ON_SELECTION_WRITEABLE"
        | "SEARCH_ON_SELECTION_ITEM"
        | "REPLACE_ON_SELECTION_ITEMS"
        | "REMOVE_ON_SELECTION_ITEM"
        | "REMOVE_ON_SELECTION_MONSTER"
        | "COUNT_ON_SELECTION_MONSTER"
        | "SEARCH_ON_SELECTION_DUPLICATED_ITEMS"
        | "SEARCH_ON_SELECTION_WALLS_UPON_WALLS" => selection && is_host,
        "REMOVE_ON_SELECTION_DUPLICATED_ITEMS" => is_local && selection,
        "CUT"
        | "COPY"
        | "GOTO_PREVIOUS_POSITION"
        | "GOTO_POSITION"
        | "NEW_VIEW"
        | "ZOOM_IN"
        | "ZOOM_OUT"
        | "ZOOM_NORMAL" => has_map,
        "BORDERIZE_SELECTION" | "RANDOMIZE_SELECTION" => has_map && selection,
        "EXPORT_TILESETS" | "JUMP_TO_BRUSH" | "JUMP_TO_ITEM_BRUSH" | "WIN_MINIMAP"
        | "NEW_PALETTE" | "SELECT_TERRAIN" | "SELECT_DOODAD" | "SELECT_ITEM" | "SELECT_HOUSE"
        | "SELECT_MONSTER" | "SELECT_NPC" | "SELECT_WAYPOINT" | "SELECT_ZONES" | "SELECT_RAW"
        | "LIVE_JOIN" | "DEBUG_VIEW_DAT" => loaded,
        "WIN_SQLITE_MATERIALS_INSPECTOR" => {
            loaded && state.sqlite_materials && !state.sqlite_bootstrap_running
        }
        "LIVE_CLOSE" => is_live,
        "GENERATE_MAP" | "IMPORT_MINIMAP" | "EDIT_ITEMS" | "EDIT_MONSTERS" => false,
        _ => true,
    }
}

/// `MainMenuBar::UpdateFloorMenu`: the floor radio that ends up
/// checked, or `None` when no editor is open and the checks are
/// left exactly as they were. An out-of-range floor checks
/// nothing (every radio is unchecked first, then the bogus one
/// matches no item).
pub fn floor_menu_checked(has_editor: bool, current_floor: i32) -> Option<Option<i32>> {
    if !has_editor {
        return None;
    }
    Some((0..16).contains(&current_floor).then_some(current_floor))
}

/// A named (non-character) hotkey key, as spelled in
/// `wxAcceleratorEntry::Create` strings (`DELETE`, `PGUP`, ...).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NamedHotkeyKey {
    Delete,
    Insert,
    Home,
    End,
    PageUp,
    PageDown,
    Left,
    Right,
    Up,
    Down,
    Space,
    Tab,
    Escape,
    Backspace,
    Enter,
}

impl NamedHotkeyKey {
    /// The canonical wx spelling (`DEL`/`PGUP` aliases parse to
    /// the same key and display in this form).
    pub fn wx_name(self) -> &'static str {
        match self {
            NamedHotkeyKey::Delete => "DELETE",
            NamedHotkeyKey::Insert => "INSERT",
            NamedHotkeyKey::Home => "HOME",
            NamedHotkeyKey::End => "END",
            NamedHotkeyKey::PageUp => "PGUP",
            NamedHotkeyKey::PageDown => "PGDN",
            NamedHotkeyKey::Left => "LEFT",
            NamedHotkeyKey::Right => "RIGHT",
            NamedHotkeyKey::Up => "UP",
            NamedHotkeyKey::Down => "DOWN",
            NamedHotkeyKey::Space => "SPACE",
            NamedHotkeyKey::Tab => "TAB",
            NamedHotkeyKey::Escape => "ESC",
            NamedHotkeyKey::Backspace => "BACK",
            NamedHotkeyKey::Enter => "ENTER",
        }
    }
}

/// The non-modifier part of a hotkey.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HotkeyKey {
    /// A single character; letters are stored upper-case.
    Char(char),
    /// `F1`..=`F24`.
    Function(u8),
    Plus,
    Minus,
    Named(NamedHotkeyKey),
}

/// A parsed `hotkey="..."` attribute (`wxAcceleratorEntry::Create`
/// accepts the same spellings: `Ctrl`, `Alt`, `Shift` modifiers in
/// any order, then one key).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Hotkey {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub key: HotkeyKey,
}

impl Hotkey {
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        if text.is_empty() {
            return None;
        }
        // `Ctrl++`: the key itself is `+`, so peel it off before
        // splitting on the separator.
        let (modifiers, key) = if let Some(rest) = text.strip_suffix("++") {
            (rest, HotkeyKey::Plus)
        } else if text == "+" {
            ("", HotkeyKey::Plus)
        } else {
            let mut parts = text.rsplitn(2, '+');
            let key_text = parts.next()?;
            let modifiers = parts.next().unwrap_or("");
            (modifiers, parse_key(key_text)?)
        };
        let mut hotkey = Hotkey {
            ctrl: false,
            alt: false,
            shift: false,
            key,
        };
        if !modifiers.is_empty() {
            for modifier in modifiers.split('+') {
                match modifier.trim().to_ascii_lowercase().as_str() {
                    "ctrl" | "control" => hotkey.ctrl = true,
                    "alt" => hotkey.alt = true,
                    "shift" => hotkey.shift = true,
                    _ => return None,
                }
            }
        }
        Some(hotkey)
    }
}

fn parse_key(text: &str) -> Option<HotkeyKey> {
    let text = text.trim();
    match text {
        "-" => return Some(HotkeyKey::Minus),
        "+" => return Some(HotkeyKey::Plus),
        _ => {}
    }
    if let Some(number) = text
        .strip_prefix('F')
        .or_else(|| text.strip_prefix('f'))
        .and_then(|digits| digits.parse::<u8>().ok())
    {
        return (1..=24)
            .contains(&number)
            .then_some(HotkeyKey::Function(number));
    }
    // Named keys, with the aliases `wxAcceleratorEntry::Create`
    // accepts (`DEL` for `DELETE`, `RETURN` for `ENTER`, ...).
    let named = match text.to_ascii_uppercase().as_str() {
        "DEL" | "DELETE" => Some(NamedHotkeyKey::Delete),
        "INSERT" => Some(NamedHotkeyKey::Insert),
        "HOME" => Some(NamedHotkeyKey::Home),
        "END" => Some(NamedHotkeyKey::End),
        "PGUP" | "PAGEUP" => Some(NamedHotkeyKey::PageUp),
        "PGDN" | "PAGEDOWN" => Some(NamedHotkeyKey::PageDown),
        "LEFT" => Some(NamedHotkeyKey::Left),
        "RIGHT" => Some(NamedHotkeyKey::Right),
        "UP" => Some(NamedHotkeyKey::Up),
        "DOWN" => Some(NamedHotkeyKey::Down),
        "SPACE" => Some(NamedHotkeyKey::Space),
        "TAB" => Some(NamedHotkeyKey::Tab),
        "ESC" | "ESCAPE" => Some(NamedHotkeyKey::Escape),
        "BACK" | "BACKSPACE" => Some(NamedHotkeyKey::Backspace),
        "ENTER" | "RETURN" => Some(NamedHotkeyKey::Enter),
        _ => None,
    };
    if let Some(named) = named {
        return Some(HotkeyKey::Named(named));
    }
    // Any other single printable character is its own key code
    // in wx (`Ctrl+/`, `Ctrl+[`, ...).
    let mut chars = text.chars();
    match (chars.next(), chars.next()) {
        (Some(ch), None) if ch.is_ascii_graphic() => Some(HotkeyKey::Char(ch.to_ascii_uppercase())),
        _ => None,
    }
}

impl fmt::Display for Hotkey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.ctrl {
            write!(f, "Ctrl+")?;
        }
        if self.alt {
            write!(f, "Alt+")?;
        }
        if self.shift {
            write!(f, "Shift+")?;
        }
        match self.key {
            HotkeyKey::Char(ch) => write!(f, "{ch}"),
            HotkeyKey::Function(number) => write!(f, "F{number}"),
            HotkeyKey::Plus => write!(f, "+"),
            HotkeyKey::Minus => write!(f, "-"),
            HotkeyKey::Named(named) => write!(f, "{}", named.wx_name()),
        }
    }
}

/// One node of the menu tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MenuNode {
    Menu {
        /// Raw `name` attribute, `$` mnemonic marker included.
        name: String,
        /// `special="RECENT_FILES"` and friends.
        special: Option<String>,
        children: Vec<MenuNode>,
    },
    Item {
        name: String,
        action: String,
        kind: MenuItemKind,
        /// Raw `hotkey` attribute, if present.
        hotkey_text: Option<String>,
        /// Parsed hotkey; `None` when absent or invalid (the
        /// original warns and keeps the item either way).
        hotkey: Option<Hotkey>,
        help: String,
    },
    Separator,
}

impl MenuNode {
    /// Display label: the `$` mnemonic marker removed.
    pub fn label(&self) -> Option<String> {
        match self {
            MenuNode::Menu { name, .. } | MenuNode::Item { name, .. } => {
                Some(name.replace('$', ""))
            }
            MenuNode::Separator => None,
        }
    }

    /// The character after `$`, if any.
    pub fn mnemonic(&self) -> Option<char> {
        let name = match self {
            MenuNode::Menu { name, .. } | MenuNode::Item { name, .. } => name,
            MenuNode::Separator => return None,
        };
        let mut chars = name.chars();
        while let Some(ch) = chars.next() {
            if ch == '$' {
                return chars.next();
            }
        }
        None
    }
}

/// A loaded `menubar.xml`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MenuBar {
    pub menus: Vec<MenuNode>,
    pub warnings: Vec<String>,
}

impl MenuBar {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        Self::parse_named(bytes, "menubar.xml")
    }

    /// `MainMenuBar::Load` with the file's display name: a syntax
    /// error reports `Could not open {name} (file not found or
    /// syntax error)` (the same wording as a missing file) and a
    /// wrong root `{name}: Invalid rootheader.`.
    pub fn parse_named(bytes: &[u8], file_name: &str) -> Result<Self> {
        let root = parse_xml(bytes).map_err(|_| {
            Error::Message(format!(
                "Could not open {file_name} (file not found or syntax error)"
            ))
        })?;
        if root.name != "menubar" {
            return Err(Error::Message(format!("{file_name}: Invalid rootheader.")));
        }
        let mut bar = MenuBar::default();
        for child in &root.children {
            // Only menus become top-level; anything else is
            // dropped silently (see the module docs).
            if child.name.eq_ignore_ascii_case("menu") {
                if let Some(menu) = load_menu(child, &mut bar.warnings) {
                    bar.menus.push(menu);
                }
            }
        }
        Ok(bar)
    }

    /// Every item with its menu path (`File > Import > Import Map...`).
    pub fn items(&self) -> Vec<(Vec<String>, &MenuNode)> {
        fn walk<'a>(
            node: &'a MenuNode,
            path: &mut Vec<String>,
            out: &mut Vec<(Vec<String>, &'a MenuNode)>,
        ) {
            match node {
                MenuNode::Menu { children, .. } => {
                    path.push(node.label().unwrap_or_default());
                    for child in children {
                        walk(child, path, out);
                    }
                    path.pop();
                }
                MenuNode::Item { .. } => out.push((path.clone(), node)),
                MenuNode::Separator => {}
            }
        }
        let mut out = Vec::new();
        let mut path = Vec::new();
        for menu in &self.menus {
            walk(menu, &mut path, &mut out);
        }
        out
    }

    pub fn item_count(&self) -> usize {
        self.items().len()
    }

    pub fn separator_count(&self) -> usize {
        fn count(node: &MenuNode) -> usize {
            match node {
                MenuNode::Menu { children, .. } => children.iter().map(count).sum(),
                MenuNode::Separator => 1,
                MenuNode::Item { .. } => 0,
            }
        }
        self.menus.iter().map(count).sum()
    }

    pub fn menu_count(&self) -> usize {
        fn count(node: &MenuNode) -> usize {
            match node {
                MenuNode::Menu { children, .. } => 1 + children.iter().map(count).sum::<usize>(),
                _ => 0,
            }
        }
        self.menus.iter().map(count).sum()
    }

    /// `(hotkey, action)` for every item that has a valid hotkey,
    /// in menu order. The same action may appear twice (e.g.
    /// Borderize Selection under Edit and Select); only the first
    /// occurrence carries the hotkey in the shipped file.
    pub fn hotkeys(&self) -> Vec<(Hotkey, &str)> {
        self.items()
            .into_iter()
            .filter_map(|(_, node)| match node {
                MenuNode::Item {
                    action,
                    hotkey: Some(hotkey),
                    ..
                } => Some((*hotkey, action.as_str())),
                _ => None,
            })
            .collect()
    }

    /// The hotkey bound to an action, if any item binds one.
    pub fn hotkey_for(&self, action: &str) -> Option<Hotkey> {
        self.hotkeys()
            .into_iter()
            .find(|(_, bound)| *bound == action)
            .map(|(hotkey, _)| hotkey)
    }

    /// Warnings beyond the original's missing-hotkey quirk:
    /// every item without a hotkey warns `Invalid hotkey.` (the
    /// original validates `Create("")`), so only hotkey warnings
    /// past that count — i.e. present-but-invalid hotkeys — and
    /// all other warnings are unexpected.
    pub fn unexpected_warnings(&self) -> Vec<String> {
        let missing_hotkeys = self
            .items()
            .iter()
            .filter(|(_, node)| {
                matches!(
                    node,
                    MenuNode::Item {
                        hotkey_text: None,
                        ..
                    }
                )
            })
            .count();
        let mut unexpected = Vec::new();
        let mut hotkey_warnings = 0;
        for warning in &self.warnings {
            if warning == "Invalid hotkey." {
                hotkey_warnings += 1;
                if hotkey_warnings <= missing_hotkeys {
                    continue;
                }
            }
            unexpected.push(warning.clone());
        }
        unexpected
    }

    /// Hotkeys bound to more than one item (wxWidgets would fire
    /// only one of them; the shipped file has none).
    pub fn duplicate_hotkeys(&self) -> Vec<(Hotkey, Vec<String>)> {
        let mut seen: Vec<(Hotkey, Vec<String>)> = Vec::new();
        for (hotkey, action) in self.hotkeys() {
            match seen.iter_mut().find(|(known, _)| *known == hotkey) {
                Some((_, actions)) => actions.push(action.to_owned()),
                None => seen.push((hotkey, vec![action.to_owned()])),
            }
        }
        seen.retain(|(_, actions)| actions.len() > 1);
        seen
    }
}

fn load_menu(element: &XmlElement, warnings: &mut Vec<String>) -> Option<MenuNode> {
    let name = element.attr("name")?.to_owned();
    let special = element.attr("special").map(str::to_owned);
    // `special="RECENT_FILES"`: children are not loaded, the recent
    // files list owns the menu at runtime.
    let children = if special.as_deref() == Some("RECENT_FILES") {
        Vec::new()
    } else {
        element
            .children
            .iter()
            .filter_map(|child| load_node(child, warnings))
            .collect()
    };
    Some(MenuNode::Menu {
        name,
        special,
        children,
    })
}

fn load_node(element: &XmlElement, warnings: &mut Vec<String>) -> Option<MenuNode> {
    if element.name.eq_ignore_ascii_case("menu") {
        load_menu(element, warnings)
    } else if element.name.eq_ignore_ascii_case("separator") {
        Some(MenuNode::Separator)
    } else if element.name.eq_ignore_ascii_case("item") {
        let name = element.attr("name")?.to_owned();
        let action = element.attr("action")?.to_owned();
        let Some(kind) = menu_action_kind(&action) else {
            warnings.push(format!("Invalid action type '{action}'."));
            return None;
        };
        let hotkey_text = element
            .attr("hotkey")
            .filter(|text| !text.is_empty())
            .map(str::to_owned);
        // The original validates `wxAcceleratorEntry::Create` on
        // the (possibly empty) hotkey string for every item, so a
        // missing hotkey warns exactly like an invalid one.
        let hotkey = match &hotkey_text {
            Some(text) => match Hotkey::parse(text) {
                Some(hotkey) => Some(hotkey),
                None => {
                    warnings.push("Invalid hotkey.".to_owned());
                    None
                }
            },
            None => {
                warnings.push("Invalid hotkey.".to_owned());
                None
            }
        };
        Some(MenuNode::Item {
            name,
            action,
            kind,
            hotkey_text,
            hotkey,
            help: element.attr("help").unwrap_or_default().to_owned(),
        })
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_hotkeys() {
        assert_eq!(
            Hotkey::parse("Ctrl+Shift+Z"),
            Some(Hotkey {
                ctrl: true,
                alt: false,
                shift: true,
                key: HotkeyKey::Char('Z')
            })
        );
        assert_eq!(Hotkey::parse("Ctrl++").unwrap().key, HotkeyKey::Plus);
        assert_eq!(Hotkey::parse("Ctrl+-").unwrap().key, HotkeyKey::Minus);
        assert_eq!(Hotkey::parse("F11").unwrap().key, HotkeyKey::Function(11));
        assert_eq!(Hotkey::parse("a").unwrap().key, HotkeyKey::Char('A'));
        assert_eq!(
            Hotkey::parse("Ctrl+Alt+S").unwrap().to_string(),
            "Ctrl+Alt+S"
        );
        assert_eq!(Hotkey::parse("Ctrl++").unwrap().to_string(), "Ctrl++");
        // Named keys and their wx aliases, punctuation keys, and
        // the F13..=F24 range a custom menubar.xml can bind.
        assert_eq!(
            Hotkey::parse("Ctrl+Delete").unwrap().key,
            HotkeyKey::Named(NamedHotkeyKey::Delete)
        );
        assert_eq!(
            Hotkey::parse("ctrl+del").unwrap().to_string(),
            "Ctrl+DELETE"
        );
        assert_eq!(
            Hotkey::parse("Shift+PGUP").unwrap().key,
            HotkeyKey::Named(NamedHotkeyKey::PageUp)
        );
        assert_eq!(
            Hotkey::parse("RETURN").unwrap().key,
            HotkeyKey::Named(NamedHotkeyKey::Enter)
        );
        assert_eq!(Hotkey::parse("Ctrl+/").unwrap().key, HotkeyKey::Char('/'));
        assert_eq!(Hotkey::parse("F24").unwrap().key, HotkeyKey::Function(24));
        assert_eq!(Hotkey::parse("Ctrl+"), None);
        assert_eq!(Hotkey::parse("Meta+N"), None);
        assert_eq!(Hotkey::parse("F25"), None);
        assert_eq!(Hotkey::parse(""), None);
    }

    #[test]
    fn loads_menu_tree_like_original() {
        let bar = MenuBar::parse(
            br#"<menubar>
              <menu name="$File">
                <item name="$New..." hotkey="Ctrl+N" action="NEW" help="Create a new map."/>
                <separator/>
                <menu name="Recent $Files" special="RECENT_FILES">
                  <item name="ignored" action="OPEN"/>
                </menu>
                <item name="Bogus" action="NO_SUCH_ACTION"/>
                <item name="Bad key" hotkey="Ctrl+" action="OPEN"/>
                <item action="OPEN"/>
              </menu>
              <item name="orphan" action="OPEN"/>
              <!-- <menu name="$Live"><item name="x" action="LIVE_START"/></menu> -->
            </menubar>"#,
        )
        .unwrap();
        assert_eq!(bar.menus.len(), 1);
        assert_eq!(bar.menus[0].label().as_deref(), Some("File"));
        assert_eq!(bar.menus[0].mnemonic(), Some('F'));
        // NEW + the bad-hotkey OPEN survive; bogus/orphan/nameless drop.
        assert_eq!(bar.item_count(), 2);
        assert_eq!(bar.separator_count(), 1);
        assert_eq!(bar.menu_count(), 2);
        assert_eq!(bar.hotkey_for("NEW"), Hotkey::parse("Ctrl+N"),);
        assert_eq!(bar.hotkeys().len(), 1);
        assert!(bar
            .warnings
            .iter()
            .any(|warning| warning == "Invalid action type 'NO_SUCH_ACTION'."));
        assert!(bar
            .warnings
            .iter()
            .any(|warning| warning == "Invalid hotkey."));
        // The orphan top-level item is dropped silently: the
        // original's "Only menus can be subitems" warning is
        // unreachable, and only the bad hotkey warned here.
        assert_eq!(
            bar.warnings,
            vec![
                "Invalid action type 'NO_SUCH_ACTION'.".to_owned(),
                "Invalid hotkey.".to_owned()
            ]
        );
        let items = bar.items();
        assert_eq!(items[0].0, vec!["File".to_owned()]);
        assert_eq!(items[0].1.label().as_deref(), Some("New..."));
    }

    #[test]
    fn rejects_wrong_root_and_finds_duplicates() {
        assert!(MenuBar::parse(b"<menu/>").is_err());
        let bar = MenuBar::parse(
            br#"<menubar><menu name="$Edit">
              <item name="a" hotkey="Ctrl+B" action="BORDERIZE_SELECTION"/>
              <item name="b" hotkey="Ctrl+B" action="RANDOMIZE_SELECTION"/>
            </menu></menubar>"#,
        )
        .unwrap();
        let duplicates = bar.duplicate_hotkeys();
        assert_eq!(duplicates.len(), 1);
        assert_eq!(duplicates[0].1.len(), 2);
        assert_eq!(menu_action_kind("AUTOMAGIC"), Some(MenuItemKind::Check));
        assert_eq!(menu_action_kind("FLOOR_7"), Some(MenuItemKind::Radio));
        assert_eq!(menu_action_kind("RECENT_FILES"), None);
    }
    #[test]
    fn load_quirks_root_case_and_missing_hotkey() {
        // Root name is case-sensitive, inner node names are not.
        assert!(MenuBar::parse(b"<Menubar/>").is_err());
        let bar = MenuBar::parse(
            br#"<menubar><MENU name="$File"><Item name="$New" action="NEW"/></MENU></menubar>"#,
        )
        .unwrap();
        assert_eq!(bar.item_count(), 1);
        // No hotkey still warns (Create("") in the original).
        assert_eq!(bar.warnings, vec!["Invalid hotkey.".to_owned()]);
        assert!(bar.unexpected_warnings().is_empty());
        // Error wording carries the file name.
        let error = MenuBar::parse_named(b"<menu/>", "custom.xml").unwrap_err();
        assert_eq!(error.to_string(), "custom.xml: Invalid rootheader.");
        let error = MenuBar::parse_named(b"<menubar", "custom.xml").unwrap_err();
        assert_eq!(
            error.to_string(),
            "Could not open custom.xml (file not found or syntax error)"
        );
    }

    #[test]
    fn update_enablement_matches_original() {
        let idle = MenuUpdateState::default();
        // Ungated actions stay enabled with nothing open.
        for action in [
            "NEW",
            "OPEN",
            "IMPORT_NPCS",
            "IMPORT_BITMAP_TO_MAP",
            "RELOAD_DATA",
            "PREFERENCES",
            "EXIT",
            "AUTOMAGIC",
            "SELECT_MODE_COMPENSATE",
            "VIEW_TOOLBARS_INDICATORS",
            "TOGGLE_FULLSCREEN",
            "TAKE_SCREENSHOT",
            "SHOW_EXTRA",
            "WIN_ACTIONS_HISTORY",
            "GOTO_WEBSITE",
            "ABOUT",
            "FLOOR_7",
            "MAP_CLEAN_HOUSE_ITEMS",
            "ON_EDIT_EDIT_MONSTER_SPAWN_TIME",
            "REVERT_CYCLOPEDIA_ASSETS",
        ] {
            assert!(menu_action_enabled(action, &idle), "{action} idle");
        }
        // Always-disabled and editor-gated actions.
        for action in [
            "GENERATE_MAP",
            "IMPORT_MINIMAP",
            "EDIT_ITEMS",
            "EDIT_MONSTERS",
            "SAVE",
            "CLOSE",
            "CUT",
            "UNDO",
            "FIND_ITEM",
            "EXPORT_TILESETS",
            "LIVE_START",
            "LIVE_JOIN",
            "LIVE_CLOSE",
            "NO_SUCH_ACTION",
        ] {
            assert!(!menu_action_enabled(action, &idle), "{action} idle");
        }
        let local = MenuUpdateState {
            has_editor: true,
            can_undo: true,
            can_paste: true,
            assets_loaded: true,
            has_selection: true,
            sqlite_materials: true,
            ..Default::default()
        };
        for action in [
            "SAVE",
            "CLOSE",
            "UNDO",
            "PASTE",
            "SEARCH_ON_SELECTION_ITEM",
            "REMOVE_ON_SELECTION_DUPLICATED_ITEMS",
            "BORDERIZE_SELECTION",
            "EXPORT_TILESETS",
            "WIN_SQLITE_MATERIALS_INSPECTOR",
            "LIVE_START",
            "LIVE_JOIN",
        ] {
            assert!(menu_action_enabled(action, &local), "{action} local");
        }
        assert!(!menu_action_enabled("REDO", &local));
        assert!(!menu_action_enabled("LIVE_CLOSE", &local));
        assert!(!menu_action_enabled("GENERATE_MAP", &local));
        // Live client: host actions off, local actions off,
        // has-map actions (cut/copy/goto/zoom) still on.
        let client = MenuUpdateState {
            is_live: true,
            is_live_client: true,
            ..local
        };
        for action in ["SAVE", "CLOSE", "FIND_ITEM", "REPLACE_ITEMS", "MAP_CLEANUP"] {
            assert!(!menu_action_enabled(action, &client), "{action} client");
        }
        for action in ["CUT", "COPY", "ZOOM_IN", "LIVE_CLOSE", "UNDO"] {
            assert!(menu_action_enabled(action, &client), "{action} client");
        }
        // Live host: save/find stay, local-only tools go.
        let host = MenuUpdateState {
            is_live: true,
            ..local
        };
        assert!(menu_action_enabled("SAVE", &host));
        assert!(menu_action_enabled("FIND_ITEM", &host));
        assert!(!menu_action_enabled("CLOSE", &host));
        assert!(!menu_action_enabled("BORDERIZE_MAP", &host));
        assert!(menu_action_enabled("BORDERIZE_SELECTION", &host));
        // Selection-gated actions need the selection.
        let no_selection = MenuUpdateState {
            has_selection: false,
            ..local
        };
        assert!(!menu_action_enabled(
            "SEARCH_ON_SELECTION_ITEM",
            &no_selection
        ));
        assert!(menu_action_enabled("SEARCH_ON_MAP_UNIQUE", &no_selection));
        // SQLite inspector gates.
        let bootstrapping = MenuUpdateState {
            sqlite_bootstrap_running: true,
            ..local
        };
        assert!(!menu_action_enabled(
            "WIN_SQLITE_MATERIALS_INSPECTOR",
            &bootstrapping
        ));
        // Welcome dialog disables the whole bar.
        let welcome = MenuUpdateState {
            welcome_shown: true,
            ..local
        };
        assert!(!menu_action_enabled("NEW", &welcome));
        assert!(!menu_action_enabled("EXIT", &welcome));
        // Floor menu checks.
        assert_eq!(floor_menu_checked(false, 7), None);
        assert_eq!(floor_menu_checked(true, 7), Some(Some(7)));
        assert_eq!(floor_menu_checked(true, 16), Some(None));
    }
}
