//! Find item / replace items: the headless core of the original
//! `find_item_window` (the item-type picker), `replace_items_window`
//! and the map searches in `main_menubar` (`OnSearchForItem`,
//! `OnSearchForItemOnSelection`, `OnReplaceItems[OnSelection]`,
//! `OnSearchForMonster`, `SearchItems` behind Find on Map/Selection,
//! `SearchDuplicatedItems`, `SearchWallsUponWalls`) that feed
//! `result_window`, plus that window's text export.
//!
//! Semantics ported from the C++ original:
//! - traversal is `foreach_ItemOnMap`: every tile (or only selected
//!   tiles), ground first, then the tile items in storage order, and
//!   after each top-level item the breadth-first walk of its container
//!   contents before the next top-level item. The ground's own
//!   contents are not walked, as in the original.
//! - find-by-id reports one hit per matching item instance, ground
//!   and container contents included; the tile-type search reports
//!   one hit per matching non-house tile that carries at least one
//!   item (the original only ever calls its finder for items, so a
//!   flagged but empty tile is not found).
//! - the type picker (`FindItemDialog::RefreshContentsInternal`)
//!   searches the item database by id, by name (substring of the raw
//!   brush name, at least two characters), by complex-item type or by
//!   property checkboxes; only types with a raw brush are offered.
//! - replace takes a list of `from -> to` rules (`ReplacingItem`):
//!   a rule is rejected when either id is 0, both ids are equal, or
//!   another rule already replaces the same id (`CanAdd`). Rules run
//!   sequentially, each as its own undoable action (the original
//!   creates one batch per rule), so a later rule also sees items an
//!   earlier rule produced. The slot an item sits in never changes:
//!   replacing the ground id keeps the new item as the ground.
//! - `transformItem`: the item keeps its attributes; container
//!   contents survive only when the new type is a container, and the
//!   subtype (count/charges) carries over only when the new type has
//!   one. Both need the item database; without it everything is kept.
//!
//! Deliberate deviations, all fixing original bugs:
//! - the original replace silently skips items inside containers and
//!   all but the last match on a tile (`Tile::getIndexOf` only knows
//!   ground/top-level items, and each match commits a fresh copy of
//!   the original tile, so the swaps overwrite each other), while
//!   still counting them in the total. Here every match is replaced
//!   and counted.
//! - the result limit (`Config::REPLACE_SIZE`, default 500) is
//!   reported as truncated only when a further match exists; the
//!   original warns whenever the count merely reaches the limit, and
//!   its two finders disagree on limit 0 (unlimited for replace, no
//!   results for search). Here 0 means unlimited for both.
//! - tiles are visited in `Position` order (z, y, x) instead of the
//!   original quadtree order, so result lists are deterministic.

use std::collections::VecDeque;

use rme_core::{Item, ItemAttribute, Map, Position, Tile, TileFlags};
use rme_data::{ItemDatabase, ItemHook, ItemType};

use crate::{Action, ActionBuilder, ActionKind, Selection};

/// `Config::REPLACE_SIZE` default: cap on find results and on the
/// items one replace rule touches. 0 means unlimited.
pub const DEFAULT_SEARCH_LIMIT: usize = 500;

/// Which tiles a search/replace covers: the whole map
/// (`OnSearchForItem` / `OnReplaceItems`) or the current selection
/// (`OnSearchForItemOnSelection` / `OnReplaceItemsOnSelection`).
#[derive(Debug, Clone, Copy)]
pub enum SearchScope<'a> {
    WholeMap,
    Selection(&'a Selection),
}

impl SearchScope<'_> {
    fn contains(&self, position: Position) -> bool {
        match self {
            Self::WholeMap => true,
            Self::Selection(selection) => selection.contains(position),
        }
    }
}

/// Where a found item sits on its tile: the ground slot, or a path of
/// indexes — the first into `Tile::items`, the rest into container
/// contents (`Item::children`).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ItemPath {
    Ground,
    Items(Vec<usize>),
}

impl ItemPath {
    /// Short label for result lists, e.g. `ground`, `item 2`,
    /// `item 0 > 1` for a container child.
    pub fn label(&self) -> String {
        match self {
            Self::Ground => "ground".to_owned(),
            Self::Items(path) => {
                let parts: Vec<String> = path.iter().map(usize::to_string).collect();
                format!("item {}", parts.join(" > "))
            }
        }
    }

    fn resolve<'a>(&self, tile: &'a Tile) -> Option<&'a Item> {
        match self {
            Self::Ground => tile.ground.as_ref(),
            Self::Items(path) => {
                let (first, rest) = path.split_first()?;
                let mut item = tile.items.get(*first)?;
                for index in rest {
                    item = item.children.get(*index)?;
                }
                Some(item)
            }
        }
    }

    fn resolve_mut<'a>(&self, tile: &'a mut Tile) -> Option<&'a mut Item> {
        match self {
            Self::Ground => tile.ground.as_mut(),
            Self::Items(path) => {
                let (first, rest) = path.split_first()?;
                let mut item = tile.items.get_mut(*first)?;
                for index in rest {
                    item = item.children.get_mut(*index)?;
                }
                Some(item)
            }
        }
    }
}

/// One item instance found on the map.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemHit {
    pub position: Position,
    pub path: ItemPath,
    pub id: u16,
}

/// The outcome of a capped search: the hits kept, and whether more
/// matches existed past the limit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchResults<T> {
    pub hits: Vec<T>,
    pub truncated: bool,
}

impl<T> Default for SearchResults<T> {
    fn default() -> Self {
        Self {
            hits: Vec::new(),
            truncated: false,
        }
    }
}

/// Visits every item instance in `foreach_ItemOnMap` order, calling
/// `visit(position, path, item)`; returning `false` stops the walk.
fn walk_items(
    map: &Map,
    scope: SearchScope<'_>,
    visit: &mut dyn FnMut(Position, &ItemPath, &Item) -> bool,
) {
    for (position, tile) in &map.tiles {
        if scope.contains(*position) && !walk_tile_items(*position, tile, visit) {
            return;
        }
    }
}

/// One tile's share of [`walk_items`]; `false` stops the walk.
fn walk_tile_items(
    position: Position,
    tile: &Tile,
    visit: &mut dyn FnMut(Position, &ItemPath, &Item) -> bool,
) -> bool {
    if let Some(ground) = &tile.ground {
        if !visit(position, &ItemPath::Ground, ground) {
            return false;
        }
    }
    for (index, item) in tile.items.iter().enumerate() {
        let path = ItemPath::Items(vec![index]);
        if !visit(position, &path, item) {
            return false;
        }
        // Breadth-first over this item's contents, like the
        // container queue in `foreach_ItemOnMap`.
        let mut queue: VecDeque<(Vec<usize>, &Item)> = VecDeque::from([(vec![index], item)]);
        while let Some((parent_path, parent)) = queue.pop_front() {
            for (child_index, child) in parent.children.iter().enumerate() {
                let mut child_path = parent_path.clone();
                child_path.push(child_index);
                if !visit(position, &ItemPath::Items(child_path.clone()), child) {
                    return false;
                }
                queue.push_back((child_path, child));
            }
        }
    }
    true
}

/// `OnSearchForItem`'s finder: every instance of `item_id` in scope,
/// ground and container contents included, capped at `limit`
/// (0 = unlimited).
pub fn find_items(
    map: &Map,
    item_id: u16,
    scope: SearchScope<'_>,
    limit: usize,
) -> SearchResults<ItemHit> {
    let mut results = SearchResults::default();
    walk_items(map, scope, &mut |position, path, item| {
        if item.id != item_id {
            return true;
        }
        if limit > 0 && results.hits.len() >= limit {
            results.truncated = true;
            return false;
        }
        results.hits.push(ItemHit {
            position,
            path: path.clone(),
            id: item.id,
        });
        true
    });
    results
}

/// `FindItemDialog::SearchTileType`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TileSearchType {
    ProtectionZone,
    PlayerVsPlayer,
    NoPlayerVsPlayer,
    NoLogout,
}

impl TileSearchType {
    pub const ALL: [Self; 4] = [
        Self::ProtectionZone,
        Self::PlayerVsPlayer,
        Self::NoPlayerVsPlayer,
        Self::NoLogout,
    ];

    /// The label the original result window shows for a hit.
    pub fn label(self) -> &'static str {
        match self {
            Self::ProtectionZone => "PZ",
            Self::PlayerVsPlayer => "PVP",
            Self::NoPlayerVsPlayer => "No PVP",
            Self::NoLogout => "No Logout",
        }
    }

    fn flag(self) -> TileFlags {
        match self {
            Self::ProtectionZone => TileFlags::PROTECTION_ZONE,
            Self::PlayerVsPlayer => TileFlags::PVP_ZONE,
            Self::NoPlayerVsPlayer => TileFlags::NO_PVP,
            Self::NoLogout => TileFlags::NO_LOGOUT,
        }
    }
}

/// The tile-type branch of `OnSearchForItem`: positions of non-house
/// tiles carrying the flag, in scope, capped at `limit`. A tile with
/// no ground and no items is skipped, as in the original.
pub fn find_tiles_by_type(
    map: &Map,
    tile_type: TileSearchType,
    scope: SearchScope<'_>,
    limit: usize,
) -> SearchResults<Position> {
    let mut results = SearchResults::default();
    for (position, tile) in &map.tiles {
        if !scope.contains(*position)
            || tile.house_id.is_some_and(|house_id| house_id != 0)
            || !tile.flags.contains(tile_type.flag())
            || (tile.ground.is_none() && tile.items.is_empty())
        {
            continue;
        }
        if limit > 0 && results.hits.len() >= limit {
            results.truncated = true;
            break;
        }
        results.hits.push(*position);
    }
    results
}

/// `FindItemDialog::SearchItemType`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemTypeSearch {
    Depot,
    Mailbox,
    TrashHolder,
    Container,
    Door,
    MagicField,
    Teleport,
    Bed,
    Key,
}

impl ItemTypeSearch {
    pub const ALL: [Self; 9] = [
        Self::Depot,
        Self::Mailbox,
        Self::TrashHolder,
        Self::Container,
        Self::Door,
        Self::MagicField,
        Self::Teleport,
        Self::Bed,
        Self::Key,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Depot => "Depot",
            Self::Mailbox => "Mailbox",
            Self::TrashHolder => "Trash Holder",
            Self::Container => "Container",
            Self::Door => "Door",
            Self::MagicField => "Magic Field",
            Self::Teleport => "Teleport",
            Self::Bed => "Bed",
            Self::Key => "Key",
        }
    }

    fn matches(self, item: &ItemType) -> bool {
        match self {
            Self::Depot => item.is_depot(),
            Self::Mailbox => item.is_mailbox(),
            Self::TrashHolder => item.is_trash_holder(),
            Self::Container => item.is_container(),
            Self::Door => item.is_door(),
            Self::MagicField => item.is_magic_field(),
            Self::Teleport => item.is_teleport(),
            Self::Bed => item.is_bed(),
            Self::Key => item.is_key(),
        }
    }
}

/// The property checkboxes of `FindItemDialog` (Properties mode).
/// A type must carry every ticked property; none ticked matches
/// nothing, as in the original.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ItemPropertyFilter {
    pub unpassable: bool,
    pub unmovable: bool,
    pub block_missiles: bool,
    pub block_pathfinder: bool,
    pub readable: bool,
    pub writeable: bool,
    pub pickupable: bool,
    pub stackable: bool,
    pub rotatable: bool,
    pub hangable: bool,
    pub hook_east: bool,
    pub hook_south: bool,
    pub has_elevation: bool,
    pub ignore_look: bool,
    pub floor_change: bool,
}

impl ItemPropertyFilter {
    pub fn any(&self) -> bool {
        *self != Self::default()
    }

    fn matches(&self, item: &ItemType) -> bool {
        (!self.unpassable || item.unpassable)
            && (!self.unmovable || !item.moveable)
            && (!self.block_missiles || item.block_missiles)
            && (!self.block_pathfinder || item.block_pathfinder)
            && (!self.readable || item.can_read_text)
            && (!self.writeable || item.can_write_text)
            && (!self.pickupable || item.pickupable)
            && (!self.stackable || item.stackable)
            && (!self.rotatable || item.rotable)
            && (!self.hangable || item.hangable)
            && (!self.hook_east || item.hook_east || item.hook == ItemHook::East)
            && (!self.hook_south || item.hook_south || item.hook == ItemHook::South)
            && (!self.has_elevation || item.has_elevation)
            && (!self.ignore_look || item.ignore_look)
            && (!self.floor_change || item.is_floor_change())
    }
}

/// One `FindItemDialog` search mode over the item database. The
/// fifth original mode, TileTypes, searches the map instead
/// ([`find_tiles_by_type`]) and has no type list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ItemTypeQuery {
    ById(u16),
    ByName(String),
    ByType(ItemTypeSearch),
    ByProperties(ItemPropertyFilter),
}

/// Whether the picker offers `item` for `query`
/// (`RefreshContentsInternal`): the type must exist, sit in the
/// scanned `getMinID()..=getMaxID()` range (100.. — a raw brush on
/// a lower id, which `populateRawBrushes` creates from id 0, is
/// never offered here) and have a raw brush, and — except in
/// Properties mode, where the original forgets the check —
/// satisfy `only_pickupable`.
pub fn item_type_matches(item: &ItemType, query: &ItemTypeQuery, only_pickupable: bool) -> bool {
    if item.id < 100 || !item.has_raw {
        return false;
    }
    match query {
        ItemTypeQuery::ById(id) => item.id == *id && (!only_pickupable || item.pickupable),
        ItemTypeQuery::ByName(name) => {
            let needle = name.to_ascii_lowercase();
            needle.len() >= 2
                && (!only_pickupable || item.pickupable)
                && item.raw_brush_name().to_ascii_lowercase().contains(&needle)
        }
        ItemTypeQuery::ByType(kind) => kind.matches(item) && (!only_pickupable || item.pickupable),
        ItemTypeQuery::ByProperties(filter) => filter.any() && filter.matches(item),
    }
}

/// The picker's result list, in id order.
pub fn search_item_types<'a>(
    database: &'a ItemDatabase,
    query: &ItemTypeQuery,
    only_pickupable: bool,
) -> Vec<&'a ItemType> {
    database
        .iter()
        .filter(|item| item_type_matches(item, query, only_pickupable))
        .collect()
}

/// One replace rule (`ReplacingItem` without its progress fields).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReplaceRule {
    pub from: u16,
    pub to: u16,
}

/// `ReplaceItemsListBox::CanAdd`: both ids non-zero and different,
/// and no existing rule replaces the same id.
pub fn can_add_rule(rules: &[ReplaceRule], from: u16, to: u16) -> bool {
    from != 0 && to != 0 && from != to && rules.iter().all(|rule| rule.from != from)
}

/// One row of the replace list (`ReplacingItem`): the rule plus the
/// progress the dialog stamps on it after execution. Equality is by
/// rule only, as in the original `operator==`, so
/// `MarkAsComplete` finds the first row with the same ids whatever
/// its total/complete state.
#[derive(Debug, Clone, Copy)]
pub struct ReplacingItem {
    pub rule: ReplaceRule,
    pub total: u32,
    pub complete: bool,
}

impl ReplacingItem {
    pub fn new(rule: ReplaceRule) -> Self {
        Self {
            rule,
            total: 0,
            complete: false,
        }
    }

    /// The row text `OnDrawItem` prints beside the sprites.
    pub fn label(&self) -> String {
        format!("Replace: {} With: {}", self.rule.from, self.rule.to)
    }

    /// The `Total: %d` text shown once the row is complete.
    pub fn total_label(&self) -> String {
        format!("Total: {}", self.total)
    }
}

impl PartialEq for ReplacingItem {
    fn eq(&self, other: &Self) -> bool {
        self.rule == other.rule
    }
}

impl Eq for ReplacingItem {}

/// `ReplaceItemsListBox::OnMeasureItem`: every row is 40 px tall.
pub const REPLACE_ROW_HEIGHT: i32 = 40;

/// Where `ReplaceItemsListBox::OnDrawItem` paints one row, in
/// dialog coordinates. The whole row — text included — is drawn
/// only when both item sprites exist; the complete marker's x is
/// `rect.GetWidth() - 100` in the original, not offset by the
/// rect's own x, so it shifts left on an indented row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReplaceRowDraw {
    pub from_sprite: (i32, i32),
    pub arrow: (i32, i32),
    pub to_sprite: (i32, i32),
    pub label: (i32, i32),
    /// `(total text, flag bitmap)` once the row is complete.
    pub complete: Option<((i32, i32), (i32, i32))>,
}

/// The replace rule list (`ReplaceItemsListBox`, single selection).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReplaceItemsList {
    items: Vec<ReplacingItem>,
    selection: Option<usize>,
}

impl ReplaceItemsList {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn items(&self) -> &[ReplacingItem] {
        &self.items
    }

    pub fn count(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn selection(&self) -> Option<usize> {
        self.selection
    }

    /// Selecting a row (`wxEVT_COMMAND_LISTBOX_SELECTED`); an
    /// out-of-range index clears the selection instead of keeping
    /// the stale index wx would retain.
    pub fn select(&mut self, index: Option<usize>) {
        self.selection = index.filter(|index| *index < self.items.len());
    }

    /// `CanAdd` against the rows already listed.
    pub fn can_add(&self, from: u16, to: u16) -> bool {
        can_add_rule(
            &self.items.iter().map(|item| item.rule).collect::<Vec<_>>(),
            from,
            to,
        )
    }

    /// `AddItem`: rejects only a zero or self rule — unlike
    /// `CanAdd` it does not check for a duplicate `from`, so a
    /// direct caller can list the same source twice (the dialog's
    /// Add button never does, it checks `CanAdd` first).
    pub fn add_item(&mut self, item: ReplacingItem) -> bool {
        if item.rule.from == 0 || item.rule.to == 0 || item.rule.from == item.rule.to {
            return false;
        }
        self.items.push(item);
        true
    }

    /// `MarkAsComplete`: stamps total/complete on the first row
    /// whose rule matches; no match is a silent no-op.
    pub fn mark_as_complete(&mut self, rule: ReplaceRule, total: u32) -> bool {
        match self.items.iter_mut().find(|item| item.rule == rule) {
            Some(item) => {
                item.total = total;
                item.complete = true;
                true
            }
            None => false,
        }
    }

    /// `RemoveSelected`: no-op on an empty list or without a
    /// selection. The selection index is kept when a following row
    /// slides into it and cleared when the last row goes (wx keeps
    /// the stale index; see the module residuals in PARITY).
    pub fn remove_selected(&mut self) -> bool {
        let Some(index) = self.selection else {
            return false;
        };
        if index >= self.items.len() {
            return false;
        }
        self.items.remove(index);
        if index >= self.items.len() {
            self.selection = None;
        }
        true
    }

    /// `OnDrawItem` geometry for `index` in a row rect at
    /// `(x, y)` of the given width; `None` when either sprite is
    /// missing, as the original then draws nothing at all.
    pub fn row_draw(
        &self,
        index: usize,
        x: i32,
        y: i32,
        width: i32,
        from_sprite: bool,
        to_sprite: bool,
    ) -> Option<ReplaceRowDraw> {
        let item = self.items.get(index)?;
        if !from_sprite || !to_sprite {
            return None;
        }
        let complete = item.complete.then(|| {
            let marker_x = width - 100;
            ((marker_x, y + 10), (marker_x + 70, y + 10))
        });
        Some(ReplaceRowDraw {
            from_sprite: (x + 4, y + 4),
            arrow: (x + 38, y + 10),
            to_sprite: (x + 56, y + 4),
            label: (x + 104, y + 10),
            complete,
        })
    }
}

/// What `OnExecuteButtonClicked` decided before running any rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplaceExecuteStart {
    /// No editor open: returns before touching any widget.
    NoEditor,
    /// Editor open but the rule list is empty: also untouched.
    Empty,
    /// Rules present but the parent is not a map tab: the original
    /// disables every button and zeroes the gauge first, then
    /// returns, leaving the dialog stuck disabled.
    StuckDisabled,
    /// Run the rules.
    Run,
}

/// The replace dialog state (`ReplaceItemsDialog`): the two picker
/// buttons' ids, the rule list, the progress gauge and the
/// enablement `UpdateWidgets` maintains. The GUI drives it from a
/// side panel with id fields standing in for the modal Find Item
/// picker; the decisions are the dialog's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplaceItemsDialogState {
    pub selection_only: bool,
    pub list: ReplaceItemsList,
    pub replace_id: u16,
    pub with_id: u16,
    /// Gauge value 0..=100 (`wxGauge` range 100, seeded 0).
    pub progress: i32,
    pub add_enabled: bool,
    pub remove_enabled: bool,
    pub execute_enabled: bool,
    pub close_enabled: bool,
    pub replace_button_enabled: bool,
    pub with_button_enabled: bool,
}

impl ReplaceItemsDialogState {
    /// Dialog size and the list's minimum size.
    pub const SIZE: (i32, i32) = (500, 480);
    pub const LIST_MIN_SIZE: (i32, i32) = (480, 320);

    pub fn new(selection_only: bool) -> Self {
        Self {
            selection_only,
            list: ReplaceItemsList::new(),
            replace_id: 0,
            with_id: 0,
            progress: 0,
            // Add/Remove/Execute start disabled, Close enabled;
            // the picker buttons are never disabled at startup.
            add_enabled: false,
            remove_enabled: false,
            execute_enabled: false,
            close_enabled: true,
            replace_button_enabled: true,
            with_button_enabled: true,
        }
    }

    pub fn title(&self) -> &'static str {
        if self.selection_only {
            "Replace Items on Selection"
        } else {
            "Replace Items"
        }
    }

    /// `UpdateWidgets`: Add follows `CanAdd`, Remove needs a
    /// non-empty list with a selection, Execute only a non-empty
    /// list (it stays enabled without an editor; the click then
    /// does nothing).
    pub fn update_widgets(&mut self) {
        self.add_enabled = self.list.can_add(self.replace_id, self.with_id);
        self.remove_enabled = !self.list.is_empty() && self.list.selection().is_some();
        self.execute_enabled = !self.list.is_empty();
    }

    /// `OnListSelected`: refreshes only the Remove button, leaving
    /// Add/Execute at whatever they were.
    pub fn on_list_selected(&mut self, index: Option<usize>) {
        self.list.select(index);
        self.remove_enabled = !self.list.is_empty() && self.list.selection().is_some();
    }

    /// Clicking the replace button always opens the picker
    /// (`FindItemDialog` titled "Replace Item").
    pub fn replace_click_opens_picker(&self) -> bool {
        true
    }

    /// Clicking the with button is inert until a replace item is
    /// chosen (`OnWithItemClicked` returns early).
    pub fn with_click_opens_picker(&self) -> bool {
        self.replace_id != 0
    }

    /// A picker result for the replace button: ignored when it
    /// equals the with id (no `UpdateWidgets` either); a cancelled
    /// picker (`None`) changes nothing. Picking 0 is allowed.
    pub fn apply_replace_pick(&mut self, picked: Option<u16>) -> bool {
        match picked {
            Some(id) if id != self.with_id => {
                self.replace_id = id;
                self.update_widgets();
                true
            }
            _ => false,
        }
    }

    /// A picker result for the with button: ignored when it equals
    /// the replace id.
    pub fn apply_with_pick(&mut self, picked: Option<u16>) -> bool {
        match picked {
            Some(id) if id != self.replace_id => {
                self.with_id = id;
                self.update_widgets();
                true
            }
            _ => false,
        }
    }

    /// `OnAddButtonClicked`: on success both picker ids reset to 0
    /// before `UpdateWidgets`; a rejected rule keeps them.
    pub fn add_clicked(&mut self) -> bool {
        if !self.list.can_add(self.replace_id, self.with_id) {
            return false;
        }
        let item = ReplacingItem::new(ReplaceRule {
            from: self.replace_id,
            to: self.with_id,
        });
        if !self.list.add_item(item) {
            return false;
        }
        self.replace_id = 0;
        self.with_id = 0;
        self.update_widgets();
        true
    }

    /// `OnRemoveButtonClicked`: remove, then `UpdateWidgets` even
    /// when nothing was removed.
    pub fn remove_clicked(&mut self) -> bool {
        let removed = self.list.remove_selected();
        self.update_widgets();
        removed
    }

    /// The head of `OnExecuteButtonClicked`: editor/empty checks
    /// first, then every button disabled and the gauge zeroed,
    /// then the map-tab check that can leave it stuck.
    pub fn begin_execute(
        &mut self,
        editor_open: bool,
        parent_is_map_tab: bool,
    ) -> ReplaceExecuteStart {
        if !editor_open {
            return ReplaceExecuteStart::NoEditor;
        }
        if self.list.is_empty() {
            return ReplaceExecuteStart::Empty;
        }
        self.replace_button_enabled = false;
        self.with_button_enabled = false;
        self.add_enabled = false;
        self.remove_enabled = false;
        self.execute_enabled = false;
        self.close_enabled = false;
        self.progress = 0;
        if !parent_is_map_tab {
            return ReplaceExecuteStart::StuckDisabled;
        }
        ReplaceExecuteStart::Run
    }

    /// Gauge value after `done` of `rules` rules: the original
    /// divides integers (`done / items.size() * 100`), so the
    /// gauge stays 0 until the last rule jumps it to 100.
    pub fn execute_progress(done: usize, rules: usize) -> i32 {
        if rules == 0 {
            return 0;
        }
        ((done / rules) * 100).clamp(0, 100) as i32
    }

    /// One rule finished: gauge first, then `MarkAsComplete`, as
    /// in the original loop.
    pub fn rule_finished(&mut self, done: usize, rule: ReplaceRule, total: u32) {
        self.progress = Self::execute_progress(done, self.list.count());
        self.list.mark_as_complete(rule, total);
    }

    /// The tail of `OnExecuteButtonClicked`: Close and the picker
    /// buttons re-enable, Add/Remove/Execute go through
    /// `UpdateWidgets`.
    pub fn finish_execute(&mut self) {
        self.close_enabled = true;
        self.replace_button_enabled = true;
        self.with_button_enabled = true;
        self.update_widgets();
    }
}

impl Default for ReplaceItemsDialogState {
    fn default() -> Self {
        Self::new(false)
    }
}

/// `transformItem`: retarget `item` at `new_id` in place. Attributes
/// are kept; with a database, container contents survive only into a
/// container type and the subtype only into a type that has one
/// (re-encoded as count/charges the way `Item::Create` stamps it).
pub fn transform_item(item: &mut Item, new_id: u16, database: Option<&ItemDatabase>) {
    let old_subtype = item
        .attributes
        .iter()
        .find_map(|attribute| match attribute {
            ItemAttribute::Count(value) | ItemAttribute::RuneCharges(value) => {
                Some(u16::from(*value))
            }
            ItemAttribute::Charges(value) => Some(*value),
            _ => None,
        })
        .or_else(|| item.legacy_subtype.map(u16::from))
        .unwrap_or(1);
    item.id = new_id;
    let Some(new_type) = database.and_then(|database| database.get(new_id)) else {
        if database.is_some() {
            // `Item::Create` on an unknown id makes a plain item:
            // contents and subtype do not survive.
            item.children.clear();
            strip_subtype(item);
        }
        return;
    };
    if !new_type.is_container() {
        item.children.clear();
    }
    strip_subtype(item);
    if new_type.has_subtype() {
        if new_type.stackable || new_type.is_splash() || new_type.is_fluid_container() {
            item.attributes
                .push(ItemAttribute::Count(old_subtype.min(0xFF) as u8));
        }
        if new_type.is_client_charged() || new_type.is_extra_charged() {
            item.attributes.push(ItemAttribute::Charges(old_subtype));
        }
    }
}

fn strip_subtype(item: &mut Item) {
    item.legacy_subtype = None;
    item.attributes.retain(|attribute| {
        !matches!(
            attribute,
            ItemAttribute::Count(_) | ItemAttribute::RuneCharges(_) | ItemAttribute::Charges(_)
        )
    });
}

/// The outcome of [`replace_items`]: one undoable action per rule
/// that changed something, in rule order, plus the per-rule totals
/// the dialog shows (`ReplacingItem::total`) and whether the limit
/// cut a rule short.
#[derive(Debug, Default)]
pub struct ReplaceOutcome {
    pub actions: Vec<Action>,
    pub totals: Vec<usize>,
    pub truncated: Vec<bool>,
}

/// `ReplaceItemsDialog::OnExecuteButtonClicked`: apply each rule in
/// order over the scope, at most `limit` items per rule
/// (0 = unlimited). Invalid rules (see [`can_add_rule`] against the
/// rules before them) are skipped with a total of 0, so `totals`
/// always lines up with `rules`.
pub fn replace_items(
    map: &mut Map,
    rules: &[ReplaceRule],
    scope: SearchScope<'_>,
    limit: usize,
    database: Option<&ItemDatabase>,
) -> ReplaceOutcome {
    let mut outcome = ReplaceOutcome::default();
    let mut accepted: Vec<ReplaceRule> = Vec::new();
    for rule in rules {
        if !can_add_rule(&accepted, rule.from, rule.to) {
            outcome.totals.push(0);
            outcome.truncated.push(false);
            continue;
        }
        accepted.push(*rule);
        let found = find_items(map, rule.from, scope, limit);
        outcome.totals.push(found.hits.len());
        outcome.truncated.push(found.truncated);
        if found.hits.is_empty() {
            continue;
        }
        let mut builder = ActionBuilder::new(format!("Replace {} with {}", rule.from, rule.to))
            .with_kind(ActionKind::ReplaceItems);
        for hit in &found.hits {
            let tile = builder.tile_mut(map, hit.position);
            if let Some(item) = hit.path.resolve_mut(tile) {
                debug_assert_eq!(item.id, rule.from);
                transform_item(item, rule.to, database);
            }
        }
        let action = builder.finish(map);
        if !action.is_empty() {
            outcome.actions.push(action);
        }
    }
    outcome
}

/// Count of `item_id` instances in scope, without the limit — the
/// total a replace would touch with `limit = 0`.
pub fn count_items(map: &Map, item_id: u16, scope: SearchScope<'_>) -> usize {
    find_items(map, item_id, scope, 0).hits.len()
}

/// Resolve a hit back to the item it points at, e.g. to show its
/// name; `None` once the map has changed under the hit.
pub fn hit_item<'a>(map: &'a Map, hit: &ItemHit) -> Option<&'a Item> {
    hit.path.resolve(map.tiles.get(&hit.position)?)
}

/// The four `SearchItems` flags behind Edit → Find on Map / Select →
/// Find on Selection (`OnSearchForStuff::Searcher`). `everything()`
/// is the "Find Everything" entry: all four set.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StuffSearch {
    pub unique: bool,
    pub action: bool,
    pub container: bool,
    pub writeable: bool,
}

impl StuffSearch {
    pub const fn everything() -> Self {
        Self {
            unique: true,
            action: true,
            container: true,
            writeable: true,
        }
    }

    pub fn any(&self) -> bool {
        *self != Self::default()
    }
}

/// One `SearchItems` hit, with everything `Searcher::desc` prints.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StuffHit {
    pub position: Position,
    pub path: ItemPath,
    pub id: u16,
    pub unique_id: u16,
    pub action_id: u16,
    /// The item is a container (`dynamic_cast<Container*>`), whether
    /// or not it matched the container flag (which also needs
    /// contents). Without an item database, carrying children is
    /// what makes an item a container here.
    pub is_container: bool,
    pub text: Vec<u8>,
}

impl StuffHit {
    /// `Searcher::desc`: `UID:<n> AID:<n> <name> (Container) (Text:
    /// <text>) `, each part only when present (the trailing spaces
    /// are the original's). `name` is the item type name; the result
    /// window appends the position itself.
    pub fn label(&self, name: &str) -> String {
        let mut label = String::new();
        if self.unique_id > 0 {
            label.push_str(&format!("UID:{} ", self.unique_id));
        }
        if self.action_id > 0 {
            label.push_str(&format!("AID:{} ", self.action_id));
        }
        label.push_str(name);
        if self.is_container {
            label.push_str(" (Container) ");
        }
        if !self.text.is_empty() {
            label.push_str(&format!(
                " (Text: {}) ",
                String::from_utf8_lossy(&self.text)
            ));
        }
        label
    }
}

fn item_text(item: &Item) -> &[u8] {
    item.attributes
        .iter()
        .find_map(|attribute| match attribute {
            ItemAttribute::Text(text) => Some(text.as_slice()),
            _ => None,
        })
        .unwrap_or(&[])
}

fn item_is_container(item: &Item, database: Option<&ItemDatabase>) -> bool {
    match database.and_then(|database| database.get(item.id)) {
        Some(item_type) => item_type.is_container(),
        None => !item.children.is_empty(),
    }
}

/// `MainMenuBar::SearchItems`: every item in scope matching any set
/// flag — unique id > 0, action id > 0, a container with contents,
/// or non-empty text. No result limit, as in the original. When the
/// unique or action flag is set the hits are sorted the way
/// `Searcher::compare` orders them: by action id (items without one
/// first), then — among action-less items only — by unique id; the
/// original comparator is not a total order, this key is its stable
/// equivalent.
pub fn find_stuff(
    map: &Map,
    search: StuffSearch,
    scope: SearchScope<'_>,
    database: Option<&ItemDatabase>,
) -> Vec<StuffHit> {
    let mut hits = Vec::new();
    if !search.any() {
        return hits;
    }
    walk_items(map, scope, &mut |position, path, item| {
        let unique_id = item.unique_id().unwrap_or(0);
        let action_id = item.action_id().unwrap_or(0);
        let is_container = item_is_container(item, database);
        let text = item_text(item);
        let matched = (search.unique && unique_id > 0)
            || (search.action && action_id > 0)
            || (search.container && is_container && !item.children.is_empty())
            || (search.writeable && !text.is_empty());
        if matched {
            hits.push(StuffHit {
                position,
                path: path.clone(),
                id: item.id,
                unique_id,
                action_id,
                is_container,
                text: text.to_vec(),
            });
        }
        true
    });
    if search.unique || search.action {
        hits.sort_by_key(|hit| {
            (
                hit.action_id,
                if hit.action_id == 0 { hit.unique_id } else { 0 },
            )
        });
    }
    hits
}

/// `SearchDuplicatedItems`: positions of tiles whose item list holds
/// the same id twice, where the repeated item has no elevation
/// (stacked elevated pieces are legitimate). The ground never
/// counts. Without an item database no item has elevation.
/// Positions come back in `Position` order; the original collects
/// them in an unordered set.
pub fn find_duplicated_tiles(
    map: &Map,
    scope: SearchScope<'_>,
    database: Option<&ItemDatabase>,
) -> Vec<Position> {
    let mut positions = Vec::new();
    for (position, tile) in &map.tiles {
        if !scope.contains(*position) || tile.items.is_empty() {
            continue;
        }
        let mut seen: Vec<u16> = Vec::new();
        let duplicated = tile.items.iter().any(|item| {
            if seen.contains(&item.id) {
                let has_elevation = database
                    .and_then(|database| database.get(item.id))
                    .is_some_and(|item_type| item_type.has_elevation);
                if !has_elevation {
                    return true;
                }
            } else {
                seen.push(item.id);
            }
            false
        });
        if duplicated {
            positions.push(*position);
        }
    }
    positions
}

/// `SearchWallsUponWalls`: positions of tiles where a
/// missile-blocking wall or door stands together with a wall/door
/// item of a different id in the tile's item list. `is_wall` is the
/// wall-brush classification (`ItemType::isWall`, set from
/// materials); doors and `block_missiles` come from the item
/// database, so without one nothing is found, as in the original
/// without client assets. The triggering item may be the ground or
/// a container child (`foreach_ItemOnMap` visits both); the items
/// it is compared against are the tile's top-level items only.
pub fn find_walls_upon_walls(
    map: &Map,
    scope: SearchScope<'_>,
    database: Option<&ItemDatabase>,
    is_wall: &dyn Fn(u16) -> bool,
) -> Vec<Position> {
    let is_wall_or_door = |id: u16| {
        is_wall(id)
            || database
                .and_then(|database| database.get(id))
                .is_some_and(|item_type| item_type.is_door())
    };
    let mut positions = Vec::new();
    for (position, tile) in &map.tiles {
        if !scope.contains(*position) {
            continue;
        }
        let mut found = false;
        walk_tile_items(*position, tile, &mut |_, _, item| {
            let blocks_missiles = database
                .and_then(|database| database.get(item.id))
                .is_some_and(|item_type| item_type.block_missiles);
            if blocks_missiles
                && is_wall_or_door(item.id)
                && tile
                    .items
                    .iter()
                    .any(|other| other.id != item.id && is_wall_or_door(other.id))
            {
                found = true;
                return false;
            }
            true
        });
        if found {
            positions.push(*position);
        }
    }
    positions
}

/// One `OnSearchForMonster` hit: the spawned name as written on the
/// map and the creature's tile (spawn centre plus its offset).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MonsterHit {
    pub name: String,
    pub position: Position,
}

/// `OnSearchForMonster`: every monster spawn entry whose type name
/// equals `name` case-insensitively, capped at `limit`
/// (0 = unlimited, this module's convention; the original's
/// `REPLACE_SIZE` 0 would show nothing). The original walks tiles
/// and their monster lists; our spawns are the same data grouped by
/// area, so hits come in spawn-area order.
pub fn find_monsters(map: &Map, name: &str, limit: usize) -> SearchResults<MonsterHit> {
    let mut results = SearchResults::default();
    for area in &map.monster_spawns {
        for creature in &area.creatures {
            if !creature.name.eq_ignore_ascii_case(name) {
                continue;
            }
            if limit > 0 && results.hits.len() >= limit {
                results.truncated = true;
                return results;
            }
            results.hits.push(MonsterHit {
                name: creature.name.clone(),
                position: creature.position(area.center),
            });
        }
    }
    results
}

/// `MonsterSearchDialog::OnSearch`: names containing the query
/// case-insensitively (empty query keeps all), in database order;
/// the dialog selects the first match.
pub fn filter_monster_names<'a>(names: &[&'a str], query: &str) -> Vec<&'a str> {
    let query = query.to_ascii_lowercase();
    names
        .iter()
        .copied()
        .filter(|name| query.is_empty() || name.to_ascii_lowercase().contains(&query))
        .collect()
}

/// One result-list row as `SearchResultWindow::AddPosition`
/// builds it: `<description> (<x>,<y>,<z>)`, no spaces after the
/// commas. The export writes these strings verbatim
/// (`result_list->GetStrings()`).
pub fn search_result_label(description: &str, position: Position) -> String {
    format!(
        "{description} ({},{},{})",
        position.x, position.y, position.z
    )
}

/// `SearchResultWindow::OnClickExport`: the header plus one
/// `<label> (<x>,<y>,<z>)` line per result, exactly as the result
/// list shows them (`AddPosition`).
pub fn export_search_results(results: &[(String, Position)], version: &str) -> String {
    let mut text = format!(
        "Generated by Remere's Map Editor {version}\n=============================================\n\n"
    );
    for (label, position) in results {
        text.push_str(&search_result_label(label, *position));
        text.push('\n');
    }
    text
}

/// The original `SearchResultWindow` (`result_window`): not a
/// dialog but an AUI pane captioned "Search Results" that
/// `GUI::ShowSearchWindow` creates lazily on the first search
/// and re-shows afterwards, holding a single-selection list
/// (`wxLB_SINGLE | wxLB_ALWAYS_SB`, 200x330) over Export/Clear
/// buttons. It is one global pane, not per editor: results
/// survive tab switches, and every search caller runs
/// `ShowSearchWindow()` -> `Clear()` -> `AddPosition(...)` per
/// hit, so the pane appears even when a search finds nothing.
/// `GUI::HideSearchWindow` has no callers upstream; closing the
/// pane hides it the same way, keeping the rows.
#[derive(Debug, Default)]
pub struct SearchResultWindow {
    created: bool,
    visible: bool,
    entries: Vec<(String, Position)>,
    selected: Option<usize>,
}

impl SearchResultWindow {
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether the pane has ever been created
    /// (`search_result_window != nullptr`).
    pub fn is_created(&self) -> bool {
        self.created
    }

    pub fn is_visible(&self) -> bool {
        self.visible
    }

    pub fn entries(&self) -> &[(String, Position)] {
        &self.entries
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The single selected row (`wxLB_SINGLE`), if any.
    pub fn selected(&self) -> Option<usize> {
        self.selected
    }

    /// `GUI::ShowSearchWindow`: create the pane on first use,
    /// show it either way. Rows and selection are untouched;
    /// callers `clear` right after.
    pub fn show(&mut self) {
        self.created = true;
        self.visible = true;
    }

    /// `GUI::HideSearchWindow`: a no-op before the pane exists,
    /// otherwise hide it keeping rows and selection.
    pub fn hide(&mut self) {
        if self.created {
            self.visible = false;
        }
    }

    /// `SearchResultWindow::Clear` (also the Clear button):
    /// drop every row and the selection; visibility unchanged,
    /// so clearing from the pane leaves it open and empty.
    pub fn clear(&mut self) {
        self.entries.clear();
        self.selected = None;
    }

    /// `SearchResultWindow::AddPosition`: append one row. The
    /// description is stored raw; the list shows
    /// [`search_result_label`].
    pub fn add_position(&mut self, description: impl Into<String>, position: Position) {
        self.entries.push((description.into(), position));
    }

    /// The caller sequence every search runs: show the pane,
    /// clear it, then add the new hits.
    pub fn replace_results(&mut self, results: Vec<(String, Position)>) {
        self.show();
        self.clear();
        for (description, position) in results {
            self.add_position(description, position);
        }
    }

    /// `SearchResultWindow::OnClickResult`: select the row and
    /// hand back its position for
    /// `GUI::SetScreenCenterPosition`; an out-of-range row
    /// (no client data) selects nothing and returns `None`.
    pub fn click(&mut self, index: usize) -> Option<Position> {
        let position = self.entries.get(index)?.1;
        self.selected = Some(index);
        Some(position)
    }

    /// `SearchResultWindow::OnClickExport` over the current
    /// rows, empty list included (header only).
    pub fn export(&self, version: &str) -> String {
        export_search_results(&self.entries, version)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::History;
    use rme_core::Tile;

    fn item(id: u16) -> Item {
        Item::new(id)
    }

    fn container(id: u16, children: Vec<Item>) -> Item {
        Item {
            id,
            children,
            ..Item::default()
        }
    }

    /// Tile A: ground 100, items [200, container 300 [200, container
    /// 400 [200]], 200]; tile B (selected): ground 200; tile C:
    /// ground 100, item 200.
    fn sample_map() -> Map {
        let mut map = Map::default();
        let a = Tile {
            ground: Some(item(100)),
            items: vec![
                item(200),
                container(300, vec![item(200), container(400, vec![item(200)])]),
                item(200),
            ],
            ..Tile::default()
        };
        map.tiles.insert(Position::new(10, 10, 7), a);
        let b = Tile {
            ground: Some(item(200)),
            ..Tile::default()
        };
        map.tiles.insert(Position::new(11, 10, 7), b);
        let c = Tile {
            ground: Some(item(100)),
            items: vec![item(200)],
            ..Tile::default()
        };
        map.tiles.insert(Position::new(10, 10, 6), c);
        map
    }

    #[test]
    fn find_walks_ground_items_and_containers_in_original_order() {
        let map = sample_map();
        let found = find_items(&map, 200, SearchScope::WholeMap, 0);
        assert!(!found.truncated);
        let labels: Vec<(Position, String)> = found
            .hits
            .iter()
            .map(|hit| (hit.position, hit.path.label()))
            .collect();
        // z=6 tile first (Position order), then z=7: item, container
        // contents breadth-first, last item, then the ground of B.
        assert_eq!(
            labels,
            vec![
                (Position::new(10, 10, 6), "item 0".to_owned()),
                (Position::new(10, 10, 7), "item 0".to_owned()),
                (Position::new(10, 10, 7), "item 1 > 0".to_owned()),
                (Position::new(10, 10, 7), "item 1 > 1 > 0".to_owned()),
                (Position::new(10, 10, 7), "item 2".to_owned()),
                (Position::new(11, 10, 7), "ground".to_owned()),
            ]
        );
        assert_eq!(count_items(&map, 100, SearchScope::WholeMap), 2);
        assert_eq!(hit_item(&map, &found.hits[5]).unwrap().id, 200);
    }

    #[test]
    fn find_limit_truncates_only_when_more_exist() {
        let map = sample_map();
        let capped = find_items(&map, 200, SearchScope::WholeMap, 3);
        assert_eq!(capped.hits.len(), 3);
        assert!(capped.truncated);
        let exact = find_items(&map, 200, SearchScope::WholeMap, 6);
        assert_eq!(exact.hits.len(), 6);
        assert!(!exact.truncated);
    }

    #[test]
    fn selection_scope_limits_find_and_replace() {
        let mut map = sample_map();
        let mut selection = Selection::new();
        selection.insert(Position::new(11, 10, 7));
        let scope = SearchScope::Selection(&selection);
        assert_eq!(find_items(&map, 200, scope, 0).hits.len(), 1);
        let outcome = replace_items(
            &mut map,
            &[ReplaceRule { from: 200, to: 201 }],
            scope,
            0,
            None,
        );
        assert_eq!(outcome.totals, vec![1]);
        assert_eq!(count_items(&map, 200, SearchScope::WholeMap), 5);
        assert_eq!(
            map.tiles[&Position::new(11, 10, 7)]
                .ground
                .as_ref()
                .unwrap()
                .id,
            201
        );
    }

    #[test]
    fn replace_covers_ground_containers_and_same_tile_matches() {
        let mut map = sample_map();
        let original = map.clone();
        let mut history = History::new();
        let outcome = replace_items(
            &mut map,
            &[ReplaceRule { from: 200, to: 201 }],
            SearchScope::WholeMap,
            0,
            None,
        );
        assert_eq!(outcome.totals, vec![6]);
        assert_eq!(outcome.actions.len(), 1);
        assert_eq!(count_items(&map, 200, SearchScope::WholeMap), 0);
        assert_eq!(count_items(&map, 201, SearchScope::WholeMap), 6);
        // Ground slot stays ground; container structure untouched.
        let a = &map.tiles[&Position::new(10, 10, 7)];
        assert_eq!(a.items[1].children[1].children[0].id, 201);
        for action in outcome.actions {
            history.push(action);
        }
        assert!(history.undo(&mut map).is_some());
        assert!(map.semantic_eq(&original));
        assert!(history.redo(&mut map).is_some());
        assert_eq!(count_items(&map, 201, SearchScope::WholeMap), 6);
    }

    #[test]
    fn rules_are_validated_and_applied_sequentially() {
        let mut map = sample_map();
        assert!(!can_add_rule(&[], 0, 201));
        assert!(!can_add_rule(&[], 200, 0));
        assert!(!can_add_rule(&[], 200, 200));
        assert!(can_add_rule(&[], 200, 201));
        assert!(!can_add_rule(
            &[ReplaceRule { from: 200, to: 201 }],
            200,
            202
        ));
        // 200 -> 201, then 201 -> 202 also catches the new 201s;
        // the duplicate-from and identity rules are skipped.
        let outcome = replace_items(
            &mut map,
            &[
                ReplaceRule { from: 200, to: 201 },
                ReplaceRule { from: 201, to: 202 },
                ReplaceRule { from: 200, to: 203 },
                ReplaceRule { from: 100, to: 100 },
            ],
            SearchScope::WholeMap,
            0,
            None,
        );
        assert_eq!(outcome.totals, vec![6, 6, 0, 0]);
        assert_eq!(outcome.actions.len(), 2);
        assert_eq!(count_items(&map, 202, SearchScope::WholeMap), 6);
        // One undo step per rule: undoing once only reverts 201->202.
        let mut history = History::new();
        for action in outcome.actions {
            history.push(action);
        }
        history.undo(&mut map);
        assert_eq!(count_items(&map, 201, SearchScope::WholeMap), 6);
        history.undo(&mut map);
        assert_eq!(count_items(&map, 200, SearchScope::WholeMap), 6);
    }

    #[test]
    fn replace_limit_caps_each_rule() {
        let mut map = sample_map();
        let outcome = replace_items(
            &mut map,
            &[ReplaceRule { from: 200, to: 201 }],
            SearchScope::WholeMap,
            2,
            None,
        );
        assert_eq!(outcome.totals, vec![2]);
        assert_eq!(outcome.truncated, vec![true]);
        assert_eq!(count_items(&map, 200, SearchScope::WholeMap), 4);
    }

    #[test]
    fn replace_dialog_list_and_widget_semantics() {
        let mut dialog = ReplaceItemsDialogState::new(true);
        assert_eq!(dialog.title(), "Replace Items on Selection");
        assert_eq!(ReplaceItemsDialogState::SIZE, (500, 480));
        assert_eq!(ReplaceItemsDialogState::LIST_MIN_SIZE, (480, 320));
        assert_eq!(REPLACE_ROW_HEIGHT, 40);
        assert!(!dialog.add_enabled && !dialog.remove_enabled && !dialog.execute_enabled);
        assert!(dialog.close_enabled && dialog.progress == 0);

        // With-picker inert until a replace id exists; a pick equal
        // to the other button is ignored without touching widgets.
        assert!(dialog.replace_click_opens_picker());
        assert!(!dialog.with_click_opens_picker());
        assert!(dialog.apply_replace_pick(Some(200)));
        assert!(dialog.with_click_opens_picker());
        assert!(!dialog.apply_with_pick(Some(200)));
        assert_eq!(dialog.with_id, 0);
        assert!(!dialog.apply_replace_pick(None));
        assert!(dialog.apply_with_pick(Some(201)));
        assert!(dialog.add_enabled);
        assert!(!dialog.apply_replace_pick(Some(201)));
        assert_eq!(dialog.replace_id, 200);

        // Add clears both ids; the duplicate-from rule then cannot
        // be added again, and its ids survive the rejection.
        assert!(dialog.add_clicked());
        assert_eq!((dialog.replace_id, dialog.with_id), (0, 0));
        assert!(dialog.execute_enabled && !dialog.remove_enabled);
        dialog.apply_replace_pick(Some(200));
        dialog.apply_with_pick(Some(202));
        assert!(!dialog.add_enabled);
        assert!(!dialog.add_clicked());
        assert_eq!((dialog.replace_id, dialog.with_id), (200, 202));

        // AddItem itself allows the duplicate CanAdd rejects, and
        // MarkAsComplete stamps the first matching row only.
        assert!(dialog
            .list
            .add_item(ReplacingItem::new(ReplaceRule { from: 200, to: 202 })));
        assert!(!dialog
            .list
            .add_item(ReplacingItem::new(ReplaceRule { from: 0, to: 1 })));
        assert!(!dialog
            .list
            .add_item(ReplacingItem::new(ReplaceRule { from: 1, to: 1 })));
        assert!(dialog
            .list
            .mark_as_complete(ReplaceRule { from: 200, to: 202 }, 7));
        assert_eq!(dialog.list.items()[1].total, 7);
        assert!(dialog.list.items()[1].complete);
        assert!(!dialog.list.items()[0].complete);
        assert!(!dialog
            .list
            .mark_as_complete(ReplaceRule { from: 999, to: 1 }, 1));
        assert_eq!(dialog.list.items()[0].label(), "Replace: 200 With: 201");
        assert_eq!(dialog.list.items()[1].total_label(), "Total: 7");

        // Row geometry: nothing without both sprites; the complete
        // marker ignores the row's own x.
        assert_eq!(dialog.list.row_draw(1, 10, 40, 480, true, false), None);
        let draw = dialog.list.row_draw(1, 10, 40, 480, true, true).unwrap();
        assert_eq!(draw.from_sprite, (14, 44));
        assert_eq!(draw.arrow, (48, 50));
        assert_eq!(draw.to_sprite, (66, 44));
        assert_eq!(draw.label, (114, 50));
        assert_eq!(draw.complete, Some(((380, 50), (450, 50))));

        // OnListSelected refreshes only Remove; removing keeps the
        // index while a row slides into it, clears it at the end.
        dialog.add_enabled = true;
        dialog.on_list_selected(Some(0));
        assert!(dialog.remove_enabled && dialog.add_enabled);
        assert!(dialog.remove_clicked());
        assert_eq!(dialog.list.selection(), Some(0));
        assert!(dialog.remove_enabled);
        assert!(dialog.remove_clicked());
        assert_eq!(dialog.list.selection(), None);
        assert!(!dialog.remove_enabled && !dialog.execute_enabled);
        assert!(!dialog.remove_clicked());
    }

    #[test]
    fn replace_dialog_execute_lifecycle_and_progress_quirk() {
        let mut dialog = ReplaceItemsDialogState::new(false);
        assert_eq!(dialog.title(), "Replace Items");
        // No editor / empty list leave every widget untouched.
        assert_eq!(
            dialog.begin_execute(false, true),
            ReplaceExecuteStart::NoEditor
        );
        assert_eq!(dialog.begin_execute(true, true), ReplaceExecuteStart::Empty);
        assert!(dialog.close_enabled);

        for (from, to) in [(200, 201), (300, 301), (400, 401)] {
            dialog.apply_replace_pick(Some(from));
            dialog.apply_with_pick(Some(to));
            assert!(dialog.add_clicked());
        }
        // Non-tab parent: stuck with everything disabled, gauge 0.
        assert_eq!(
            dialog.begin_execute(true, false),
            ReplaceExecuteStart::StuckDisabled
        );
        assert!(!dialog.close_enabled && !dialog.execute_enabled);
        assert!(!dialog.replace_button_enabled && !dialog.with_button_enabled);

        assert_eq!(dialog.begin_execute(true, true), ReplaceExecuteStart::Run);
        // Integer division: 0 until the last rule, then 100.
        assert_eq!(ReplaceItemsDialogState::execute_progress(1, 3), 0);
        assert_eq!(ReplaceItemsDialogState::execute_progress(2, 3), 0);
        assert_eq!(ReplaceItemsDialogState::execute_progress(3, 3), 100);
        dialog.rule_finished(1, ReplaceRule { from: 200, to: 201 }, 5);
        assert_eq!(dialog.progress, 0);
        assert_eq!(dialog.list.items()[0].total, 5);
        dialog.rule_finished(3, ReplaceRule { from: 400, to: 401 }, 0);
        assert_eq!(dialog.progress, 100);
        dialog.finish_execute();
        assert!(dialog.close_enabled && dialog.replace_button_enabled);
        assert!(dialog.execute_enabled && !dialog.remove_enabled);
    }

    #[test]
    fn transform_keeps_attributes_and_without_database_contents() {
        let mut item = container(300, vec![item(200)]);
        item.attributes = vec![
            ItemAttribute::ActionId(42),
            ItemAttribute::Count(7),
            ItemAttribute::Text(b"note".to_vec()),
        ];
        transform_item(&mut item, 301, None);
        assert_eq!(item.id, 301);
        assert_eq!(item.children.len(), 1);
        assert_eq!(item.attributes.len(), 3);
    }

    #[test]
    fn transform_with_database_drops_contents_and_subtype_by_new_type() {
        use rme_data::appearances::{Appearance, AppearanceFlags};
        use rme_data::Appearances;

        let object = |id: u32, flags: AppearanceFlags| Appearance {
            id,
            name: format!("item {id}"),
            flags: Some(flags),
            ..Appearance::default()
        };
        let mut appearances = Appearances::default();
        appearances.objects = vec![
            object(
                1988,
                AppearanceFlags {
                    container: true,
                    ..AppearanceFlags::default()
                },
            ),
            object(2000, AppearanceFlags::default()),
            object(
                2148,
                AppearanceFlags {
                    cumulative: true,
                    ..AppearanceFlags::default()
                },
            ),
        ];
        let database = ItemDatabase::from_appearances(&appearances);

        // Container -> plain: contents and count are lost, aid stays.
        let mut backpack = container(1988, vec![item(2000)]);
        backpack.attributes = vec![ItemAttribute::ActionId(9), ItemAttribute::Count(3)];
        transform_item(&mut backpack, 2000, Some(&database));
        assert!(backpack.children.is_empty());
        assert_eq!(backpack.attributes, vec![ItemAttribute::ActionId(9)]);

        // Plain -> stackable: subtype defaults to 1 like the C++
        // member; stackable -> stackable keeps the count.
        let mut plain = item(2000);
        transform_item(&mut plain, 2148, Some(&database));
        assert_eq!(plain.attributes, vec![ItemAttribute::Count(1)]);
        plain.attributes = vec![ItemAttribute::Count(50)];
        transform_item(&mut plain, 2148, Some(&database));
        assert_eq!(plain.attributes, vec![ItemAttribute::Count(50)]);

        // Container -> container keeps contents; unknown id does not.
        let mut backpack = container(1988, vec![item(2000)]);
        transform_item(&mut backpack, 1988, Some(&database));
        assert_eq!(backpack.children.len(), 1);
        transform_item(&mut backpack, 9999, Some(&database));
        assert!(backpack.children.is_empty());
    }

    #[test]
    fn tile_type_search_skips_houses_and_empty_tiles() {
        let mut map = Map::default();
        let mut pz = Tile::default();
        pz.flags.insert(TileFlags::PROTECTION_ZONE);
        pz.ground = Some(item(100));
        map.tiles.insert(Position::new(10, 10, 7), pz);
        let mut house = Tile::default();
        house.flags.insert(TileFlags::PROTECTION_ZONE);
        house.house_id = Some(3);
        house.ground = Some(item(100));
        map.tiles.insert(Position::new(11, 10, 7), house);
        let mut empty = Tile::default();
        empty.flags.insert(TileFlags::PROTECTION_ZONE);
        map.tiles.insert(Position::new(12, 10, 7), empty);
        let mut pvp = Tile::default();
        pvp.flags.insert(TileFlags::PVP_ZONE);
        pvp.items = vec![item(200)];
        map.tiles.insert(Position::new(13, 10, 7), pvp);

        let found = find_tiles_by_type(
            &map,
            TileSearchType::ProtectionZone,
            SearchScope::WholeMap,
            0,
        );
        assert_eq!(found.hits, vec![Position::new(10, 10, 7)]);
        let found = find_tiles_by_type(
            &map,
            TileSearchType::PlayerVsPlayer,
            SearchScope::WholeMap,
            0,
        );
        assert_eq!(found.hits, vec![Position::new(13, 10, 7)]);
        assert_eq!(TileSearchType::NoLogout.label(), "No Logout");
    }

    fn picker_type(id: u16, name: &str) -> ItemType {
        ItemType {
            id,
            name: name.to_owned(),
            has_raw: true,
            ..ItemType::default()
        }
    }

    #[test]
    fn picker_matches_original_modes() {
        let mut sword = picker_type(2376, "sword");
        sword.pickupable = true;
        assert!(item_type_matches(&sword, &ItemTypeQuery::ById(2376), false));
        assert!(!item_type_matches(
            &sword,
            &ItemTypeQuery::ById(2377),
            false
        ));
        // Name search needs two characters and matches the raw brush
        // name, id included.
        assert!(!item_type_matches(
            &sword,
            &ItemTypeQuery::ByName("s".to_owned()),
            false
        ));
        assert!(item_type_matches(
            &sword,
            &ItemTypeQuery::ByName("SWO".to_owned()),
            false
        ));
        assert!(item_type_matches(
            &sword,
            &ItemTypeQuery::ByName("237".to_owned()),
            false
        ));
        // No raw brush, never offered.
        sword.has_raw = false;
        assert!(!item_type_matches(
            &sword,
            &ItemTypeQuery::ById(2376),
            false
        ));
        sword.has_raw = true;
        // onlyPickupables filters id/name/type modes...
        sword.pickupable = false;
        assert!(!item_type_matches(&sword, &ItemTypeQuery::ById(2376), true));
        // ...but not Properties mode (original quirk).
        let filter = ItemPropertyFilter {
            pickupable: false,
            unpassable: true,
            ..ItemPropertyFilter::default()
        };
        sword.unpassable = true;
        assert!(item_type_matches(
            &sword,
            &ItemTypeQuery::ByProperties(filter),
            true
        ));
        // No property ticked matches nothing.
        assert!(!item_type_matches(
            &sword,
            &ItemTypeQuery::ByProperties(ItemPropertyFilter::default()),
            false
        ));
        // Unmovable is the negation of the moveable flag.
        sword.moveable = false;
        let filter = ItemPropertyFilter {
            unmovable: true,
            ..ItemPropertyFilter::default()
        };
        assert!(item_type_matches(
            &sword,
            &ItemTypeQuery::ByProperties(filter),
            false
        ));
    }

    #[test]
    fn picker_type_mode_uses_complex_kind() {
        let mut backpack = picker_type(1988, "backpack");
        backpack.kind = rme_data::ItemKind::Container;
        assert!(item_type_matches(
            &backpack,
            &ItemTypeQuery::ByType(ItemTypeSearch::Container),
            false
        ));
        assert!(!item_type_matches(
            &backpack,
            &ItemTypeQuery::ByType(ItemTypeSearch::Door),
            false
        ));
        assert_eq!(ItemTypeSearch::TrashHolder.label(), "Trash Holder");
    }

    fn attributed(id: u16, attributes: Vec<ItemAttribute>) -> Item {
        Item {
            id,
            attributes,
            ..Item::default()
        }
    }

    /// Tile A items: aid 5, uid 9, aid 3 + uid 1, container with a
    /// text child, empty container, text item; tile B: uid 2.
    fn stuff_map() -> Map {
        let mut map = Map::default();
        let a = Tile {
            ground: Some(item(100)),
            items: vec![
                attributed(200, vec![ItemAttribute::ActionId(5)]),
                attributed(201, vec![ItemAttribute::UniqueId(9)]),
                attributed(
                    202,
                    vec![ItemAttribute::ActionId(3), ItemAttribute::UniqueId(1)],
                ),
                container(
                    300,
                    vec![attributed(203, vec![ItemAttribute::Text(b"hi".to_vec())])],
                ),
                container(301, Vec::new()),
                attributed(204, vec![ItemAttribute::Text(b"note".to_vec())]),
            ],
            ..Tile::default()
        };
        map.tiles.insert(Position::new(10, 10, 7), a);
        let b = Tile {
            ground: Some(item(100)),
            items: vec![attributed(205, vec![ItemAttribute::UniqueId(2)])],
            ..Tile::default()
        };
        map.tiles.insert(Position::new(11, 10, 7), b);
        map
    }

    #[test]
    fn stuff_search_flags_sort_and_labels() {
        let map = stuff_map();
        // Everything: aid/uid/container-with-contents/text; the
        // empty container and the ground stay out. Sorted by aid
        // (none first, then uid), as Searcher::compare orders.
        let hits = find_stuff(&map, StuffSearch::everything(), SearchScope::WholeMap, None);
        let ids: Vec<u16> = hits.iter().map(|hit| hit.id).collect();
        assert_eq!(ids, vec![300, 203, 204, 205, 201, 202, 200]);
        assert_eq!(hits[4].label("thing"), "UID:9 thing");
        assert_eq!(hits[0].label("bag"), "bag (Container) ");
        assert_eq!(hits[2].label("book"), "book (Text: note) ");
        assert_eq!(hits[5].label("lever"), "UID:1 AID:3 lever");

        // Single flags, unsorted walk order for container/writeable.
        let unique = StuffSearch {
            unique: true,
            ..StuffSearch::default()
        };
        let hits = find_stuff(&map, unique, SearchScope::WholeMap, None);
        assert_eq!(
            hits.iter().map(|hit| hit.id).collect::<Vec<_>>(),
            vec![205, 201, 202]
        );
        let containers = StuffSearch {
            container: true,
            ..StuffSearch::default()
        };
        let hits = find_stuff(&map, containers, SearchScope::WholeMap, None);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].id, 300);
        let writeable = StuffSearch {
            writeable: true,
            ..StuffSearch::default()
        };
        let hits = find_stuff(&map, writeable, SearchScope::WholeMap, None);
        assert_eq!(
            hits.iter().map(|hit| hit.id).collect::<Vec<_>>(),
            vec![203, 204]
        );
        // No flags, no search (SearchItems returns early).
        assert!(find_stuff(&map, StuffSearch::default(), SearchScope::WholeMap, None).is_empty());
        // Selection scope.
        let mut selection = Selection::new();
        selection.insert(Position::new(11, 10, 7));
        let hits = find_stuff(
            &map,
            StuffSearch::everything(),
            SearchScope::Selection(&selection),
            None,
        );
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].id, 205);
    }

    #[test]
    fn duplicated_tiles_skip_ground_and_elevated_repeats() {
        use rme_data::appearances::{Appearance, AppearanceFlags};
        use rme_data::Appearances;

        let mut map = Map::default();
        let tile = |items: Vec<Item>| Tile {
            ground: Some(item(100)),
            items,
            ..Tile::default()
        };
        // Duplicate id, and the ground id repeated once as an item.
        map.tiles.insert(
            Position::new(10, 10, 7),
            tile(vec![item(200), item(100), item(200)]),
        );
        // Ground id twice in items still duplicates.
        map.tiles
            .insert(Position::new(11, 10, 7), tile(vec![item(100), item(100)]));
        map.tiles
            .insert(Position::new(12, 10, 7), tile(vec![item(200), item(201)]));
        // Elevated repeat (id 400 has a height flag).
        map.tiles
            .insert(Position::new(13, 10, 7), tile(vec![item(400), item(400)]));
        let found = find_duplicated_tiles(&map, SearchScope::WholeMap, None);
        assert_eq!(
            found,
            vec![
                Position::new(10, 10, 7),
                Position::new(11, 10, 7),
                Position::new(13, 10, 7),
            ]
        );

        let mut appearances = Appearances::default();
        appearances.objects = vec![Appearance {
            id: 400,
            flags: Some(AppearanceFlags {
                height_elevation: Some(8),
                ..AppearanceFlags::default()
            }),
            ..Appearance::default()
        }];
        let database = ItemDatabase::from_appearances(&appearances);
        let found = find_duplicated_tiles(&map, SearchScope::WholeMap, Some(&database));
        assert_eq!(
            found,
            vec![Position::new(10, 10, 7), Position::new(11, 10, 7)]
        );
    }

    #[test]
    fn walls_upon_walls_needs_blocking_wall_and_other_wall_or_door() {
        use rme_data::appearances::{Appearance, AppearanceFlags};
        use rme_data::Appearances;

        // 500/501 walls (501 does not block missiles), 502 door.
        let object = |id: u32, flags: AppearanceFlags| Appearance {
            id,
            flags: Some(flags),
            ..Appearance::default()
        };
        let mut appearances = Appearances::default();
        appearances.objects = vec![
            object(
                500,
                AppearanceFlags {
                    unsight: true,
                    ..AppearanceFlags::default()
                },
            ),
            object(501, AppearanceFlags::default()),
            object(
                502,
                AppearanceFlags {
                    unsight: true,
                    ..AppearanceFlags::default()
                },
            ),
        ];
        let mut database = ItemDatabase::from_appearances(&appearances);
        // Door kind comes from items.xml in the original too.
        database.get_mut(502).unwrap().kind = rme_data::ItemKind::Door;
        let is_wall = |id: u16| matches!(id, 500 | 501);

        let mut map = Map::default();
        let tile = |items: Vec<Item>| Tile {
            ground: Some(item(100)),
            items,
            ..Tile::default()
        };
        map.tiles
            .insert(Position::new(10, 10, 7), tile(vec![item(500), item(501)]));
        // Same id twice is not "upon" another wall.
        map.tiles
            .insert(Position::new(11, 10, 7), tile(vec![item(500), item(500)]));
        // Non-blocking wall over a door: the door triggers instead.
        map.tiles
            .insert(Position::new(12, 10, 7), tile(vec![item(501), item(502)]));
        map.tiles
            .insert(Position::new(13, 10, 7), tile(vec![item(501)]));
        let found = find_walls_upon_walls(&map, SearchScope::WholeMap, Some(&database), &is_wall);
        assert_eq!(
            found,
            vec![Position::new(10, 10, 7), Position::new(12, 10, 7)]
        );
        // Without the item database nothing blocks missiles.
        assert!(find_walls_upon_walls(&map, SearchScope::WholeMap, None, &is_wall).is_empty());
    }

    #[test]
    fn monster_search_matches_name_case_insensitively_with_limit() {
        use rme_core::{SpawnArea, SpawnedCreature};

        let creature = |name: &str, x: i32, y: i32, z: i32| SpawnedCreature {
            name: name.to_owned(),
            x,
            y,
            z,
            ..SpawnedCreature::default()
        };
        let map = Map {
            monster_spawns: vec![
                SpawnArea {
                    center: Position::new(100, 100, 7),
                    radius: 5,
                    creatures: vec![creature("Dragon", 1, 0, 7), creature("Rat", 0, 1, 7)],
                    ..Default::default()
                },
                SpawnArea {
                    center: Position::new(200, 200, 8),
                    radius: 5,
                    creatures: vec![creature("dragon", -2, 3, 8)],
                    ..Default::default()
                },
            ],
            ..Map::default()
        };
        let found = find_monsters(&map, "DRAGON", 0);
        assert_eq!(found.hits.len(), 2);
        assert_eq!(found.hits[0].position, Position::new(101, 100, 7));
        assert_eq!(found.hits[1].position, Position::new(198, 203, 8));
        let capped = find_monsters(&map, "dragon", 1);
        assert_eq!(capped.hits.len(), 1);
        assert!(capped.truncated);
        assert!(find_monsters(&map, "Dragon Lord", 0).hits.is_empty());

        let names = ["Dragon", "Dragon Lord", "Rat"];
        assert_eq!(
            filter_monster_names(&names, "drag"),
            vec!["Dragon", "Dragon Lord"]
        );
        assert_eq!(filter_monster_names(&names, "").len(), 3);
        assert!(filter_monster_names(&names, "orc").is_empty());
    }

    #[test]
    fn export_matches_result_window_format() {
        let results = vec![
            ("UID:9 thing".to_owned(), Position::new(10, 11, 7)),
            ("Rat".to_owned(), Position::new(100, 100, 8)),
        ];
        assert_eq!(
            export_search_results(&results, "4.0.0"),
            "Generated by Remere's Map Editor 4.0.0\n\
             =============================================\n\n\
             UID:9 thing (10,11,7)\nRat (100,100,8)\n"
        );
    }

    #[test]
    fn result_window_pane_lifecycle() {
        let a = Position::new(10, 11, 7);
        let b = Position::new(100, 100, 8);
        let mut window = SearchResultWindow::new();
        // HideSearchWindow before creation is a no-op.
        window.hide();
        assert!(!window.is_created());
        assert!(!window.is_visible());

        // ShowSearchWindow creates and shows; the search caller
        // sequence replaces rows even with an empty result.
        window.replace_results(vec![("Rat".to_owned(), a), ("Dragon".to_owned(), b)]);
        assert!(window.is_created());
        assert!(window.is_visible());
        assert_eq!(window.len(), 2);
        assert_eq!(search_result_label("Rat", a), "Rat (10,11,7)");

        // Single selection; click hands back the position.
        assert_eq!(window.click(1), Some(b));
        assert_eq!(window.selected(), Some(1));
        assert_eq!(window.click(2), None);
        assert_eq!(window.selected(), Some(1));

        // Closing the pane keeps rows and selection; the next
        // search re-shows, clears and refills (selection gone).
        window.hide();
        assert!(!window.is_visible());
        assert_eq!(window.len(), 2);
        assert_eq!(window.selected(), Some(1));
        window.replace_results(Vec::new());
        assert!(window.is_visible());
        assert!(window.is_empty());
        assert_eq!(window.selected(), None);
        // Export of the empty list is the header only, and the
        // Clear button leaves the pane open.
        assert_eq!(
            window.export("4.0.0"),
            "Generated by Remere's Map Editor 4.0.0\n\
             =============================================\n\n"
        );
        window.add_position("PZ", a);
        window.clear();
        assert!(window.is_visible());
        assert!(window.is_empty());
    }
}
