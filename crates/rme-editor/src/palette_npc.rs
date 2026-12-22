//! `NpcPalettePanel` (`palette_npc.cpp/.h`): the NPC palette's
//! headless state — tileset choice, sorted NPC list, the
//! Place Npc / Place Spawn toggles and the spawntime / spawn-size
//! spins — with the original's selection quirks kept exact.
//! Tileset contents come from `Materials::createNpcTileset` +
//! `OnUpdate` (see `rme_data::MaterialsDatabase::npc_tileset_groups`);
//! this module owns what the panel does with them.

use crate::palette_common::{spawn_size_spin, NPC_SPAWN_TIME_SPIN};

/// Static-box title over the tileset choice + NPC list.
pub const NPCS_BOX_TITLE: &str = "Npcs";
/// Static-box title over the spins + brush toggles. The original
/// constructs it at 150x200 (the sizer then fits it).
pub const BRUSHES_BOX_TITLE: &str = "Brushes";
pub const BRUSHES_BOX_SIZE: (i32, i32) = (150, 200);
/// Grid labels, in construction order.
pub const SPAWNTIME_LABEL: &str = "Spawntime";
pub const SPAWN_SIZE_LABEL: &str = "Spawn size";
/// Toggle-button labels.
pub const PLACE_NPC_LABEL: &str = "Place Npc";
pub const PLACE_SPAWN_LABEL: &str = "Place Spawn";
/// Both spins are constructed 50x20 with arrow keys; the grid is
/// 3 columns, 10px gaps, column 1 growable.
pub const SPIN_SIZE: (i32, i32) = (50, 20);
pub const GRID_COLUMNS: usize = 3;
pub const GRID_GAP_PX: i32 = 10;
pub const GRID_GROWABLE_COLUMN: usize = 1;

/// One entry of the tileset choice: label plus the category's
/// brush names in brushlist order (the list box sorts its copy).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NpcTilesetEntry {
    pub label: String,
    pub names: Vec<String>,
}

/// A brush handed to `SelectBrush`: an NPC brush by type name,
/// the spawn-npc brush, anything else, or null.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NpcSelectTarget<'a> {
    Npc(&'a str),
    SpawnNpc,
    Other,
    None,
}

/// What `GetSelectedBrush` returns, with its side effects split
/// out: Place Npc pushes the spawntime into the GUI
/// (`SetSpawnNpcTime`) and writes no settings; Place Spawn
/// writes `CURRENT_SPAWN_NPC_RADIUS` then
/// `DEFAULT_SPAWN_NPC_TIME` (in that order).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NpcSelectedBrush {
    Npc {
        name: String,
        spawn_time_to_gui: i32,
    },
    Spawn {
        settings_writes: Vec<(&'static str, i32)>,
    },
    None,
}

/// The panel state. Toggle values are kept separately, as in the
/// original: both can be off (fresh panel, or no tilesets), and
/// `GetSelectedBrush` checks Place Npc first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NpcPalettePanel {
    tilesets: Vec<NpcTilesetEntry>,
    /// `tileset_choice->GetSelection()`: `None` is `wxNOT_FOUND`.
    tileset_index: Option<usize>,
    /// `npc_list` contents, `SortableListBox::Sort` order.
    npc_list: Vec<String>,
    npc_index: Option<usize>,
    npc_button_enabled: bool,
    npc_button_value: bool,
    spawn_button_value: bool,
    spawntime: i32,
    spawn_size: i32,
    max_spawn_radius: i32,
    handling_event: bool,
}

impl NpcPalettePanel {
    /// Construction: spins seeded from
    /// `DEFAULT_SPAWN_NPC_TIME` (0..=3600) and
    /// `CURRENT_SPAWN_NPC_RADIUS` (1..=`MAX_SPAWN_NPC_RADIUS`),
    /// clamped by the spin ranges, then `OnUpdate()` runs.
    pub fn new(
        default_spawn_time: i32,
        current_spawn_radius: i32,
        max_spawn_radius: i32,
        tilesets: Vec<NpcTilesetEntry>,
    ) -> Self {
        let mut panel = Self {
            tilesets: Vec::new(),
            tileset_index: None,
            npc_list: Vec::new(),
            npc_index: None,
            npc_button_enabled: true,
            npc_button_value: false,
            spawn_button_value: false,
            spawntime: NPC_SPAWN_TIME_SPIN.clamp(default_spawn_time),
            spawn_size: spawn_size_spin(max_spawn_radius).clamp(current_spawn_radius),
            max_spawn_radius,
            handling_event: false,
        };
        panel.on_update(tilesets);
        panel
    }

    /// `OnUpdate`: rebuild the choice (the caller supplies the
    /// `createNpcTileset` result in tileset-container order) and
    /// `SelectTileset(0)` — so an update always lands back on
    /// the first tileset, its first NPC and the Place Npc
    /// toggle (or Place Spawn when that list is empty), whatever
    /// was selected before. With no tilesets at all only the
    /// Place Npc button is disabled; the toggles keep their
    /// values and the choice selection is left alone.
    pub fn on_update(&mut self, tilesets: Vec<NpcTilesetEntry>) {
        self.tilesets = tilesets;
        self.select_tileset(0);
    }

    /// `SelectTileset`: refill the list from the category
    /// (sorted), select its first NPC — which flips the toggles
    /// via `SelectNpcBrush` — and only then set the choice
    /// selection. An index past the choice is the original's
    /// out-of-bounds `GetClientData`; modelled as a no-op.
    pub fn select_tileset(&mut self, index: usize) {
        if self.tilesets.is_empty() {
            self.npc_list.clear();
            self.npc_index = None;
            self.npc_button_enabled = false;
            return;
        }
        let Some(entry) = self.tilesets.get(index) else {
            return;
        };
        self.npc_list.clear();
        self.npc_index = None;
        self.npc_list = entry.names.clone();
        sort_npc_names(&mut self.npc_list);
        self.select_npc_index(0);
        self.tileset_index = Some(index);
    }

    /// `SelectNpc(size_t)`: select the row (when the list is
    /// non-empty; an index past the end is the original's
    /// unchecked `SetSelection`, modelled as keeping no
    /// selection) and flip to the Place Npc toggle.
    pub fn select_npc_index(&mut self, index: usize) {
        if !self.npc_list.is_empty() {
            self.npc_index = (index < self.npc_list.len()).then_some(index);
        }
        self.select_npc_brush();
    }

    /// `SelectNpc(std::string)`: `SetStringSelection` (wx
    /// `FindString` is case-insensitive by default), falling
    /// back to row 0 when the name is not listed.
    pub fn select_npc_name(&mut self, name: &str) {
        if !self.npc_list.is_empty() {
            self.npc_index = Some(
                self.npc_list
                    .iter()
                    .position(|listed| listed.eq_ignore_ascii_case(name))
                    .unwrap_or(0),
            );
        }
        self.select_npc_brush();
    }

    /// `SelectNpcBrush`: with NPCs listed, enable and press
    /// Place Npc and release Place Spawn; with an empty list,
    /// disable Place Npc and select Place Spawn instead.
    pub fn select_npc_brush(&mut self) {
        if self.npc_list.is_empty() {
            self.npc_button_enabled = false;
            self.select_spawn_npc_brush();
        } else {
            self.npc_button_enabled = true;
            self.npc_button_value = true;
            self.spawn_button_value = false;
        }
    }

    /// `SelectSpawnNpcBrush`: release Place Npc, press Place
    /// Spawn. The enabled state is untouched, so Place Npc can
    /// stay disabled while spawn is selected.
    pub fn select_spawn_npc_brush(&mut self) {
        self.npc_button_value = false;
        self.spawn_button_value = true;
    }

    /// `SelectFirstBrush`.
    pub fn select_first_brush(&mut self) {
        self.select_npc_brush();
    }

    /// `GetType` is `TILESET_NPC`; the panel's list and choice
    /// as the GUI shows them.
    pub fn tilesets(&self) -> &[NpcTilesetEntry] {
        &self.tilesets
    }

    pub fn tileset_index(&self) -> Option<usize> {
        self.tileset_index
    }

    pub fn npc_list(&self) -> &[String] {
        &self.npc_list
    }

    pub fn npc_index(&self) -> Option<usize> {
        self.npc_index
    }

    pub fn selected_npc_name(&self) -> Option<&str> {
        self.npc_index
            .and_then(|index| self.npc_list.get(index))
            .map(String::as_str)
    }

    pub fn npc_button_enabled(&self) -> bool {
        self.npc_button_enabled
    }

    pub fn npc_button_value(&self) -> bool {
        self.npc_button_value
    }

    pub fn spawn_button_value(&self) -> bool {
        self.spawn_button_value
    }

    pub fn spawntime(&self) -> i32 {
        self.spawntime
    }

    /// `GetSelectedBrushSize`: the spawn-size spin, whatever
    /// toggle is pressed.
    pub fn selected_brush_size(&self) -> i32 {
        self.spawn_size
    }

    /// `GetSelectedBrush`: Place Npc with an empty list (or no
    /// valid row) is null and pushes no spawntime; Place Spawn
    /// persists both spins; neither toggle pressed is null.
    pub fn selected_brush(&self) -> NpcSelectedBrush {
        if self.npc_button_value {
            match self.selected_npc_name() {
                Some(name) => NpcSelectedBrush::Npc {
                    name: name.to_owned(),
                    spawn_time_to_gui: self.spawntime,
                },
                None => NpcSelectedBrush::None,
            }
        } else if self.spawn_button_value {
            NpcSelectedBrush::Spawn {
                settings_writes: vec![
                    ("CURRENT_SPAWN_NPC_RADIUS", self.spawn_size),
                    ("DEFAULT_SPAWN_NPC_TIME", self.spawntime),
                ],
            }
        } else {
            NpcSelectedBrush::None
        }
    }

    /// `SelectBrush`: an NPC brush is looked up in the current
    /// tileset first (keeping it), then in the other tilesets
    /// in choice order, skipping the current one; found, that
    /// tileset and row are selected. The spawn brush just
    /// flips the toggles. Null and foreign brushes fail
    /// without touching the panel. Membership is by brush
    /// identity in the original; here by exact type name, and
    /// the row is then found case-insensitively, as
    /// `SelectNpc(name)` does.
    pub fn select_brush(&mut self, target: NpcSelectTarget<'_>) -> bool {
        match target {
            NpcSelectTarget::None | NpcSelectTarget::Other => false,
            NpcSelectTarget::SpawnNpc => {
                self.select_spawn_npc_brush();
                true
            }
            NpcSelectTarget::Npc(name) => {
                if let Some(current) = self.tileset_index {
                    if self
                        .tilesets
                        .get(current)
                        .is_some_and(|entry| entry.names.iter().any(|listed| listed == name))
                    {
                        self.select_npc_name(name);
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
                        self.select_npc_name(name);
                        return true;
                    }
                }
                false
            }
        }
    }

    /// `OnUpdateBrushSize`: the GUI brush size writes straight
    /// into the spawn-size spin (clamped to its range); the
    /// shape is ignored.
    pub fn on_update_brush_size(&mut self, size: i32) {
        self.spawn_size = spawn_size_spin(self.max_spawn_radius).clamp(size);
    }

    /// `OnSwitchIn`: activate the palette and push the
    /// spawn-size spin into the GUI brush size; returns that
    /// size.
    pub fn on_switch_in(&self) -> i32 {
        self.spawn_size
    }

    /// `OnChangeSpawnNpcTime`: the spin value (already in
    /// range) goes to `GUI::SetSpawnNpcTime`; no settings
    /// write here. Returns the value to push.
    pub fn on_change_spawn_time(&mut self, position: i32) -> i32 {
        self.spawntime = NPC_SPAWN_TIME_SPIN.clamp(position);
        self.spawntime
    }

    /// `OnChangeSpawnNpcSize`: guarded by `handling_event`
    /// against the `SetBrushSize` broadcast bouncing back;
    /// returns the size to push into the GUI, or `None` for a
    /// re-entrant call.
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
}

/// `SortableListBox::Sort`: insertion sort by
/// `wxString::CmpNoCase`, stable for equal names.
pub fn sort_npc_names(names: &mut [String]) {
    names.sort_by_key(|name| name.to_lowercase());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(label: &str, names: &[&str]) -> NpcTilesetEntry {
        NpcTilesetEntry {
            label: label.to_owned(),
            names: names.iter().map(|name| (*name).to_owned()).collect(),
        }
    }

    fn sample_panel() -> NpcPalettePanel {
        NpcPalettePanel::new(
            60,
            1,
            30,
            vec![
                entry("Cities", &["cipfried", "Al Dee", "benjamin"]),
                entry("NPCs", &["Zed", "amy"]),
            ],
        )
    }

    #[test]
    fn construction_on_update_and_layout_constants() {
        assert_eq!(NPCS_BOX_TITLE, "Npcs");
        assert_eq!(BRUSHES_BOX_TITLE, "Brushes");
        assert_eq!(BRUSHES_BOX_SIZE, (150, 200));
        assert_eq!(SPAWNTIME_LABEL, "Spawntime");
        assert_eq!(SPAWN_SIZE_LABEL, "Spawn size");
        assert_eq!(PLACE_NPC_LABEL, "Place Npc");
        assert_eq!(PLACE_SPAWN_LABEL, "Place Spawn");
        assert_eq!(SPIN_SIZE, (50, 20));
        assert_eq!(
            (GRID_COLUMNS, GRID_GAP_PX, GRID_GROWABLE_COLUMN),
            (3, 10, 1)
        );

        // Construction runs OnUpdate: first tileset, list sorted
        // case-insensitively, first row, Place Npc pressed.
        let panel = sample_panel();
        assert_eq!(panel.tileset_index(), Some(0));
        assert_eq!(panel.npc_list(), ["Al Dee", "benjamin", "cipfried"]);
        assert_eq!(panel.selected_npc_name(), Some("Al Dee"));
        assert!(panel.npc_button_enabled() && panel.npc_button_value());
        assert!(!panel.spawn_button_value());
        assert_eq!(panel.spawntime(), 60);
        assert_eq!(panel.selected_brush_size(), 1);
        assert_eq!(panel.on_switch_in(), 1);

        // Spin seeds clamp to their ranges.
        let clamped = NpcPalettePanel::new(99_999, 99, 30, vec![]);
        assert_eq!(clamped.spawntime(), 3600);
        assert_eq!(clamped.selected_brush_size(), 30);
        let clamped = NpcPalettePanel::new(-5, 0, 30, vec![]);
        assert_eq!(clamped.spawntime(), 0);
        assert_eq!(clamped.selected_brush_size(), 1);
    }

    #[test]
    fn empty_list_and_no_tilesets() {
        // Empty synthetic NPCs: Place Npc disabled, Place Spawn
        // selected by SelectNpcBrush.
        let mut panel = NpcPalettePanel::new(60, 2, 30, vec![entry("NPCs", &[])]);
        assert_eq!(panel.tileset_index(), Some(0));
        assert!(!panel.npc_button_enabled());
        assert!(!panel.npc_button_value() && panel.spawn_button_value());
        assert_eq!(panel.selected_npc_name(), None);
        // SelectFirstBrush on the empty list stays on spawn.
        panel.select_first_brush();
        assert!(panel.spawn_button_value());

        // No tilesets at all: only the button is disabled, the
        // toggles keep their (off) values, brush is null.
        let mut panel = NpcPalettePanel::new(60, 2, 30, vec![]);
        assert_eq!(panel.tileset_index(), None);
        assert!(!panel.npc_button_enabled());
        assert!(!panel.npc_button_value() && !panel.spawn_button_value());
        assert_eq!(panel.selected_brush(), NpcSelectedBrush::None);
        // An update that loses every tileset keeps a pressed
        // Place Spawn pressed.
        panel.select_spawn_npc_brush();
        panel.on_update(vec![]);
        assert!(panel.spawn_button_value());
        assert!(!panel.npc_button_enabled());

        // Switching to an empty tileset flips to spawn; back to
        // a filled one flips to Place Npc with its first row.
        let mut panel = sample_panel();
        panel.on_update(vec![entry("Cities", &["cipfried"]), entry("NPCs", &[])]);
        assert!(panel.npc_button_value());
        panel.select_tileset(1);
        assert!(panel.spawn_button_value() && !panel.npc_button_enabled());
        panel.select_tileset(0);
        assert!(panel.npc_button_value() && panel.npc_button_enabled());
        assert_eq!(panel.selected_npc_name(), Some("cipfried"));
        // Out-of-range tileset: modelled no-op.
        panel.select_tileset(9);
        assert_eq!(panel.tileset_index(), Some(0));
        assert_eq!(panel.selected_npc_name(), Some("cipfried"));
    }

    #[test]
    fn select_brush_search_order_and_fallbacks() {
        let mut panel = NpcPalettePanel::new(
            45,
            3,
            30,
            vec![
                entry("Cities", &["cipfried", "shared"]),
                entry("NPCs", &["shared", "zed"]),
                entry("Other", &["amy"]),
            ],
        );
        // In the current tileset: keep it, select the row.
        assert!(panel.select_brush(NpcSelectTarget::Npc("shared")));
        assert_eq!(panel.tileset_index(), Some(0));
        assert_eq!(panel.selected_npc_name(), Some("shared"));
        // Only in a later tileset: switch there.
        assert!(panel.select_brush(NpcSelectTarget::Npc("amy")));
        assert_eq!(panel.tileset_index(), Some(2));
        assert_eq!(panel.selected_npc_name(), Some("amy"));
        // In several non-current tilesets: first in choice
        // order wins (Cities before NPCs).
        assert!(panel.select_brush(NpcSelectTarget::Npc("shared")));
        assert_eq!(panel.tileset_index(), Some(0));
        // Unknown NPC / foreign / null fail untouched.
        assert!(!panel.select_brush(NpcSelectTarget::Npc("nobody")));
        assert!(!panel.select_brush(NpcSelectTarget::Other));
        assert!(!panel.select_brush(NpcSelectTarget::None));
        assert_eq!(panel.selected_npc_name(), Some("shared"));
        // Spawn brush flips the toggles only.
        assert!(panel.select_brush(NpcSelectTarget::SpawnNpc));
        assert!(panel.spawn_button_value() && !panel.npc_button_value());
        assert_eq!(panel.tileset_index(), Some(0));

        // SelectNpc(name): case-insensitive row, row 0 fallback.
        panel.select_npc_name("CIPFRIED");
        assert_eq!(panel.selected_npc_name(), Some("cipfried"));
        assert!(panel.npc_button_value() && !panel.spawn_button_value());
        panel.select_npc_name("missing");
        assert_eq!(panel.selected_npc_name(), Some("cipfried"));
    }

    #[test]
    fn selected_brush_side_effects_and_spins() {
        let mut panel = sample_panel();
        panel.select_npc_name("benjamin");
        assert_eq!(
            panel.selected_brush(),
            NpcSelectedBrush::Npc {
                name: "benjamin".to_owned(),
                spawn_time_to_gui: 60,
            }
        );
        // Spawntime change pushes to the GUI only.
        assert_eq!(panel.on_change_spawn_time(120), 120);
        assert_eq!(panel.on_change_spawn_time(99_999), 3600);
        panel.on_change_spawn_time(45);
        // Spawn-size change pushes the brush size, clamped.
        assert_eq!(panel.on_change_spawn_size(5), Some(5));
        assert_eq!(panel.on_change_spawn_size(99), Some(30));
        assert_eq!(panel.on_switch_in(), 30);
        // OnUpdateBrushSize writes the spin back, clamped.
        panel.on_update_brush_size(0);
        assert_eq!(panel.selected_brush_size(), 1);
        panel.on_update_brush_size(7);

        panel.select_spawn_npc_brush();
        assert_eq!(
            panel.selected_brush(),
            NpcSelectedBrush::Spawn {
                settings_writes: vec![
                    ("CURRENT_SPAWN_NPC_RADIUS", 7),
                    ("DEFAULT_SPAWN_NPC_TIME", 45),
                ],
            }
        );

        // OnUpdate resets tileset/row/toggle even from spawn.
        panel.on_update(vec![
            entry("Cities", &["cipfried", "Al Dee"]),
            entry("NPCs", &["zed"]),
        ]);
        assert_eq!(panel.tileset_index(), Some(0));
        assert_eq!(panel.selected_npc_name(), Some("Al Dee"));
        assert!(panel.npc_button_value() && !panel.spawn_button_value());
        // Spins survive the update.
        assert_eq!(panel.spawntime(), 45);
        assert_eq!(panel.selected_brush_size(), 7);
    }
}
