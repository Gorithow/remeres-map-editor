//! `MonsterPalettePanel` + `MonsterListBox` (`palette_monster.cpp/.h`):
//! the monster palette's headless state — tileset choice, name
//! search, sorted monster list, ticked monsters for Place Spawn,
//! the Place Monster / Place Spawn toggles and the four spins —
//! with the original's selection quirks kept exact. Tileset
//! contents come from `Materials::createOtherTileset` + `OnUpdate`
//! (see `rme_data::MaterialsDatabase::monster_tileset_groups`);
//! this module owns what the panel does with them. The panel
//! selection/toggles are separate from the GUI's current brush:
//! several handlers (search, `OnUpdate`) move the panel without
//! calling `g_gui.SelectBrush()`.

use crate::palette_common::{
    spawn_size_spin, MonsterSearchState, MONSTER_SPAWN_TIME_SPIN, MONSTER_WEIGHT_SPIN,
    SPAWN_DENSITY_SPIN,
};

/// Static-box titles, in construction order.
pub const MONSTERS_BOX_TITLE: &str = "Monsters";
pub const BRUSHES_BOX_TITLE: &str = "Brushes";
/// The ticked box title carries the tick count (`UpdateTicked`).
pub fn ticked_box_title(count: usize) -> String {
    format!("Ticked ({count})")
}
/// Search field hint and button label.
pub const SEARCH_HINT: &str = "Search name";
pub const SEARCH_BUTTON_LABEL: &str = "Search";
pub const UNTICK_ALL_LABEL: &str = "Untick all";
/// Toggle-button labels.
pub const PLACE_MONSTER_LABEL: &str = "Place Monster";
pub const PLACE_SPAWN_LABEL: &str = "Place Spawn";
/// Spin labels in grid (construction) order: time, size,
/// density, weight.
pub const SPAWN_TIME_LABEL: &str = "Spawn time";
pub const SPAWN_SIZE_LABEL: &str = "Spawn size";
pub const SPAWN_DENSITY_LABEL: &str = "Spawn density %";
pub const DEFAULT_WEIGHT_LABEL: &str = "Default weight %";
/// Tooltips, verbatim from the constructor.
pub const TILESET_TOOLTIP: &str = "Group of monsters to show in the list.";
pub const SEARCH_TOOLTIP: &str = "Type part of a monster name and press Enter to filter the list.\nClear it and press Enter to show the whole group again.";
pub const SEARCH_BUTTON_TOOLTIP: &str = "Filter the list by the name typed on the left.";
pub const MONSTER_LIST_TOOLTIP: &str = "Click a monster to place it with Place Monster.\nTick its box (or select it and press Space) to add it to the monsters Place Spawn uses.";
pub const TICKED_LIST_TOOLTIP: &str = "Monsters Place Spawn picks from, in the order you ticked them.\nUntick one, double-click it or press Delete to remove it.";
pub const UNTICK_ALL_TOOLTIP: &str = "Untick every monster.";
pub const SPAWN_TIME_TOOLTIP: &str =
    "Seconds before a killed monster respawns.\nAlso used for monsters placed with Place Monster.";
pub const SPAWN_SIZE_TOOLTIP: &str =
    "Spawn radius in tiles: 1 covers 3x3 tiles, 2 covers 5x5, and so on.";
pub const SPAWN_DENSITY_TOOLTIP: &str = "Share of the tiles in the spawn's square that get a monster when you place a spawn with Place Spawn.\nEach of those tiles gets one random monster from the ticked ones; tiles without ground are skipped.\nWith nothing ticked, Place Spawn places an empty spawn.";
pub const DEFAULT_WEIGHT_TOOLTIP: &str = "Weight given to monsters you place, and to monsters loaded without a weight.\nIt only matters when several monsters stand on the same tile of a spawn: at each respawn the server picks one of them, each with a chance of its weight divided by the sum of their weights.";
pub const PLACE_MONSTER_TOOLTIP: &str = "Place the selected monster on the map.\nIf the tile is not inside a spawn, a spawn of size 1 is added around it.";
pub const PLACE_SPAWN_TOOLTIP: &str =
    "Place a spawn of the chosen size, filled with ticked monsters by Spawn density.";

/// `MonsterListBox` best-size rows: the main list asks for 4,
/// the ticked list for 3; both ask for 100 DIP of width so the
/// longest name never widens the palette.
pub const MONSTER_LIST_BEST_ROWS: i32 = 4;
pub const TICKED_LIST_BEST_ROWS: i32 = 3;
pub const LIST_BEST_WIDTH_DIP: i32 = 100;
/// Row height (`OnMeasureItem`): the 32px sprite or the font,
/// whichever is taller, plus 2.
pub fn monster_row_height(char_height: i32) -> i32 {
    char_height.max(32) + 2
}
/// `DoGetBestClientSize`.
pub fn monster_list_best_size(best_rows: i32, char_height: i32) -> (i32, i32) {
    (
        LIST_BEST_WIDTH_DIP,
        best_rows * monster_row_height(char_height),
    )
}
/// The selection highlight starts right of the tick box
/// (`OnDrawBackground`: checkbox right + 1 + 2 DIP), so the box
/// stays readable on a selected row. `checkbox_right` is the
/// row-relative right edge of the native checkbox.
pub fn monster_highlight_left(checkbox_right: i32) -> i32 {
    checkbox_right + 1 + 2
}
/// A tick-box click is any click at or left of the checkbox
/// right edge + 4 DIP (`OnMouseClick`); it only ticks, it does
/// not select the row.
pub fn monster_checkbox_hit(x: i32, checkbox_right: i32) -> bool {
    x <= checkbox_right + 4
}

/// Which sprite a row draws (`DrawMonsterSprite`): the look
/// item's sprite when `lookItem != 0`, else the creature sprite
/// for the look type — 0 becomes 197 (the Carl-bot tribute).
/// No monster type draws nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MonsterRowSprite {
    None,
    Item(u32),
    Creature(u32),
}

pub fn monster_row_sprite(has_type: bool, look_item: u32, look_type: u32) -> MonsterRowSprite {
    if !has_type {
        MonsterRowSprite::None
    } else if look_item != 0 {
        MonsterRowSprite::Item(look_item)
    } else {
        MonsterRowSprite::Creature(if look_type == 0 { 197 } else { look_type })
    }
}

/// One raw tileset handed to `OnUpdate`: its name and, when it
/// has a `TILESET_MONSTER` category, that category's monster
/// brush names in brushlist order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MonsterTilesetSource {
    pub name: String,
    pub category: Option<Vec<String>>,
}

/// One entry of the tileset choice after `OnUpdate`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MonsterTilesetEntry {
    pub label: String,
    pub names: Vec<String>,
}

/// A brush handed to `SelectBrush`: a monster brush by type
/// name, the spawn-monster brush, anything else, or null.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MonsterSelectTarget<'a> {
    Monster(&'a str),
    SpawnMonster,
    Other,
    None,
}

/// What `GetSelectedBrush` returns, side effects split out:
/// Place Monster pushes the spawn time into the GUI
/// (`SetSpawnMonsterTime`) and writes no settings; Place Spawn
/// writes radius, time and density (in that order) and hands
/// the ticked monsters to the spawn brush. Neither toggle
/// pressed — or Place Monster with an empty list — is null.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MonsterSelectedBrush {
    Monster {
        name: String,
        spawn_time_to_gui: i32,
    },
    Spawn {
        settings_writes: Vec<(&'static str, i32)>,
        monsters: Vec<String>,
    },
    None,
}

/// What a tick change does beyond the tick itself
/// (`ToggleTicked` + `UpdateTicked`): the ticked list is
/// refilled (its selection clears), the box label and Untick
/// all enablement follow the count, a newly ticked monster is
/// scrolled into view, and the spawn brush is re-fed only
/// while it is the GUI's current brush.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TickedUpdate {
    pub added: bool,
    pub scroll_to_last: bool,
    pub spawn_brush_monsters: Option<Vec<String>>,
}

/// The panel state. Toggle values are kept separately, as in
/// the original: both can be off (fresh panel, or no tilesets),
/// and `GetSelectedBrush` checks Place Monster first. The
/// Place Monster enabled state is likewise its own value: it
/// only moves in `SelectMonsterBrush` / the no-tilesets branch,
/// so a search that empties the list leaves it enabled (and
/// clicking it then flips to Place Spawn).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MonsterPalettePanel {
    tilesets: Vec<MonsterTilesetEntry>,
    tileset_index: Option<usize>,
    /// `monster_list` contents: the chosen tileset filtered by
    /// the applied search, `FillMonsterList` order.
    monster_list: Vec<String>,
    monster_index: Option<usize>,
    /// `ticked_list` contents (tick order) and its selection,
    /// cleared by every `UpdateTicked` refill.
    ticked: Vec<String>,
    ticked_index: Option<usize>,
    monster_button_enabled: bool,
    monster_button_value: bool,
    spawn_button_value: bool,
    search: MonsterSearchState,
    spawn_time: i32,
    spawn_size: i32,
    spawn_density: i32,
    default_weight: i32,
    max_spawn_radius: i32,
    handling_event: bool,
    /// `MonsterListBox::last_clicked` of the main list.
    last_clicked: Option<String>,
}

impl MonsterPalettePanel {
    /// Construction: spins seeded from the settings (time
    /// 0..=86400, size 1..=`MAX_SPAWN_MONSTER_RADIUS`, density
    /// and weight 0..=100, all clamped by their ranges), Untick
    /// all disabled, then `OnUpdate()` runs.
    pub fn new(
        default_spawn_time: i32,
        current_spawn_radius: i32,
        max_spawn_radius: i32,
        spawn_density: i32,
        default_weight: i32,
        sources: Vec<MonsterTilesetSource>,
    ) -> Self {
        let mut panel = Self {
            tilesets: Vec::new(),
            tileset_index: None,
            monster_list: Vec::new(),
            monster_index: None,
            ticked: Vec::new(),
            ticked_index: None,
            monster_button_enabled: true,
            monster_button_value: false,
            spawn_button_value: false,
            search: MonsterSearchState::default(),
            spawn_time: MONSTER_SPAWN_TIME_SPIN.clamp(default_spawn_time),
            spawn_size: spawn_size_spin(max_spawn_radius).clamp(current_spawn_radius),
            spawn_density: SPAWN_DENSITY_SPIN.clamp(spawn_density),
            default_weight: MONSTER_WEIGHT_SPIN.clamp(default_weight),
            max_spawn_radius,
            handling_event: false,
            last_clicked: None,
        };
        panel.on_update(sources, false);
        panel
    }

    /// `OnUpdate`: rebuild the choice — "All" (the "Others"
    /// tileset's category, shown even when empty, absent when
    /// Others has no monster category) first, then every other
    /// non-empty category in case-insensitive label order —
    /// forget ticked monsters listed nowhere in the choice,
    /// refresh the ticked list, and `SelectTileset(0)`. The
    /// search field text survives; the applied filter does not.
    /// `spawn_brush_current` is `g_gui.GetCurrentBrush() ==
    /// g_gui.spawn_brush` for the `UpdateTicked` re-feed.
    pub fn on_update(
        &mut self,
        sources: Vec<MonsterTilesetSource>,
        spawn_brush_current: bool,
    ) -> Option<Vec<String>> {
        let mut all: Option<Vec<String>> = None;
        let mut entries: Vec<MonsterTilesetEntry> = Vec::new();
        for source in sources {
            if source.name == "Others" {
                all = source.category;
            } else if let Some(names) = source.category.filter(|names| !names.is_empty()) {
                entries.push(MonsterTilesetEntry {
                    label: source.name,
                    names,
                });
            }
        }
        entries.sort_by_key(|entry| entry.label.to_ascii_lowercase());
        self.tilesets.clear();
        if let Some(names) = all {
            self.tilesets.push(MonsterTilesetEntry {
                label: "All".to_owned(),
                names,
            });
        }
        self.tilesets.extend(entries);
        self.tileset_index = None;
        let listed: Vec<String> = self
            .tilesets
            .iter()
            .flat_map(|entry| entry.names.iter().cloned())
            .collect();
        self.ticked.retain(|name| listed.contains(name));
        let spawn_feed = self.update_ticked(spawn_brush_current);
        self.select_tileset(0);
        spawn_feed
    }

    /// `SelectTileset`: refill unfiltered (the applied search
    /// clears, the field text stays), select the first monster
    /// — flipping the toggles via `SelectMonsterBrush` — and
    /// set the choice selection. With no tilesets at all the
    /// list empties and Place Monster disables, but the
    /// toggles keep their values. An index past the choice is
    /// the original's out-of-bounds `GetClientData`; modelled
    /// as a no-op.
    pub fn select_tileset(&mut self, index: usize) {
        if self.tilesets.is_empty() {
            self.monster_list.clear();
            self.monster_index = None;
            self.monster_button_enabled = false;
            return;
        }
        if index >= self.tilesets.len() {
            return;
        }
        self.tileset_index = Some(index);
        self.search.show_whole_tileset();
        self.fill_monster_list("");
        self.select_monster_index(0);
    }

    /// `FillMonsterList`: the chosen category's monsters that
    /// match the (already lower-cased) search — regex over the
    /// lower-cased name, substring fallback for patterns that
    /// do not compile — stable-sorted case-insensitively.
    /// Refilling clears the list selection (`SetMonsters`).
    fn fill_monster_list(&mut self, search_lower: &str) {
        let mut names: Vec<String> = match self
            .tileset_index
            .and_then(|index| self.tilesets.get(index))
        {
            Some(entry) => entry
                .names
                .iter()
                .filter(|name| rme_data::monster_name_matches(name, search_lower))
                .cloned()
                .collect(),
            None => Vec::new(),
        };
        names.sort_by_key(|name| name.to_ascii_lowercase());
        self.monster_list = names;
        self.monster_index = None;
    }

    /// `SelectMonster(size_t)`: select the row (when the list
    /// is non-empty; an index past the end is the original's
    /// unchecked `SetSelection`, modelled as no selection) and
    /// flip to the Place Monster toggle.
    pub fn select_monster_index(&mut self, index: usize) {
        if !self.monster_list.is_empty() {
            self.monster_index = (index < self.monster_list.len()).then_some(index);
        }
        self.select_monster_brush();
    }

    /// `SelectMonster(std::string)`: the row is found by exact
    /// name (`FindMonster` compares `wxString`s, unlike the NPC
    /// palette's case-insensitive `SetStringSelection`),
    /// falling back to row 0.
    pub fn select_monster_name(&mut self, name: &str) {
        if !self.monster_list.is_empty() {
            self.monster_index = Some(
                self.monster_list
                    .iter()
                    .position(|listed| listed == name)
                    .unwrap_or(0),
            );
        }
        self.select_monster_brush();
    }

    /// `SelectMonsterBrush`: with monsters listed, enable and
    /// press Place Monster and release Place Spawn; with an
    /// empty list, disable Place Monster and select Place
    /// Spawn instead.
    pub fn select_monster_brush(&mut self) {
        if self.monster_list.is_empty() {
            self.monster_button_enabled = false;
            self.select_spawn_brush();
        } else {
            self.monster_button_enabled = true;
            self.monster_button_value = true;
            self.spawn_button_value = false;
        }
    }

    /// `SelectSpawnBrush`: release Place Monster, press Place
    /// Spawn; the enabled state is untouched.
    pub fn select_spawn_brush(&mut self) {
        self.monster_button_value = false;
        self.spawn_button_value = true;
    }

    /// `SelectFirstBrush`.
    pub fn select_first_brush(&mut self) {
        self.select_monster_brush();
    }

    /// `OnChangeMonsterNameSearch` (Enter or the Search
    /// button): the lower-cased field text applies. With no
    /// tileset chosen it does nothing at all. An empty search
    /// reselects the whole tileset (first monster, toggle
    /// flip) — still without a GUI brush reselection. A
    /// non-empty search refills filtered and keeps the
    /// selected monster selected only if it is still listed;
    /// otherwise the selection clears (so a later
    /// `GetSelectedBrush` falls back to row 0) and the
    /// toggles/enablement stay as they were.
    pub fn apply_search(&mut self) {
        let Some(index) = self.tileset_index else {
            return;
        };
        if self.search.apply() {
            self.select_tileset(index);
            return;
        }
        let selected = self.selected_monster_name().map(str::to_owned);
        let applied = self.search.applied.clone();
        self.fill_monster_list(&applied);
        self.monster_index =
            selected.and_then(|name| self.monster_list.iter().position(|listed| listed == &name));
    }

    /// `ToggleTicked`: append in tick order, or remove. The
    /// ticked list refills (selection clears) either way.
    pub fn toggle_ticked(&mut self, name: &str, spawn_brush_current: bool) -> TickedUpdate {
        let added = match self.ticked.iter().position(|ticked| ticked == name) {
            Some(index) => {
                self.ticked.remove(index);
                false
            }
            None => {
                self.ticked.push(name.to_owned());
                true
            }
        };
        let spawn_brush_monsters = self.update_ticked(spawn_brush_current);
        TickedUpdate {
            added,
            scroll_to_last: added,
            spawn_brush_monsters,
        }
    }

    /// `OnClickUntickAll`.
    pub fn untick_all(&mut self, spawn_brush_current: bool) -> Option<Vec<String>> {
        self.ticked.clear();
        self.update_ticked(spawn_brush_current)
    }

    /// `UpdateTicked`'s spawn-brush re-feed.
    fn update_ticked(&mut self, spawn_brush_current: bool) -> Option<Vec<String>> {
        self.ticked_index = None;
        spawn_brush_current.then(|| self.ticked.clone())
    }

    /// A tick-box click on the main list (`MonsterListBox::
    /// OnMouseClick`): the first click ticks; the double-click
    /// half ticks again only when the same monster is still
    /// under the mouse (unticking from the ticked list removes
    /// the row, so the second half lands on a different
    /// monster and is swallowed). Returns the name to tick, or
    /// `None` when the click is swallowed. A non-checkbox
    /// click clears the remembered monster and selects the
    /// row as usual (`event.Skip()`).
    pub fn checkbox_click(&mut self, name: &str, double_click: bool) -> Option<String> {
        let tick = !double_click || self.last_clicked.as_deref() == Some(name);
        self.last_clicked = Some(name.to_owned());
        tick.then(|| name.to_owned())
    }

    pub fn row_click(&mut self) {
        self.last_clicked = None;
    }

    /// `GetSelectedBrush`: Place Monster with no selection
    /// falls back to row 0; with an empty list it is null and
    /// pushes no spawn time.
    pub fn selected_brush(&self) -> MonsterSelectedBrush {
        if self.monster_button_value {
            match self
                .monster_index
                .and_then(|index| self.monster_list.get(index))
                .or_else(|| self.monster_list.first())
            {
                Some(name) => MonsterSelectedBrush::Monster {
                    name: name.clone(),
                    spawn_time_to_gui: self.spawn_time,
                },
                None => MonsterSelectedBrush::None,
            }
        } else if self.spawn_button_value {
            MonsterSelectedBrush::Spawn {
                settings_writes: vec![
                    ("CURRENT_SPAWN_MONSTER_RADIUS", self.spawn_size),
                    ("DEFAULT_SPAWN_MONSTER_TIME", self.spawn_time),
                    ("SPAWN_MONSTER_DENSITY", self.spawn_density),
                ],
                monsters: self.ticked.clone(),
            }
        } else {
            MonsterSelectedBrush::None
        }
    }

    /// `SelectBrush`: a monster brush is looked up in the
    /// current tileset's brushlist first — refilling the whole
    /// tileset when the search hides it from the list — then
    /// in the other tilesets in choice order, skipping the
    /// current one. The spawn brush just flips the toggles.
    /// Null and foreign brushes fail untouched. Membership is
    /// by brush identity in the original; here by exact name.
    pub fn select_brush(&mut self, target: MonsterSelectTarget<'_>) -> bool {
        match target {
            MonsterSelectTarget::None | MonsterSelectTarget::Other => false,
            MonsterSelectTarget::SpawnMonster => {
                self.select_spawn_brush();
                true
            }
            MonsterSelectTarget::Monster(name) => {
                if let Some(current) = self.tileset_index {
                    if self
                        .tilesets
                        .get(current)
                        .is_some_and(|entry| entry.names.iter().any(|listed| listed == name))
                    {
                        if !self.monster_list.iter().any(|listed| listed == name) {
                            self.select_tileset(current);
                        }
                        self.select_monster_name(name);
                        return true;
                    }
                }
                for index in 0..self.tilesets.len() {
                    if self.tileset_index == Some(index) {
                        continue;
                    }
                    if self.tilesets[index]
                        .names
                        .iter()
                        .any(|listed| listed == name)
                    {
                        self.select_tileset(index);
                        self.select_monster_name(name);
                        return true;
                    }
                }
                false
            }
        }
    }

    /// `OnUpdateBrushSize`: the GUI brush size writes straight
    /// into the spawn-size spin (clamped); shape is ignored.
    pub fn on_update_brush_size(&mut self, size: i32) {
        self.spawn_size = spawn_size_spin(self.max_spawn_radius).clamp(size);
    }

    /// `OnSwitchIn`: activate the palette and push the
    /// spawn-size spin into the GUI brush size; returns it.
    pub fn on_switch_in(&self) -> i32 {
        self.spawn_size
    }

    /// `OnChangeSpawnMonsterTime`: activate the palette and
    /// push the value to `GUI::SetSpawnMonsterTime`; no
    /// settings write. Returns the value to push.
    pub fn on_change_spawn_time(&mut self, position: i32) -> i32 {
        self.spawn_time = MONSTER_SPAWN_TIME_SPIN.clamp(position);
        self.spawn_time
    }

    /// `OnChangeSpawnMonsterSize`: guarded by `handling_event`
    /// against the `SetBrushSize` broadcast bouncing back;
    /// returns the size to push, or `None` re-entrantly.
    pub fn on_change_spawn_size(&mut self, position: i32) -> Option<i32> {
        if self.handling_event {
            return None;
        }
        self.handling_event = true;
        self.spawn_size = spawn_size_spin(self.max_spawn_radius).clamp(position);
        let size = self.spawn_size;
        self.handling_event = false;
        Some(size)
    }

    /// The density spin has no event handler at all: changing
    /// it only moves the spin — the setting (and so the spawn
    /// brush's density, read from the setting at draw time)
    /// updates on the next `GetSelectedBrush`.
    pub fn on_change_spawn_density(&mut self, position: i32) {
        self.spawn_density = SPAWN_DENSITY_SPIN.clamp(position);
    }

    /// `OnChangeDefaultMonsterWeight`: writes the setting on
    /// every change, without activating the palette. Returns
    /// the `(key, value)` write.
    pub fn on_change_default_weight(&mut self, position: i32) -> (&'static str, i32) {
        self.default_weight = MONSTER_WEIGHT_SPIN.clamp(position);
        ("MONSTER_DEFAULT_WEIGHT", self.default_weight)
    }

    pub fn tilesets(&self) -> &[MonsterTilesetEntry] {
        &self.tilesets
    }
    pub fn tileset_index(&self) -> Option<usize> {
        self.tileset_index
    }
    pub fn monster_list(&self) -> &[String] {
        &self.monster_list
    }
    pub fn monster_index(&self) -> Option<usize> {
        self.monster_index
    }
    pub fn selected_monster_name(&self) -> Option<&str> {
        self.monster_index
            .and_then(|index| self.monster_list.get(index))
            .map(String::as_str)
    }
    pub fn ticked(&self) -> &[String] {
        &self.ticked
    }
    pub fn ticked_index(&self) -> Option<usize> {
        self.ticked_index
    }
    pub fn select_ticked_index(&mut self, index: usize) {
        self.ticked_index = (index < self.ticked.len()).then_some(index);
    }
    pub fn untick_all_enabled(&self) -> bool {
        !self.ticked.is_empty()
    }
    pub fn monster_button_enabled(&self) -> bool {
        self.monster_button_enabled
    }
    pub fn monster_button_value(&self) -> bool {
        self.monster_button_value
    }
    pub fn spawn_button_value(&self) -> bool {
        self.spawn_button_value
    }
    pub fn search_mut(&mut self) -> &mut MonsterSearchState {
        &mut self.search
    }
    pub fn search(&self) -> &MonsterSearchState {
        &self.search
    }
    pub fn spawn_time(&self) -> i32 {
        self.spawn_time
    }
    /// `GetSelectedBrushSize`: the spawn-size spin, whatever
    /// toggle is pressed.
    pub fn selected_brush_size(&self) -> i32 {
        self.spawn_size
    }
    pub fn spawn_density(&self) -> i32 {
        self.spawn_density
    }
    pub fn default_weight(&self) -> i32 {
        self.default_weight
    }
}

/// `OnSize` field grid: labels sit beside their fields (2
/// columns) while the grid fits the widest label + gap +
/// widest field, and above them (1 column) when narrower.
pub fn monster_field_columns(
    grid_width: i32,
    label_width: i32,
    gap: i32,
    field_width: i32,
) -> usize {
    if grid_width >= label_width + gap + field_width {
        2
    } else {
        1
    }
}

/// `OnSize` brush buttons: one row of two equal buttons while
/// the sizer fits twice the wider button's best width + gap,
/// two rows otherwise.
pub fn monster_button_columns(sizer_width: i32, button_width: i32, gap: i32) -> usize {
    if sizer_width >= button_width * 2 + gap {
        2
    } else {
        1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source(name: &str, names: Option<&[&str]>) -> MonsterTilesetSource {
        MonsterTilesetSource {
            name: name.to_owned(),
            category: names.map(|names| names.iter().map(|n| (*n).to_owned()).collect()),
        }
    }

    fn sample_sources() -> Vec<MonsterTilesetSource> {
        vec![
            source("Zoo", Some(&["zebra"])),
            source("Others", Some(&["Rat", "dragon", "Cave Rat"])),
            source("animals", Some(&["Rat", "snake"])),
            source("Empty", Some(&[])),
            source("NoCategory", None),
        ]
    }

    fn sample_panel() -> MonsterPalettePanel {
        MonsterPalettePanel::new(60, 2, 30, 10, 100, sample_sources())
    }

    #[test]
    fn construction_on_update_search_and_toggles() {
        assert_eq!(MONSTERS_BOX_TITLE, "Monsters");
        assert_eq!(ticked_box_title(0), "Ticked (0)");
        assert_eq!(
            [
                SPAWN_TIME_LABEL,
                SPAWN_SIZE_LABEL,
                SPAWN_DENSITY_LABEL,
                DEFAULT_WEIGHT_LABEL
            ],
            [
                "Spawn time",
                "Spawn size",
                "Spawn density %",
                "Default weight %"
            ]
        );
        // OnUpdate: All first, then non-empty groups in
        // case-insensitive order; list sorted the same way,
        // first row selected, Place Monster pressed.
        let mut panel = sample_panel();
        let labels: Vec<&str> = panel.tilesets().iter().map(|e| e.label.as_str()).collect();
        assert_eq!(labels, ["All", "animals", "Zoo"]);
        assert_eq!(panel.tileset_index(), Some(0));
        assert_eq!(panel.monster_list(), ["Cave Rat", "dragon", "Rat"]);
        assert_eq!(panel.selected_monster_name(), Some("Cave Rat"));
        assert!(panel.monster_button_enabled() && panel.monster_button_value());
        assert!(!panel.spawn_button_value());
        assert_eq!(panel.on_switch_in(), 2);

        // Spin seeds clamp.
        let clamped = MonsterPalettePanel::new(99_999, 99, 30, 101, -1, vec![]);
        assert_eq!(clamped.spawn_time(), 86400);
        assert_eq!(clamped.selected_brush_size(), 30);
        assert_eq!(clamped.spawn_density(), 100);
        assert_eq!(clamped.default_weight(), 0);
        // No tilesets: list empty, button disabled, both
        // toggles keep their off values, brush null.
        assert_eq!(clamped.tileset_index(), None);
        assert!(!clamped.monster_button_enabled());
        assert!(!clamped.monster_button_value() && !clamped.spawn_button_value());
        assert_eq!(clamped.selected_brush(), MonsterSelectedBrush::None);

        // Tileset change selects its first monster and flips
        // back to Place Monster even from Place Spawn.
        panel.select_spawn_brush();
        panel.select_tileset(1);
        assert_eq!(panel.selected_monster_name(), Some("Rat"));
        assert!(panel.monster_button_value() && !panel.spawn_button_value());
        panel.select_tileset(9);
        assert_eq!(panel.tileset_index(), Some(1), "out of range is a no-op");

        // Search: typing does not filter; Enter applies the
        // lower-cased regex, keeping the selection only while
        // listed. Filtering the selection out clears it, the
        // toggle/enablement stay, and GetSelectedBrush falls
        // back to row 0.
        panel.select_tileset(0);
        panel.select_monster_name("Rat");
        panel.search_mut().text = "DRAGON".to_owned();
        assert_eq!(panel.monster_list().len(), 3);
        panel.apply_search();
        assert_eq!(panel.monster_list(), ["dragon"]);
        assert_eq!(panel.monster_index(), None);
        assert!(panel.monster_button_enabled() && panel.monster_button_value());
        assert_eq!(
            panel.selected_brush(),
            MonsterSelectedBrush::Monster {
                name: "dragon".to_owned(),
                spawn_time_to_gui: 60,
            }
        );
        // A search matching nothing leaves Place Monster
        // enabled and pressed; clicking it (SelectMonsterBrush)
        // disables it and flips to Place Spawn.
        panel.search_mut().text = "nomatch".to_owned();
        panel.apply_search();
        assert!(panel.monster_list().is_empty());
        assert!(panel.monster_button_enabled());
        assert_eq!(panel.selected_brush(), MonsterSelectedBrush::None);
        panel.select_monster_brush();
        assert!(!panel.monster_button_enabled());
        assert!(panel.spawn_button_value() && !panel.monster_button_value());
        // Empty search reselects the whole tileset: first
        // monster, Place Monster back on, field text kept.
        panel.search_mut().text = String::new();
        panel.apply_search();
        assert_eq!(panel.selected_monster_name(), Some("Cave Rat"));
        assert!(panel.monster_button_value() && panel.monster_button_enabled());
        // Tileset change clears the applied filter but keeps
        // the field text, so Enter re-applies it.
        panel.search_mut().text = "rat".to_owned();
        panel.apply_search();
        assert_eq!(panel.monster_list(), ["Cave Rat", "Rat"]);
        panel.select_tileset(0);
        assert_eq!(panel.monster_list().len(), 3);
        assert_eq!(panel.search().text, "rat");
        panel.apply_search();
        assert_eq!(panel.monster_list(), ["Cave Rat", "Rat"]);
        // SelectMonster(name) is exact-case with row-0 fallback.
        panel.select_monster_name("RAT");
        assert_eq!(panel.selected_monster_name(), Some("Cave Rat"));
        panel.select_monster_name("Rat");
        assert_eq!(panel.selected_monster_name(), Some("Rat"));
    }

    #[test]
    fn ticked_select_brush_spins_and_listbox() {
        let mut panel = sample_panel();
        // Tick order is kept; the spawn brush is re-fed only
        // while it is current; ticking scrolls to the new row
        // and clears the ticked selection.
        let update = panel.toggle_ticked("Rat", false);
        assert!(update.added && update.scroll_to_last);
        assert_eq!(update.spawn_brush_monsters, None);
        panel.toggle_ticked("dragon", true);
        panel.select_ticked_index(0);
        let update = panel.toggle_ticked("Rat", true);
        assert!(!update.added && !update.scroll_to_last);
        assert_eq!(update.spawn_brush_monsters, Some(vec!["dragon".to_owned()]));
        assert_eq!(panel.ticked(), ["dragon"]);
        assert_eq!(panel.ticked_index(), None);
        assert!(panel.untick_all_enabled());
        assert_eq!(ticked_box_title(panel.ticked().len()), "Ticked (1)");

        // Place Spawn persists radius/time/density in order and
        // hands over the ticked monsters; Place Monster only
        // pushes the spawn time.
        panel.on_change_spawn_density(25);
        panel.select_spawn_brush();
        assert_eq!(
            panel.selected_brush(),
            MonsterSelectedBrush::Spawn {
                settings_writes: vec![
                    ("CURRENT_SPAWN_MONSTER_RADIUS", 2),
                    ("DEFAULT_SPAWN_MONSTER_TIME", 60),
                    ("SPAWN_MONSTER_DENSITY", 25),
                ],
                monsters: vec!["dragon".to_owned()],
            }
        );
        // Weight writes on change; time/size push to the GUI.
        assert_eq!(
            panel.on_change_default_weight(40),
            ("MONSTER_DEFAULT_WEIGHT", 40)
        );
        assert_eq!(panel.on_change_spawn_time(120), 120);
        assert_eq!(panel.on_change_spawn_size(5), Some(5));
        panel.on_update_brush_size(0);
        assert_eq!(panel.selected_brush_size(), 1);

        // OnUpdate prunes ticks listed nowhere (here: no
        // tilesets at all prunes everything) and reselects.
        panel.toggle_ticked("Ghost", false);
        let feed = panel.on_update(vec![], true);
        assert_eq!(feed, Some(Vec::new()));
        assert!(panel.ticked().is_empty());
        assert!(!panel.untick_all_enabled());
        // Toggles keep their values with no tilesets.
        assert!(panel.spawn_button_value());

        // SelectBrush: current tileset first (refilling when
        // the search hides the monster), then choice order.
        let mut panel = sample_panel();
        panel.search_mut().text = "dragon".to_owned();
        panel.apply_search();
        assert_eq!(panel.monster_list(), ["dragon"]);
        assert!(panel.select_brush(MonsterSelectTarget::Monster("Rat")));
        assert_eq!(panel.tileset_index(), Some(0));
        assert_eq!(panel.monster_list().len(), 3, "hidden by search: refilled");
        assert_eq!(panel.selected_monster_name(), Some("Rat"));
        assert!(panel.select_brush(MonsterSelectTarget::Monster("snake")));
        assert_eq!(panel.tileset_index(), Some(1));
        assert_eq!(panel.selected_monster_name(), Some("snake"));
        // Visible in the current tileset: the applied search
        // is left alone.
        panel.select_tileset(0);
        panel.search_mut().text = "rat".to_owned();
        panel.apply_search();
        assert!(panel.select_brush(MonsterSelectTarget::Monster("Rat")));
        assert_eq!(panel.monster_list(), ["Cave Rat", "Rat"]);
        assert!(!panel.select_brush(MonsterSelectTarget::Monster("nobody")));
        assert!(!panel.select_brush(MonsterSelectTarget::Other));
        assert!(!panel.select_brush(MonsterSelectTarget::None));
        assert!(panel.select_brush(MonsterSelectTarget::SpawnMonster));
        assert!(panel.spawn_button_value());

        // Empty All still shows; an Others without a category
        // means no All at all.
        let panel = MonsterPalettePanel::new(
            60,
            1,
            30,
            10,
            100,
            vec![
                source("Others", Some(&[])),
                source("animals", Some(&["Rat"])),
            ],
        );
        assert_eq!(panel.tilesets()[0].label, "All");
        assert!(panel.monster_list().is_empty());
        assert!(panel.spawn_button_value() && !panel.monster_button_enabled());
        let panel = MonsterPalettePanel::new(
            60,
            1,
            30,
            10,
            100,
            vec![source("Others", None), source("animals", Some(&["Rat"]))],
        );
        assert_eq!(panel.tilesets()[0].label, "animals");

        // ListBox geometry, sprite choice, checkbox clicks.
        assert_eq!(monster_row_height(16), 34);
        assert_eq!(monster_row_height(40), 42);
        assert_eq!(
            monster_list_best_size(MONSTER_LIST_BEST_ROWS, 16),
            (100, 136)
        );
        assert_eq!(
            monster_list_best_size(TICKED_LIST_BEST_ROWS, 16),
            (100, 102)
        );
        assert_eq!(monster_highlight_left(20), 23);
        assert!(monster_checkbox_hit(24, 20));
        assert!(!monster_checkbox_hit(25, 20));
        assert_eq!(monster_row_sprite(false, 5, 6), MonsterRowSprite::None);
        assert_eq!(monster_row_sprite(true, 5, 6), MonsterRowSprite::Item(5));
        assert_eq!(
            monster_row_sprite(true, 0, 0),
            MonsterRowSprite::Creature(197)
        );
        assert_eq!(
            monster_row_sprite(true, 0, 6),
            MonsterRowSprite::Creature(6)
        );
        let mut panel = sample_panel();
        assert_eq!(panel.checkbox_click("Rat", false).as_deref(), Some("Rat"));
        // Double-click half on the same monster ticks again...
        assert_eq!(panel.checkbox_click("Rat", true).as_deref(), Some("Rat"));
        // ...but on a different monster (the row moved) it is
        // swallowed; a plain row click resets the memory.
        assert_eq!(panel.checkbox_click("dragon", true), None);
        panel.row_click();
        assert_eq!(panel.checkbox_click("dragon", true), None);

        // OnSize responsive columns.
        assert_eq!(monster_field_columns(200, 80, 8, 60), 2);
        assert_eq!(monster_field_columns(147, 80, 8, 60), 1);
        assert_eq!(monster_button_columns(200, 90, 4), 2);
        assert_eq!(monster_button_columns(183, 90, 4), 1);
    }
}
