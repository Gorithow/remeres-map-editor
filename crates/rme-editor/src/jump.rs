//! Edit → Jump to Brush / Jump to Item: the headless core of the
//! original `FindBrushDialog` (`common_windows.cpp`) and the
//! `FindItemDialog` reuse in `MainMenuBar::OnJumpToItemBrush`
//! (`find_item_window.cpp`). The item-type matching itself lives in
//! [`crate::search`] (`search_item_types`), shared with the
//! find/replace picker; this module adds the brush search, the
//! dialog list navigation and the jump-to-item mode/state rules.
//!
//! Semantics ported from the C++ original:
//! - Jump to Brush searches only from two characters up
//!   (`search_string.size() >= 2`); below that the list shows the
//!   "Please enter your search string." placeholder, and a search
//!   with no hits shows "No matches for your search.".
//! - Matching is a case-insensitive substring of the brush name.
//!   Non-raw brushes come first in `BrushMap` order (a
//!   `std::multimap<std::string, Brush*>`, so byte-wise by name,
//!   insertion order among equal names), raw item brushes after
//!   them in item-id order — the original collects the raws into a
//!   deque it then never fills, but appends them after the non-raw
//!   hits anyway, so the visible order is the same.
//! - OK with a selection picks it; OK without one picks the first
//!   row. OK while the placeholder is showing (the 800 ms idle
//!   refresh has not run yet, or the query is too short) searches
//!   immediately and picks the first non-raw hit, else the first
//!   raw hit, else nothing — and the dialog closes either way
//!   (`EndModal(1)` is unconditional).
//! - Up/Down move the list selection by one, PageUp/PageDown by
//!   `height / 32 + 1` rows (32 px rows), clamped to the list; with
//!   no selection both directions select the first row. The
//!   original's PageUp near the top computes a negative selection
//!   (`n -= amount` on a signed value); here it clamps to 0.
//! - Jump to Item reuses the five `FindItemDialog` modes. The mode
//!   is seeded from `Config::JUMP_TO_ITEM_MODE` and written back
//!   only when the dialog ends with OK — cancelling keeps the old
//!   setting, even if the mode was switched inside the dialog.
//! - Tile Types mode has no result list in this dialog (the
//!   refresh has no branch for it, so it shows "No matches"), yet
//!   OK stays enabled and ends the dialog with no brush selected;
//!   the mode is still saved. Every other mode enables OK only
//!   when the search found something.
//! - The item-id spin starts at 100 and ranges over
//!   `100..=max_id` (`g_items.getMinID()` is the constant 100).
//!
//! Deliberate deviations:
//! - An out-of-range `JUMP_TO_ITEM_MODE` setting (the original
//!   casts it straight to the enum and hands it to the radio box)
//!   falls back to Item IDs here.
//! - The built-in brushes include the door and optional-border
//!   brushes, which this rewrite cannot select yet (no such tool);
//!   the GUI reports that instead of silently keeping the current
//!   brush, as the original's `SelectBrush` failure would.

use rme_data::ItemDatabase;

use crate::search::{
    search_item_types, ItemPropertyFilter, ItemTypeQuery, ItemTypeSearch, TileSearchType,
};

/// The materials brush kinds the palette (and therefore Jump to
/// Brush) can select.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JumpBrushKind {
    Ground,
    Wall,
    Carpet,
    Table,
    Doodad,
}

/// The flag/house/zone/waypoint/spawn brushes of `Brushes::init`
/// that the special-brush panel can select.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JumpSpecialBrush {
    ProtectionZone,
    NoPvp,
    NoLogout,
    PvpZone,
    House,
    HouseExit,
    Zone,
    Waypoint,
    SpawnMonster,
    SpawnNpc,
}

/// `DoorBrush` kinds (`WALL_DOOR_*` / `WALL_WINDOW` /
/// `WALL_HATCH_WINDOW`), as listed by Jump to Brush.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JumpDoorBrush {
    Normal,
    Locked,
    Magic,
    Quest,
    Window,
    HatchWindow,
}

/// What selecting a Jump to Brush row activates (`GUI::SelectBrush`
/// with `TILESET_UNKNOWN`, so the palette page follows the brush).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JumpBrushTarget {
    Materials { kind: JumpBrushKind, name: String },
    Raw(u16),
    Special(JumpSpecialBrush),
    Eraser,
    OptionalBorder,
    Door(JumpDoorBrush),
    Monster(String),
    Npc(String),
}

/// One row of the Jump to Brush list: the brush name as shown
/// (`Brush::getName`) and what picking it selects.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JumpBrushEntry {
    pub name: String,
    pub target: JumpBrushTarget,
}

impl JumpBrushEntry {
    pub fn new(name: impl Into<String>, target: JumpBrushTarget) -> Self {
        Self {
            name: name.into(),
            target,
        }
    }
}

/// The non-materials brushes `Brushes::init` registers, with their
/// original `getName()` strings, in registration order (the search
/// re-sorts by name, as the multimap does).
pub fn builtin_jump_brushes() -> Vec<JumpBrushEntry> {
    use JumpBrushTarget as Target;
    use JumpSpecialBrush as Special;
    [
        ("Optional Border Tool", Target::OptionalBorder),
        ("Eraser", Target::Eraser),
        ("SpawnMonster Brush", Target::Special(Special::SpawnMonster)),
        ("Spawn Npc Brush", Target::Special(Special::SpawnNpc)),
        ("Normal door brush", Target::Door(JumpDoorBrush::Normal)),
        ("Locked door brush", Target::Door(JumpDoorBrush::Locked)),
        ("Magic door brush", Target::Door(JumpDoorBrush::Magic)),
        ("Quest door brush", Target::Door(JumpDoorBrush::Quest)),
        (
            "Hatch window brush",
            Target::Door(JumpDoorBrush::HatchWindow),
        ),
        ("Window brush", Target::Door(JumpDoorBrush::Window)),
        ("House Brush", Target::Special(Special::House)),
        ("House Exit Brush", Target::Special(Special::HouseExit)),
        ("Waypoint Brush", Target::Special(Special::Waypoint)),
        ("PZ brush (0x01)", Target::Special(Special::ProtectionZone)),
        (
            "No combat zone brush (0x04)",
            Target::Special(Special::NoPvp),
        ),
        (
            "No logout zone brush (0x08)",
            Target::Special(Special::NoLogout),
        ),
        ("PVP Zone brush (0x10)", Target::Special(Special::PvpZone)),
        ("Zone Brush", Target::Special(Special::Zone)),
    ]
    .into_iter()
    .map(|(name, target)| JumpBrushEntry::new(name, target))
    .collect()
}

/// The Jump to Brush list contents after a refresh
/// (`FindBrushDialog::RefreshContentsInternal` plus the list box's
/// two placeholder states).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JumpBrushResults {
    /// Query shorter than two characters: "Please enter your
    /// search string.".
    Prompt,
    /// Searched, nothing matched: "No matches for your search.".
    NoMatches,
    Matches(Vec<JumpBrushEntry>),
}

impl JumpBrushResults {
    /// The placeholder text, when the list shows one.
    pub fn placeholder(&self) -> Option<&'static str> {
        match self {
            Self::Prompt => Some("Please enter your search string."),
            Self::NoMatches => Some("No matches for your search."),
            Self::Matches(_) => None,
        }
    }

    pub fn entries(&self) -> &[JumpBrushEntry] {
        match self {
            Self::Matches(entries) => entries,
            _ => &[],
        }
    }
}

/// `FindBrushDialog::RefreshContentsInternal`: `brushes` are the
/// non-raw brushes (built-ins, materials, monsters, NPCs) in
/// registration order; raw brushes come from the item database
/// (types with a raw brush, in id order) and always list last.
pub fn search_jump_brushes(
    brushes: &[JumpBrushEntry],
    items: &ItemDatabase,
    query: &str,
) -> JumpBrushResults {
    let needle = query.to_ascii_lowercase();
    if needle.len() < 2 {
        return JumpBrushResults::Prompt;
    }
    // `BrushMap` iteration: byte-wise by name, stable among equals.
    let mut sorted: Vec<&JumpBrushEntry> = brushes.iter().collect();
    sorted.sort_by(|a, b| a.name.cmp(&b.name));
    let mut matches: Vec<JumpBrushEntry> = sorted
        .into_iter()
        .filter(|entry| entry.name.to_ascii_lowercase().contains(&needle))
        .cloned()
        .collect();
    for item in items.iter() {
        if item.id == 0 || !item.has_raw {
            continue;
        }
        let name = item.raw_brush_name();
        if name.to_ascii_lowercase().contains(&needle) {
            matches.push(JumpBrushEntry::new(name, JumpBrushTarget::Raw(item.id)));
        }
    }
    if matches.is_empty() {
        JumpBrushResults::NoMatches
    } else {
        JumpBrushResults::Matches(matches)
    }
}

/// `FindBrushDialog::OnClickOKInternal`: the selected row, else the
/// first row; while a placeholder is showing, an immediate search
/// for the current query and its first hit (non-raw before raw,
/// which is the order [`search_jump_brushes`] returns). `None`
/// still closes the dialog, with nothing selected.
pub fn jump_brush_ok_result(
    current: &JumpBrushResults,
    selected: Option<usize>,
    brushes: &[JumpBrushEntry],
    items: &ItemDatabase,
    query: &str,
) -> Option<JumpBrushEntry> {
    match current {
        JumpBrushResults::Matches(entries) => selected
            .and_then(|index| entries.get(index))
            .or_else(|| entries.first())
            .cloned(),
        _ => match search_jump_brushes(brushes, items, query) {
            JumpBrushResults::Matches(entries) => entries.into_iter().next(),
            _ => None,
        },
    }
}

/// `FindDialog::OnKeyDown`: move the selection by `amount` rows
/// (negative is up; PageUp/PageDown pass `height / 32 + 1`),
/// clamped to the list. No selection selects the first row in
/// both directions; an empty list keeps no selection.
pub fn jump_list_move(selected: Option<usize>, count: usize, amount: isize) -> Option<usize> {
    if count == 0 {
        return None;
    }
    let Some(current) = selected.filter(|index| *index < count) else {
        return Some(0);
    };
    let moved = current as isize + amount;
    Some(moved.clamp(0, count as isize - 1) as usize)
}

/// Rows a PageUp/PageDown moves in a list `height_px` tall
/// (`h / 32 + 1`, 32 px rows).
pub fn jump_list_page_amount(height_px: i32) -> isize {
    isize::try_from(height_px.max(0) / 32 + 1).unwrap_or(1)
}

/// `FindItemDialog::SearchMode`, persisted as
/// `Config::JUMP_TO_ITEM_MODE`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JumpItemMode {
    ItemIds,
    Names,
    Types,
    TileTypes,
    Properties,
}

impl JumpItemMode {
    pub const ALL: [Self; 5] = [
        Self::ItemIds,
        Self::Names,
        Self::Types,
        Self::TileTypes,
        Self::Properties,
    ];

    /// The radio-box labels, in original order.
    pub fn label(self) -> &'static str {
        match self {
            Self::ItemIds => "Find by Item ID",
            Self::Names => "Find by Name",
            Self::Types => "Find by Types",
            Self::TileTypes => "Find by Tile Types",
            Self::Properties => "Find by Properties",
        }
    }

    pub fn as_setting(self) -> i32 {
        match self {
            Self::ItemIds => 0,
            Self::Names => 1,
            Self::Types => 2,
            Self::TileTypes => 3,
            Self::Properties => 4,
        }
    }

    /// The original casts the setting straight to the enum; values
    /// outside the radio box fall back to Item IDs here.
    pub fn from_setting(value: i32) -> Self {
        Self::ALL
            .into_iter()
            .find(|mode| mode.as_setting() == value)
            .unwrap_or(Self::ItemIds)
    }
}

/// The `FindItemDialog` inputs. Jump to Item (`OnJumpToItemBrush`)
/// opens it unrestricted; the container slot's "Choose Item to
/// add" (`ContainerItemButton::OnAddItem`) opens it with
/// `onlyPickupables`, which filters the id/name/type lists to
/// pickupable types and presets (and disables) the Pickupable
/// property checkbox — Properties mode then filters through that
/// ticked checkbox, as the original's refresh forgets the
/// `onlyPickupables` check there. Only the Jump to Item mode
/// survives between openings, through the setting; every other
/// input starts at its constructor default each time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JumpItemSearch {
    pub mode: JumpItemMode,
    /// The item-id spin value (100 at open, `100..=max_id`).
    pub item_id: u16,
    pub name: String,
    pub item_type: ItemTypeSearch,
    pub tile_type: TileSearchType,
    pub properties: ItemPropertyFilter,
    pub only_pickupables: bool,
}

impl JumpItemSearch {
    pub fn new(mode: JumpItemMode) -> Self {
        Self {
            mode,
            item_id: 100,
            name: String::new(),
            item_type: ItemTypeSearch::Depot,
            tile_type: TileSearchType::ProtectionZone,
            properties: ItemPropertyFilter::default(),
            only_pickupables: false,
        }
    }

    /// `FindItemDialog(parent, title, true)`: the Pickupable
    /// checkbox starts ticked (and stays disabled in the dialog).
    pub fn only_pickupables(mode: JumpItemMode) -> Self {
        let mut search = Self::new(mode);
        search.only_pickupables = true;
        search.properties.pickupable = true;
        search
    }

    /// The picker query for the current mode; Tile Types searches
    /// the map in the find dialog and has no type list here.
    pub fn query(&self) -> Option<ItemTypeQuery> {
        match self.mode {
            JumpItemMode::ItemIds => Some(ItemTypeQuery::ById(self.item_id)),
            JumpItemMode::Names => Some(ItemTypeQuery::ByName(self.name.clone())),
            JumpItemMode::Types => Some(ItemTypeQuery::ByType(self.item_type)),
            JumpItemMode::TileTypes => None,
            JumpItemMode::Properties => Some(ItemTypeQuery::ByProperties(self.properties)),
        }
    }

    /// The result list ids, in id order. Tile Types always yields
    /// the empty list (the "No matches" placeholder), as the
    /// original refresh has no branch for it.
    pub fn result_ids(&self, items: &ItemDatabase) -> Vec<u16> {
        match self.query() {
            Some(query) => search_item_types(items, &query, self.only_pickupables)
                .into_iter()
                .map(|item| item.id)
                .collect(),
            None => Vec::new(),
        }
    }

    /// Whether OK is enabled (`okButton->Enable(foundSearchResults
    /// || selection == SearchMode::TileTypes)`).
    pub fn ok_enabled(&self, found: bool) -> bool {
        found || self.mode == JumpItemMode::TileTypes
    }
}

/// Where `setSearchMode` moves keyboard focus: the item-id spin
/// (with its text selected) or the name field; other modes leave
/// focus where it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FindItemFocus {
    ItemId,
    Name,
}

/// What `OnClickOK` decided. The list box always reports an item
/// count of at least 1 (the "No matches"/"Please enter" placeholder
/// row), so outside Tile Types mode OK reaches `GetSelectedBrush`
/// even with no matches — it returns null there and the dialog
/// simply stays open. Tile Types mode closes with no result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FindItemOkOutcome {
    StayOpen,
    Closed {
        /// `getResultID()` after the click (0 in Tile Types mode).
        result_id: u16,
        /// The raw brush `OnClickOK` itself selects
        /// (`g_gui.SelectBrush(brush, TILESET_RAW)`), which it
        /// skips when the dialog was opened `onSelection`.
        select_raw: Option<u16>,
    },
}

/// The `FindItemDialog` state: inputs, the result list from the
/// last `RefreshContentsInternal`, its selection, OK enablement,
/// the pending 800 ms name-input timer and the result fields.
/// The GUI drives it from an egui window; the decisions are the
/// dialog's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FindItemDialogState {
    pub search: JumpItemSearch,
    pub on_selection: bool,
    pub results: Vec<u16>,
    pub selected: Option<usize>,
    pub ok_enabled: bool,
    /// The one-shot name timer is running. Only typing (re)starts
    /// it and only its firing stops it: an immediate refresh from
    /// a mode/type/property/id change does not cancel it, so it
    /// can fire later and refresh again, resetting the selection
    /// to the first row.
    pub timer_pending: bool,
    /// `resultId`/`resultBrush`, set only by a closing OK.
    pub result_id: u16,
    pub result_brush: Option<u16>,
}

impl FindItemDialogState {
    /// Dialog size and the result list's minimum size.
    pub const SIZE: (i32, i32) = (800, 600);
    pub const LIST_MIN_SIZE: (i32, i32) = (230, 512);
    /// The name-input idle delay (`inputTimer.Start(800, true)`).
    pub const INPUT_TIMER_MS: u64 = 800;

    /// The constructor: Item IDs mode, spin at 100, only the
    /// item-id control enabled, properties disabled (the
    /// Pickupable checkbox preset under `only_pickupables`), and
    /// an immediate refresh. Callers then `set_search_mode` to
    /// their saved mode.
    pub fn new(items: &ItemDatabase, only_pickupables: bool, on_selection: bool) -> Self {
        let search = if only_pickupables {
            JumpItemSearch::only_pickupables(JumpItemMode::ItemIds)
        } else {
            JumpItemSearch::new(JumpItemMode::ItemIds)
        };
        let mut state = Self {
            search,
            on_selection,
            results: Vec::new(),
            selected: None,
            ok_enabled: false,
            timer_pending: false,
            result_id: 0,
            result_brush: None,
        };
        state.refresh(items);
        state
    }

    /// `getSearchMode` / `getSearchTileType`.
    pub fn search_mode(&self) -> JumpItemMode {
        self.search.mode
    }

    pub fn search_tile_type(&self) -> TileSearchType {
        self.search.tile_type
    }

    /// Control enablement from `setSearchMode`/`EnableProperties`:
    /// only the active mode's controls are enabled, and the
    /// Pickupable checkbox additionally stays disabled under
    /// `onlyPickupables`.
    pub fn item_id_enabled(&self) -> bool {
        self.search.mode == JumpItemMode::ItemIds
    }

    pub fn name_enabled(&self) -> bool {
        self.search.mode == JumpItemMode::Names
    }

    pub fn types_enabled(&self) -> bool {
        self.search.mode == JumpItemMode::Types
    }

    pub fn tile_types_enabled(&self) -> bool {
        self.search.mode == JumpItemMode::TileTypes
    }

    pub fn properties_enabled(&self) -> bool {
        self.search.mode == JumpItemMode::Properties
    }

    pub fn pickupable_enabled(&self) -> bool {
        !self.search.only_pickupables && self.properties_enabled()
    }

    /// `setSearchMode`: switch mode, refresh, and report where
    /// focus moves. A pending name timer survives the switch.
    pub fn set_search_mode(
        &mut self,
        mode: JumpItemMode,
        items: &ItemDatabase,
    ) -> Option<FindItemFocus> {
        self.search.mode = mode;
        self.refresh(items);
        match mode {
            JumpItemMode::ItemIds => Some(FindItemFocus::ItemId),
            JumpItemMode::Names => Some(FindItemFocus::Name),
            _ => None,
        }
    }

    /// `RefreshContentsInternal`: rebuild the list (Tile Types
    /// lists nothing), select the first row when anything was
    /// found (else the "No matches for your search." placeholder
    /// shows) and enable OK on found results or Tile Types mode.
    pub fn refresh(&mut self, items: &ItemDatabase) {
        self.results = self.search.result_ids(items);
        self.ok_enabled = self.search.ok_enabled(!self.results.is_empty());
        self.selected = (!self.results.is_empty()).then_some(0);
    }

    /// `OnText`: (re)start the one-shot 800 ms timer; the list
    /// keeps showing the previous results until it fires, and OK
    /// in the meantime picks from that stale list.
    pub fn name_edited(&mut self) {
        self.timer_pending = true;
    }

    /// `OnInputTimer`: refresh once, in whatever mode the dialog
    /// is in by then.
    pub fn timer_fired(&mut self, items: &ItemDatabase) {
        if self.timer_pending {
            self.timer_pending = false;
            self.refresh(items);
        }
    }

    /// Selecting a result row; an out-of-range index clears the
    /// selection instead of keeping the stale index wx retains
    /// (whose `GetSelectedBrush` would index past the list).
    pub fn select(&mut self, index: Option<usize>) {
        self.selected = index.filter(|index| *index < self.results.len());
    }

    /// `GetSelectedBrush`: `None` on the placeholder row or with
    /// no selection.
    pub fn selected_brush(&self) -> Option<u16> {
        self.selected
            .and_then(|index| self.results.get(index).copied())
    }

    /// `OnClickOK`: Tile Types mode closes with no result; a
    /// selected brush closes with it (selecting it as the raw
    /// brush unless `on_selection`); no brush leaves the dialog
    /// open and the result fields untouched.
    pub fn click_ok(&mut self) -> FindItemOkOutcome {
        if self.tile_types_enabled() {
            self.result_brush = None;
            self.result_id = 0;
            return FindItemOkOutcome::Closed {
                result_id: 0,
                select_raw: None,
            };
        }
        match self.selected_brush() {
            Some(id) => {
                self.result_brush = Some(id);
                self.result_id = id;
                FindItemOkOutcome::Closed {
                    result_id: id,
                    select_raw: (!self.on_selection).then_some(id),
                }
            }
            None => FindItemOkOutcome::StayOpen,
        }
    }

    /// `OnClickCancel`: closes with the result fields as they
    /// were (0/None unless an earlier OK set them, which a modal
    /// dialog never survives to see).
    pub fn click_cancel(&mut self) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str) -> JumpBrushEntry {
        JumpBrushEntry::new(
            name,
            JumpBrushTarget::Materials {
                kind: JumpBrushKind::Ground,
                name: name.to_owned(),
            },
        )
    }

    fn items() -> ItemDatabase {
        // Types 100/200 have raw brushes, 300 does not; 200 is a
        // container for the Types mode.
        let mut appearances = rme_data::Appearances::default();
        appearances.objects = [100, 200, 300]
            .into_iter()
            .map(|id| rme_data::Appearance {
                id,
                flags: Some(rme_data::appearances::AppearanceFlags::default()),
                ..rme_data::Appearance::default()
            })
            .collect();
        let mut database = ItemDatabase::from_appearances(&appearances);
        let entries = rme_data::parse_items_xml(
            br#"<items>
              <item id="100" name="grass tuft"/>
              <item id="200" name="grasshopper">
                <attribute key="type" value="container"/>
              </item>
              <item id="300" name="stone"/>
            </items>"#,
        )
        .expect("items.xml");
        database.apply_items_xml(&entries).expect("overlay");
        database.mark_raw_ranges(&[(100, 200)]);
        database
    }

    #[test]
    fn brush_search_needs_two_characters_and_orders_non_raw_first() {
        let brushes = vec![entry("grass"), entry("Grass Wall"), entry("stone")];
        let database = items();
        assert_eq!(
            search_jump_brushes(&brushes, &database, "g"),
            JumpBrushResults::Prompt
        );
        assert_eq!(
            search_jump_brushes(&brushes, &database, ""),
            JumpBrushResults::Prompt
        );
        let results = search_jump_brushes(&brushes, &database, "GRASS");
        let names: Vec<&str> = results
            .entries()
            .iter()
            .map(|entry| entry.name.as_str())
            .collect();
        // Multimap byte order puts "Grass Wall" before "grass";
        // raw brushes (id order) list after every non-raw hit.
        assert_eq!(
            names,
            [
                "Grass Wall",
                "grass",
                "100 - grass tuft",
                "200 - grasshopper"
            ]
        );
        assert_eq!(
            results.entries()[2].target,
            JumpBrushTarget::Raw(100),
            "raw target carries the item id"
        );
        assert_eq!(
            search_jump_brushes(&brushes, &database, "zz"),
            JumpBrushResults::NoMatches
        );
        assert_eq!(
            JumpBrushResults::Prompt.placeholder(),
            Some("Please enter your search string.")
        );
        assert_eq!(
            JumpBrushResults::NoMatches.placeholder(),
            Some("No matches for your search.")
        );
    }

    #[test]
    fn brush_ok_picks_selection_first_row_or_immediate_search() {
        let brushes = vec![entry("grass"), entry("grass wall")];
        let database = items();
        let results = search_jump_brushes(&brushes, &database, "grass");
        // Selection wins; no selection picks the first row.
        assert_eq!(
            jump_brush_ok_result(&results, Some(1), &brushes, &database, "grass")
                .map(|entry| entry.name),
            Some("grass wall".to_owned())
        );
        assert_eq!(
            jump_brush_ok_result(&results, None, &brushes, &database, "grass")
                .map(|entry| entry.name),
            Some("grass".to_owned())
        );
        // Placeholder showing (refresh pending): immediate search,
        // first non-raw hit before any raw hit.
        assert_eq!(
            jump_brush_ok_result(
                &JumpBrushResults::Prompt,
                None,
                &brushes,
                &database,
                "grass"
            )
            .map(|entry| entry.name),
            Some("grass".to_owned())
        );
        // Raw-only hit, and no hit at all (dialog still closes).
        assert_eq!(
            jump_brush_ok_result(
                &JumpBrushResults::NoMatches,
                None,
                &brushes,
                &database,
                "tuft"
            )
            .map(|entry| entry.target),
            Some(JumpBrushTarget::Raw(100))
        );
        assert_eq!(
            jump_brush_ok_result(&JumpBrushResults::Prompt, None, &brushes, &database, "zz"),
            None
        );
        assert_eq!(
            jump_brush_ok_result(&JumpBrushResults::Prompt, None, &brushes, &database, "g"),
            None
        );
    }

    #[test]
    fn list_navigation_clamps_and_starts_at_first_row() {
        assert_eq!(jump_list_move(None, 5, 1), Some(0));
        assert_eq!(jump_list_move(None, 5, -1), Some(0));
        assert_eq!(jump_list_move(Some(2), 5, 1), Some(3));
        assert_eq!(jump_list_move(Some(2), 5, -1), Some(1));
        assert_eq!(jump_list_move(Some(0), 5, -1), Some(0));
        assert_eq!(jump_list_move(Some(4), 5, 1), Some(4));
        // Page moves clamp instead of the original's negative
        // selection near the top.
        assert_eq!(jump_list_move(Some(1), 50, -13), Some(0));
        assert_eq!(jump_list_move(Some(45), 50, 13), Some(49));
        assert_eq!(jump_list_move(Some(0), 0, 1), None);
        assert_eq!(jump_list_page_amount(400), 13);
        assert_eq!(jump_list_page_amount(0), 1);
    }

    #[test]
    fn builtin_brushes_carry_original_names() {
        let builtins = builtin_jump_brushes();
        assert_eq!(builtins.len(), 18);
        let names: Vec<&str> = builtins.iter().map(|entry| entry.name.as_str()).collect();
        for expected in [
            "Optional Border Tool",
            "Eraser",
            "SpawnMonster Brush",
            "Spawn Npc Brush",
            "Normal door brush",
            "House Brush",
            "PZ brush (0x01)",
            "Zone Brush",
        ] {
            assert!(names.contains(&expected), "{expected} in {names:?}");
        }
    }

    #[test]
    fn item_mode_setting_roundtrip_and_fallback() {
        for mode in JumpItemMode::ALL {
            assert_eq!(JumpItemMode::from_setting(mode.as_setting()), mode);
        }
        assert_eq!(JumpItemMode::from_setting(99), JumpItemMode::ItemIds);
        assert_eq!(JumpItemMode::from_setting(-1), JumpItemMode::ItemIds);
        assert_eq!(JumpItemMode::Names.label(), "Find by Name");
    }

    #[test]
    fn item_search_modes_and_ok_enablement() {
        let database = items();
        // Item IDs: spin default 100 finds the raw type.
        let mut search = JumpItemSearch::new(JumpItemMode::ItemIds);
        assert_eq!(search.item_id, 100);
        assert_eq!(search.result_ids(&database), [100]);
        assert!(search.ok_enabled(true));
        search.item_id = 300;
        // 300 has no raw brush, so it is never offered.
        assert!(search.result_ids(&database).is_empty());
        assert!(!search.ok_enabled(false));

        // Names: two characters minimum, raw brush name substring.
        search.mode = JumpItemMode::Names;
        search.name = "g".to_owned();
        assert!(search.result_ids(&database).is_empty());
        search.name = "GRASS".to_owned();
        assert_eq!(search.result_ids(&database), [100, 200]);

        // Tile Types: no list, but OK always enabled and selects
        // nothing (the caller still saves the mode).
        search.mode = JumpItemMode::TileTypes;
        assert!(search.result_ids(&database).is_empty());
        assert!(search.ok_enabled(false));

        // Properties: nothing ticked matches nothing.
        search.mode = JumpItemMode::Properties;
        assert!(search.result_ids(&database).is_empty());
        assert!(!search.ok_enabled(false));
    }

    #[test]
    fn item_type_mode_matches_complex_kind() {
        let mut search = JumpItemSearch::new(JumpItemMode::Types);
        search.item_type = ItemTypeSearch::Container;
        let database = items();
        assert_eq!(search.result_ids(&database), [200]);
    }

    #[test]
    fn only_pickupables_filters_every_mode() {
        // 100 is pickupable (appearances `take` flag), 200 is not;
        // both have raw brushes and match the name/type queries.
        let mut appearances = rme_data::Appearances::default();
        appearances.objects = [100, 200]
            .into_iter()
            .map(|id| {
                let flags = rme_data::appearances::AppearanceFlags {
                    take: id == 100,
                    ..Default::default()
                };
                rme_data::Appearance {
                    id,
                    flags: Some(flags),
                    ..rme_data::Appearance::default()
                }
            })
            .collect();
        let mut database = ItemDatabase::from_appearances(&appearances);
        let entries = rme_data::parse_items_xml(
            br#"<items>
              <item id="100" name="grass tuft">
                <attribute key="type" value="container"/>
              </item>
              <item id="200" name="grasshopper">
                <attribute key="type" value="container"/>
              </item>
            </items>"#,
        )
        .expect("items.xml");
        database.apply_items_xml(&entries).expect("overlay");
        database.mark_raw_ranges(&[(100, 200)]);

        // Unrestricted: both types offered.
        let mut search = JumpItemSearch::new(JumpItemMode::Names);
        search.name = "grass".to_owned();
        assert_eq!(search.result_ids(&database), [100, 200]);

        // Only-pickupables: id, name and type lists drop 200, and
        // the Pickupable checkbox starts ticked so Properties mode
        // (which forgets the flag in the original) filters too.
        let mut search = JumpItemSearch::only_pickupables(JumpItemMode::Names);
        assert!(search.properties.pickupable);
        search.name = "grass".to_owned();
        assert_eq!(search.result_ids(&database), [100]);
        search.mode = JumpItemMode::ItemIds;
        search.item_id = 200;
        assert!(search.result_ids(&database).is_empty());
        search.mode = JumpItemMode::Types;
        search.item_type = ItemTypeSearch::Container;
        assert_eq!(search.result_ids(&database), [100]);
        search.mode = JumpItemMode::Properties;
        assert_eq!(search.result_ids(&database), [100]);
    }

    #[test]
    fn dialog_state_lifecycle_timer_and_ok_quirks() {
        let database = items();
        // Constructor: Item IDs mode, spin 100, immediate refresh
        // selects the first (only) row and enables OK; only the
        // item-id control is enabled.
        let mut dialog = FindItemDialogState::new(&database, false, false);
        assert_eq!(dialog.search_mode(), JumpItemMode::ItemIds);
        assert_eq!(dialog.results, [100]);
        assert_eq!(dialog.selected, Some(0));
        assert!(dialog.ok_enabled);
        assert!(dialog.item_id_enabled());
        assert!(!dialog.name_enabled());
        assert!(!dialog.properties_enabled());
        assert!(!dialog.pickupable_enabled());

        // Names mode focuses the name field; typing only starts
        // the timer, so the stale list (and its OK) survives
        // until it fires.
        assert_eq!(
            dialog.set_search_mode(JumpItemMode::Names, &database),
            Some(FindItemFocus::Name)
        );
        assert!(dialog.results.is_empty());
        assert!(!dialog.ok_enabled);
        dialog.search.name = "grass".to_owned();
        dialog.name_edited();
        assert!(dialog.timer_pending);
        assert!(dialog.results.is_empty(), "no refresh before the timer");
        // OK with no brush stays open and sets no result (the
        // placeholder row makes the item count nonzero).
        assert_eq!(dialog.click_ok(), FindItemOkOutcome::StayOpen);
        assert_eq!(dialog.result_id, 0);
        dialog.timer_fired(&database);
        assert!(!dialog.timer_pending);
        assert_eq!(dialog.results, [100, 200]);
        assert_eq!(dialog.selected, Some(0));

        // A mode switch does not cancel a pending name timer:
        // it fires in the new mode and resets the selection.
        dialog.search.name = "tuft".to_owned();
        dialog.name_edited();
        assert_eq!(dialog.set_search_mode(JumpItemMode::Types, &database), None);
        assert!(dialog.timer_pending);
        dialog.search.item_type = ItemTypeSearch::Container;
        dialog.refresh(&database);
        assert_eq!(dialog.results, [200]);
        dialog.select(Some(0));
        dialog.timer_fired(&database);
        assert_eq!(dialog.results, [200], "timer refreshes Types mode");
        assert_eq!(dialog.selected, Some(0));

        // OK picks the selected brush and, onSelection being
        // false, selects it as the raw brush.
        assert_eq!(
            dialog.click_ok(),
            FindItemOkOutcome::Closed {
                result_id: 200,
                select_raw: Some(200),
            }
        );
        assert_eq!(dialog.result_brush, Some(200));

        // onSelection dialogs report the pick without selecting.
        let mut dialog = FindItemDialogState::new(&database, false, true);
        assert_eq!(
            dialog.click_ok(),
            FindItemOkOutcome::Closed {
                result_id: 100,
                select_raw: None,
            }
        );

        // Tile Types: no list, OK enabled, closes with no result
        // even though a tile type is chosen.
        let mut dialog = FindItemDialogState::new(&database, false, false);
        dialog.set_search_mode(JumpItemMode::TileTypes, &database);
        dialog.search.tile_type = TileSearchType::NoLogout;
        dialog.refresh(&database);
        assert!(dialog.results.is_empty());
        assert!(dialog.ok_enabled);
        assert_eq!(dialog.search_tile_type(), TileSearchType::NoLogout);
        assert_eq!(
            dialog.click_ok(),
            FindItemOkOutcome::Closed {
                result_id: 0,
                select_raw: None,
            }
        );

        // Only-pickupables: Pickupable preset but never enabled,
        // and Properties mode lists through it immediately.
        let mut dialog = FindItemDialogState::new(&database, true, false);
        assert!(dialog.search.properties.pickupable);
        dialog.set_search_mode(JumpItemMode::Properties, &database);
        assert!(dialog.properties_enabled());
        assert!(!dialog.pickupable_enabled());
    }

    #[test]
    fn dialog_never_offers_types_below_min_id() {
        // A raw brush below getMinID() (populateRawBrushes scans
        // from 0) is outside every FindItemDialog scan.
        let mut appearances = rme_data::Appearances::default();
        appearances.objects = [50, 100]
            .into_iter()
            .map(|id| rme_data::Appearance {
                id,
                flags: Some(rme_data::appearances::AppearanceFlags::default()),
                ..rme_data::Appearance::default()
            })
            .collect();
        let mut database = ItemDatabase::from_appearances(&appearances);
        let entries = rme_data::parse_items_xml(
            br#"<items>
              <item id="50" name="grass low"/>
              <item id="100" name="grass tuft"/>
            </items>"#,
        )
        .expect("items.xml");
        database.apply_items_xml(&entries).expect("overlay");
        database.mark_raw_ranges(&[(50, 100)]);
        let mut search = JumpItemSearch::new(JumpItemMode::Names);
        search.name = "grass".to_owned();
        assert_eq!(search.result_ids(&database), [100]);
        search.mode = JumpItemMode::ItemIds;
        search.item_id = 50;
        assert!(search.result_ids(&database).is_empty());
    }
}
