//! Shared palette panels (`palette_common.cpp`): the `PalettePanel`
//! base behaviour, the Brush Size panel, the Tools panel (optional
//! border / eraser / door / flag brushes), the Brush Thickness panel
//! and the `BrushButton` spec. Headless state and layout only — the
//! GUI renders these; clicks come back through the methods here.

use rme_core::ConfigKey;

use crate::art_provider::EditorSprite;
use crate::doodad::BrushShape;

/// `TilesetCategoryType`, also `PaletteType` in the original.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaletteType {
    Unknown,
    Terrain,
    Monster,
    Npc,
    Doodad,
    Item,
    Raw,
    House,
    Waypoint,
    Zones,
}

impl PaletteType {
    /// `PalettePanel::GetName` (note the original's "Npc" casing;
    /// the zones page overrides it with the singular
    /// `ZonesPalettePanel::GetName`, "Zone Palette"). These are
    /// the choicebook page labels `PaletteWindow` adds.
    pub fn name(self) -> &'static str {
        match self {
            PaletteType::Terrain => "Terrain Palette",
            PaletteType::Doodad => "Doodad Palette",
            PaletteType::Item => "Item Palette",
            PaletteType::Monster => "Monster Palette",
            PaletteType::Npc => "Npc Palette",
            PaletteType::House => "House Palette",
            PaletteType::Raw => "RAW Palette",
            PaletteType::Waypoint => "Waypoint Palette",
            PaletteType::Zones => "Zone Palette",
            PaletteType::Unknown => "Unknown",
        }
    }
}

/// `PaletteWindow` constructor sizes: the panel is 230x250 with
/// minimum 225x250, the choicebook minimum 225x300.
pub const PALETTE_WINDOW_SIZE: (i32, i32) = (230, 250);
pub const PALETTE_WINDOW_MIN_SIZE: (i32, i32) = (225, 250);
pub const PALETTE_CHOICEBOOK_MIN_SIZE: (i32, i32) = (225, 300);

impl PaletteType {
    /// The `PALETTE_*_STYLE` setting `Create*Palette` /
    /// `ReloadSettings` feed to `SetListType`: only the four
    /// brush-list pages have one.
    pub fn list_style_key(self) -> Option<ConfigKey> {
        match self {
            PaletteType::Terrain => Some(ConfigKey::PaletteTerrainStyle),
            PaletteType::Doodad => Some(ConfigKey::PaletteDoodadStyle),
            PaletteType::Item => Some(ConfigKey::PaletteItemStyle),
            PaletteType::Raw => Some(ConfigKey::PaletteRawStyle),
            _ => None,
        }
    }

    /// The `USE_LARGE_*` setting `Create*Palette` /
    /// `ReloadSettings` feed to `SetToolbarIconSize`. The
    /// terrain page's Tools and Brush Size panels share
    /// `USE_LARGE_TERRAIN_TOOLBAR` (there is no terrain sizebar
    /// key); waypoint, zones, monster and NPC pages carry no
    /// tool panels, so they read none.
    pub fn toolbar_icon_key(self) -> Option<ConfigKey> {
        match self {
            PaletteType::Terrain => Some(ConfigKey::UseLargeTerrainToolbar),
            PaletteType::Doodad => Some(ConfigKey::UseLargeDoodadSizebar),
            PaletteType::Item => Some(ConfigKey::UseLargeItemSizebar),
            PaletteType::House => Some(ConfigKey::UseLargeHouseSizebar),
            PaletteType::Raw => Some(ConfigKey::UseLargeRawSizebar),
            _ => None,
        }
    }
}

/// One panel call `PaletteWindow` makes when reloading,
/// invalidating or updating (`ReloadSettings`,
/// `InvalidateContents`, `OnUpdate`): the exact set and order
/// matter where a panel's `SetMap` also refreshes its list
/// (house) and where a page is skipped entirely (monster/NPC
/// in `ReloadSettings`, house `OnUpdate` — its `SetMap` does
/// it internally).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaletteWindowEffect {
    SetListType(PaletteType),
    SetToolbarIconSize(PaletteType),
    SetMap(PaletteType),
    InvalidatePage(PaletteType),
    LoadCurrentContents,
    OnUpdate(PaletteType),
}

/// `PaletteWindow::ReloadSettings` in call order, ending in
/// `InvalidateContents`. Monster and NPC are untouched.
pub fn palette_reload_settings_effects() -> Vec<PaletteWindowEffect> {
    use PaletteType::*;
    use PaletteWindowEffect::*;
    let mut effects = Vec::new();
    for page in [Terrain, Doodad] {
        effects.push(SetListType(page));
        effects.push(SetToolbarIconSize(page));
    }
    effects.push(SetMap(House));
    effects.push(SetToolbarIconSize(House));
    effects.push(SetMap(Waypoint));
    effects.push(SetMap(Zones));
    for page in [Item, Raw] {
        effects.push(SetListType(page));
        effects.push(SetToolbarIconSize(page));
    }
    effects.extend(palette_invalidate_contents_effects());
    effects
}

/// `PaletteWindow::InvalidateContents`: every page invalidates
/// in choicebook order, the current page reloads, then the
/// monster, NPC, house, waypoint and zones panels update (in
/// that order, not page order).
pub fn palette_invalidate_contents_effects() -> Vec<PaletteWindowEffect> {
    use PaletteType::*;
    use PaletteWindowEffect::*;
    let mut effects: Vec<_> = PALETTE_PAGES.into_iter().map(InvalidatePage).collect();
    effects.push(LoadCurrentContents);
    effects.extend([Monster, Npc, House, Waypoint, Zones].map(OnUpdate));
    effects
}

/// `PaletteWindow::OnUpdate(map)`: monster and NPC update,
/// house only gets the map (its `SetMap` updates internally),
/// waypoint and zones get the map and update.
pub fn palette_on_update_effects() -> Vec<PaletteWindowEffect> {
    use PaletteType::*;
    use PaletteWindowEffect::*;
    vec![
        OnUpdate(Monster),
        OnUpdate(Npc),
        SetMap(House),
        SetMap(Waypoint),
        OnUpdate(Waypoint),
        SetMap(Zones),
        OnUpdate(Zones),
    ]
}

/// `PaletteWindow::OnSelectBrush`: resolve which page ends up
/// selected for a brush, calling `can_select` (the page's
/// `SelectBrush`, with its side effects) in the original's
/// exact attempt order and stopping at the first success.
/// A house brush always wins — `CanSelectHouseBrush` checks
/// only `isHouse`, the house panel's `SelectBrush` result is
/// ignored, and the house page is shown even when the house
/// is not listed — whatever `primary` says. Otherwise a
/// doodad/item/monster/NPC/RAW `primary` page is tried before
/// terrain (terrain, house, waypoint, zones and unknown
/// primaries try nothing first), then terrain, doodad, item,
/// monster, NPC and RAW in that order, skipping the primary
/// page already tried. Waypoint and zones are never searched.
/// `None` means no page could select the brush (the caller
/// leaves the current brush and page alone).
pub fn palette_select_brush_page(
    is_house: bool,
    primary: PaletteType,
    mut can_select: impl FnMut(PaletteType) -> bool,
) -> Option<PaletteType> {
    use PaletteType::*;
    if is_house {
        // The house panel still gets its SelectBrush call.
        can_select(House);
        return Some(House);
    }
    // Only a primary page actually tried above is skipped in
    // the main order: a terrain primary falls through to the
    // terrain-first order and is tried there.
    let tried_primary = matches!(primary, Doodad | Item | Monster | Npc | Raw);
    if tried_primary && can_select(primary) {
        return Some(primary);
    }
    [Terrain, Doodad, Item, Monster, Npc, Raw]
        .into_iter()
        .find(|&page| !(tried_primary && page == primary) && can_select(page))
}

/// `PaletteWindow::OnClose`: a vetoable close only hides the
/// window (it stays in the palette list); a close that cannot
/// be vetoed (application shutdown) destroys it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaletteCloseAction {
    HideAndVeto,
    Destroy,
}

pub fn palette_close_action(can_veto: bool) -> PaletteCloseAction {
    if can_veto {
        PaletteCloseAction::HideAndVeto
    } else {
        PaletteCloseAction::Destroy
    }
}

/// `PaletteWindow::OnKey`: key events forward to the current
/// map tab only while a tab is current at all.
pub fn palette_key_forwards(has_current_tab: bool) -> bool {
    has_current_tab
}

/// `PalettePanel::RefreshOtherPalettes` starts a one-shot timer with
/// this delay before `GUI::RefreshOtherPalettes` runs.
pub const PALETTE_REFRESH_DELAY_MS: u32 = 100;

/// The per-palette brush-size memory of `PalettePanel`: switching
/// out stores the GUI brush size, switching in restores it (the
/// original also activates the palette; the size is what the panel
/// itself owns). Sizes are the original radius-like values
/// (0 = single tile).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PalettePanelState {
    pub last_brush_size: i32,
}

impl PalettePanelState {
    /// `OnSwitchOut`: remember the current GUI brush size.
    pub fn switch_out(&mut self, current_brush_size: i32) {
        self.last_brush_size = current_brush_size;
    }

    /// `OnSwitchIn`: the brush size the GUI should restore.
    pub fn switch_in(&self) -> i32 {
        self.last_brush_size
    }
}

/// The nine choicebook pages of `PaletteWindow`, in the order
/// its constructor adds them.
pub const PALETTE_PAGES: [PaletteType; 9] = [
    PaletteType::Terrain,
    PaletteType::Doodad,
    PaletteType::Item,
    PaletteType::House,
    PaletteType::Waypoint,
    PaletteType::Zones,
    PaletteType::Monster,
    PaletteType::Npc,
    PaletteType::Raw,
];

impl PaletteType {
    fn page_index(self) -> Option<usize> {
        PALETTE_PAGES.iter().position(|page| *page == self)
    }

    /// Short choicebook label (the page name without " Palette").
    pub fn short_name(self) -> &'static str {
        match self {
            PaletteType::Terrain => "Terrain",
            PaletteType::Doodad => "Doodad",
            PaletteType::Item => "Item",
            PaletteType::House => "House",
            PaletteType::Waypoint => "Waypoint",
            PaletteType::Zones => "Zones",
            PaletteType::Monster => "Monster",
            PaletteType::Npc => "Npc",
            PaletteType::Raw => "RAW",
            PaletteType::Unknown => "Unknown",
        }
    }

    /// Which of our stacked panels renders this page: terrain/
    /// doodad share the brush panel, item/raw the item panel,
    /// and house/waypoint/zones/monster/npc the special panel
    /// (the original has one `PalettePanel` per page; the brush
    /// selection and spins behind them are shared either way).
    pub fn content(self) -> PalettePageContent {
        match self {
            PaletteType::Terrain | PaletteType::Doodad => PalettePageContent::Brush,
            PaletteType::Item | PaletteType::Raw => PalettePageContent::Item,
            PaletteType::House
            | PaletteType::Waypoint
            | PaletteType::Zones
            | PaletteType::Monster
            | PaletteType::Npc => PalettePageContent::Special,
            PaletteType::Unknown => PalettePageContent::Brush,
        }
    }
}

/// The stacked panel rendering a palette page (see
/// [`PaletteType::content`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PalettePageContent {
    Brush,
    Item,
    Special,
}

/// Which `palette_common` tool panels a palette page carries
/// (`PaletteWindow::Create*Palette`): Tools only on terrain,
/// Brush Thickness only on doodad, Brush Size on terrain,
/// doodad, item, house and RAW — waypoint, zones, monster and
/// NPC have none of them. Each Brush Size panel reads its own
/// `USE_LARGE_*_SIZEBAR` setting (terrain shares
/// `USE_LARGE_TERRAIN_TOOLBAR` with Tools).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PaletteToolPanels {
    pub tools: bool,
    pub thickness: bool,
    pub brush_size: bool,
}

impl PaletteType {
    pub fn tool_panels(self) -> PaletteToolPanels {
        use PaletteType::*;
        PaletteToolPanels {
            tools: self == Terrain,
            thickness: self == Doodad,
            brush_size: matches!(self, Terrain | Doodad | Item | House | Raw),
        }
    }
}

/// One `PaletteWindow`'s choicebook state: every window (the
/// main palette and each New Palette extra) owns its current
/// page, starting on Terrain (the first page the constructor
/// adds). `SelectPage` to the current page is a no-op, and an
/// unknown page matches no panel, so it changes nothing; a
/// real switch fires `OnSwitchingPage` (brush-size restore)
/// and `OnPageChanged` (`g_gui.SelectBrush()`), which the
/// caller performs when this returns `true`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PaletteWindowState {
    pub page: PaletteType,
}

impl Default for PaletteWindowState {
    fn default() -> Self {
        Self {
            page: PaletteType::Terrain,
        }
    }
}

impl PaletteWindowState {
    /// `PaletteWindow::SelectPage`: `true` when the page
    /// actually changed.
    pub fn select_page(&mut self, page: PaletteType) -> bool {
        if page == PaletteType::Unknown || page == self.page {
            return false;
        }
        self.page = page;
        true
    }
}

/// Per-page brush-size state of one `PaletteWindow`
/// (`PaletteWindow::OnSwitchingPage`): switching out stores the
/// GUI brush size in the old page's `last_brush_size` (the base
/// `PalettePanel::OnSwitchOut`, which no page overrides), and
/// switching in restores the new page's remembered size. The
/// monster/NPC pages are the exception: their `OnSwitchIn`
/// restores the spawn-size spin instead of `last_brush_size`
/// (stored on switch-out but never read), and their
/// `OnUpdateBrushSize` writes every GUI size change back into
/// that spin, clamped to `1..=MAX_SPAWN_*_RADIUS` — so a size
/// of 0 or above the max comes back as the clamped spin value
/// on the next switch-in. Brush-list pages (terrain/doodad/
/// item/raw) restore through `SetBrushSizeInternal` plus a
/// toolbar update, the rest through `SetBrushSize`; the
/// restored size is the same either way. Sizes are the
/// original radius-like values (0 = single tile); every page
/// starts at 0, the spawn spins at their
/// `CURRENT_SPAWN_*_RADIUS` seeds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PaletteBrushSizes {
    last_brush_size: [i32; 9],
    pub monster_spawn_size: i32,
    pub npc_spawn_size: i32,
    max_monster_radius: i32,
    max_npc_radius: i32,
}

impl Default for PaletteBrushSizes {
    fn default() -> Self {
        Self::new(1, 1, 30, 30)
    }
}

impl PaletteBrushSizes {
    /// Spawn spins seeded from `CURRENT_SPAWN_*_RADIUS`, clamped
    /// to their `1..=MAX_SPAWN_*_RADIUS` spin ranges as wx does
    /// with the constructor's initial value.
    pub fn new(
        monster_spawn_size: i32,
        npc_spawn_size: i32,
        max_monster_radius: i32,
        max_npc_radius: i32,
    ) -> Self {
        Self {
            last_brush_size: [0; 9],
            monster_spawn_size: spawn_size_spin(max_monster_radius).clamp(monster_spawn_size),
            npc_spawn_size: spawn_size_spin(max_npc_radius).clamp(npc_spawn_size),
            max_monster_radius,
            max_npc_radius,
        }
    }

    /// Reseed the spawn spins and maxima (settings reload); the
    /// remembered page sizes survive, as the panels do.
    pub fn reseed_spawn_sizes(
        &mut self,
        monster_spawn_size: i32,
        npc_spawn_size: i32,
        max_monster_radius: i32,
        max_npc_radius: i32,
    ) {
        self.max_monster_radius = max_monster_radius;
        self.max_npc_radius = max_npc_radius;
        self.monster_spawn_size = spawn_size_spin(max_monster_radius).clamp(monster_spawn_size);
        self.npc_spawn_size = spawn_size_spin(max_npc_radius).clamp(npc_spawn_size);
    }

    /// `OnSwitchingPage`: store `gui_brush_size` in the old
    /// page and return the size the new page restores, or
    /// `None` when the page does not change (`SelectPage`
    /// returns early for the current page, so no switch-out/in
    /// pair fires).
    pub fn switch_page(
        &mut self,
        from: PaletteType,
        to: PaletteType,
        gui_brush_size: i32,
    ) -> Option<i32> {
        // `SelectPage` matches no panel for an unknown page, so
        // no switch-out/in pair fires for it either.
        if from == to || to == PaletteType::Unknown {
            return None;
        }
        if let Some(index) = from.page_index() {
            self.last_brush_size[index] = gui_brush_size;
        }
        Some(match to {
            PaletteType::Monster => self.monster_spawn_size,
            PaletteType::Npc => self.npc_spawn_size,
            _ => to
                .page_index()
                .map_or(0, |index| self.last_brush_size[index]),
        })
    }

    /// `GUI::SetBrushSize` broadcast: only the current page's
    /// `OnUpdateBrushSize` runs, and only the monster/NPC pages
    /// keep state from it (their spawn-size spin, clamped).
    /// The GUI size itself is not clamped — the spin and the
    /// GUI disagree until the next switch-in restores the spin.
    pub fn on_update_brush_size(&mut self, page: PaletteType, size: i32) {
        match page {
            PaletteType::Monster => {
                self.monster_spawn_size = spawn_size_spin(self.max_monster_radius).clamp(size);
            }
            PaletteType::Npc => {
                self.npc_spawn_size = spawn_size_spin(self.max_npc_radius).clamp(size);
            }
            _ => {}
        }
    }

    /// `GetSelectedBrushSize`: the spawn spin on the
    /// monster/NPC pages, 0 on every other page (house,
    /// waypoint and zones override it to 0, the brush-list
    /// pages keep the base 0).
    pub fn selected_brush_size(&self, page: PaletteType) -> i32 {
        match page {
            PaletteType::Monster => self.monster_spawn_size,
            PaletteType::Npc => self.npc_spawn_size,
            _ => 0,
        }
    }

    /// A page's remembered `last_brush_size`.
    pub fn last_brush_size(&self, page: PaletteType) -> i32 {
        page.page_index()
            .map_or(0, |index| self.last_brush_size[index])
    }
}

/// Tileset/search state of one brush-list palette page
/// (`BrushPalettePanel`): each of the terrain/doodad/item/raw
/// panels owns its own inner tileset choicebook, so the chosen
/// tileset page survives switching to another palette page and
/// back. The original choicebook has no "all tilesets" page and
/// no search field (only the monster palette searches); our
/// stacked panels keep both as a filter, `None` = all brushes,
/// but per page like the choicebook selection. The original
/// defaults to the first non-empty tileset page; ours to all.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BrushListPageState {
    pub tileset: Option<String>,
    pub search: String,
}

impl BrushListPageState {
    /// Show the whole page again (our stand-in for the original
    /// `SelectBrush` switching the inner choicebook to the page
    /// listing the brush): the selection becomes visible.
    pub fn clear_filter(&mut self) {
        self.tileset = None;
        self.search.clear();
    }
}

/// The four brush-list pages' tileset/search states, one per
/// `BrushPalettePanel` of `PaletteWindow`. Ground/wall/carpet/
/// table brushes share the terrain panel (one tileset
/// choicebook listing all terrain-category brushes), doodads
/// have their own.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PaletteTilesetStates {
    pub terrain: BrushListPageState,
    pub doodad: BrushListPageState,
    pub item: BrushListPageState,
    pub raw: BrushListPageState,
}

impl PaletteTilesetStates {
    /// The state of a brush-list page, `None` for the pages
    /// without a tileset choicebook (house/waypoint/zones) and
    /// the creature pages (their own tileset choices).
    pub fn page(&self, page: PaletteType) -> Option<&BrushListPageState> {
        match page {
            PaletteType::Terrain => Some(&self.terrain),
            PaletteType::Doodad => Some(&self.doodad),
            PaletteType::Item => Some(&self.item),
            PaletteType::Raw => Some(&self.raw),
            _ => None,
        }
    }

    pub fn page_mut(&mut self, page: PaletteType) -> Option<&mut BrushListPageState> {
        match page {
            PaletteType::Terrain => Some(&mut self.terrain),
            PaletteType::Doodad => Some(&mut self.doodad),
            PaletteType::Item => Some(&mut self.item),
            PaletteType::Raw => Some(&mut self.raw),
            _ => None,
        }
    }

    /// Clear one page's filter, leaving the other pages'
    /// tileset/search untouched.
    pub fn clear_filter(&mut self, page: PaletteType) {
        if let Some(state) = self.page_mut(page) {
            state.clear_filter();
        }
    }

    /// Palette recreation (`DestroyPalettes` + `NewPalette`):
    /// every panel is rebuilt, so tileset selections and
    /// searches start over.
    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

/// Per-tileset-page brush memory of one `BrushPalettePanel`:
/// each inner `BrushPanel` keeps its own selected brush (the
/// first brush until one is picked there, `LoadContents` ->
/// `SelectFirstBrush`), and `rememberedBrushes` keeps the
/// tool-bar brush (eraser/doors/flags on the terrain panel)
/// that was selected when a tileset page was switched away
/// from. Switching tilesets restores both: the remembered
/// tool brush wins over the list selection
/// (`GetSelectedBrush` checks the tool bars first), and a
/// page with no remembered tool brush deselects the tools.
/// Quirk: switch-out only records a tool brush when one is
/// selected, so deselecting the tool by picking a list brush
/// leaves the stale remembered tool to resurrect on return.
/// `T` is the GUI's brush identity; keys are tileset names
/// (`None` = our all-brushes pseudo-page).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TilesetSwitchMemory<T: Clone> {
    remembered_tools: std::collections::BTreeMap<Option<String>, T>,
    selected: std::collections::BTreeMap<Option<String>, T>,
}

impl<T: Clone> Default for TilesetSwitchMemory<T> {
    fn default() -> Self {
        Self {
            remembered_tools: std::collections::BTreeMap::new(),
            selected: std::collections::BTreeMap::new(),
        }
    }
}

impl<T: Clone> TilesetSwitchMemory<T> {
    /// A brush picked in a tileset page becomes that page's
    /// selection (`BrushPanel::SelectBrush`).
    pub fn record_selected(&mut self, tileset: &Option<String>, brush: T) {
        self.selected.insert(tileset.clone(), brush);
    }

    /// The selection a tileset page remembers, if a brush was
    /// ever picked there.
    pub fn selected(&self, tileset: &Option<String>) -> Option<&T> {
        self.selected.get(tileset)
    }

    /// The tool brush a tileset page remembers.
    pub fn remembered_tool(&self, tileset: &Option<String>) -> Option<&T> {
        self.remembered_tools.get(tileset)
    }

    /// `BrushPalettePanel::OnSwitchingPage`: record the
    /// current tool brush (only when one is selected) under
    /// the page switched away from and return the new page's
    /// `(remembered tool, remembered selection)`, or `None`
    /// when the tileset does not change.
    pub fn switch_tileset(
        &mut self,
        from: &Option<String>,
        to: &Option<String>,
        current_tool: Option<T>,
    ) -> Option<(Option<T>, Option<T>)> {
        if from == to {
            return None;
        }
        if let Some(tool) = current_tool {
            self.remembered_tools.insert(from.clone(), tool);
        }
        Some((
            self.remembered_tools.get(to).cloned(),
            self.selected.get(to).cloned(),
        ))
    }

    /// Palette recreation forgets every page's brushes.
    pub fn clear(&mut self) {
        self.remembered_tools.clear();
        self.selected.clear();
    }
}

/// Monster palette name search (`palette_monster`): the field
/// text and the applied filter are separate — typing does not
/// filter, Enter/Search applies the lower-cased text
/// (`OnChangeMonsterNameSearch`, regex with plain-text
/// fallback). Showing the whole tileset again
/// (`SelectTileset`, also from `SelectBrush` when the search
/// hides the brush and from `OnUpdate` on reload) refills the
/// list unfiltered but leaves the field text in place, so
/// pressing Enter again re-applies it. The NPC palette has a
/// tileset choice but no search.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MonsterSearchState {
    pub text: String,
    pub applied: String,
}

impl MonsterSearchState {
    /// Enter/Search: apply the lower-cased field text; returns
    /// whether it is empty (the caller then reselects the
    /// tileset's first monster, as `SelectTileset` does).
    pub fn apply(&mut self) -> bool {
        self.applied = self.text.to_ascii_lowercase();
        self.applied.is_empty()
    }

    /// `SelectTileset`'s unfiltered refill: the applied filter
    /// clears, the field text stays.
    pub fn show_whole_tileset(&mut self) {
        self.applied.clear();
    }
}

/// One Brush Size panel button (`BrushSizePanel::LoadAllContents`).
/// The tooltip numbering is the original's and does not match the
/// footprint: size 4 is labelled "Brush size 5", 11 is "Brush
/// size 12".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BrushSizeButton {
    /// `GUI::brush_size` in the original (radius-like).
    pub size: i32,
    pub tooltip: &'static str,
}

pub const BRUSH_SIZE_BUTTONS: &[BrushSizeButton] = &[
    BrushSizeButton {
        size: 0,
        tooltip: "Brush size 1",
    },
    BrushSizeButton {
        size: 1,
        tooltip: "Brush size 2",
    },
    BrushSizeButton {
        size: 2,
        tooltip: "Brush size 3",
    },
    BrushSizeButton {
        size: 4,
        tooltip: "Brush size 5",
    },
    BrushSizeButton {
        size: 6,
        tooltip: "Brush size 7",
    },
    BrushSizeButton {
        size: 8,
        tooltip: "Brush size 9",
    },
    BrushSizeButton {
        size: 11,
        tooltip: "Brush size 12",
    },
];

/// Editor sprite for a size button under a shape
/// (`BrushSizePanel::OnUpdateBrushSize`): size 0 always shows the
/// circular 1x1 sprite, the rest follow the shape. The sprite
/// dimensions are the original's artwork names (15x15 for size 8,
/// 19x19 for size 11), not the footprint.
pub fn brush_size_sprite(shape: BrushShape, size: i32) -> &'static str {
    match (shape, size) {
        (_, 0) => "EDITOR_SPRITE_BRUSH_CD_1x1",
        (BrushShape::Square, 1) => "EDITOR_SPRITE_BRUSH_SD_3x3",
        (BrushShape::Square, 2) => "EDITOR_SPRITE_BRUSH_SD_5x5",
        (BrushShape::Square, 4) => "EDITOR_SPRITE_BRUSH_SD_7x7",
        (BrushShape::Square, 6) => "EDITOR_SPRITE_BRUSH_SD_9x9",
        (BrushShape::Square, 8) => "EDITOR_SPRITE_BRUSH_SD_15x15",
        (BrushShape::Square, 11) => "EDITOR_SPRITE_BRUSH_SD_19x19",
        (BrushShape::Circle, 1) => "EDITOR_SPRITE_BRUSH_CD_3x3",
        (BrushShape::Circle, 2) => "EDITOR_SPRITE_BRUSH_CD_5x5",
        (BrushShape::Circle, 4) => "EDITOR_SPRITE_BRUSH_CD_7x7",
        (BrushShape::Circle, 6) => "EDITOR_SPRITE_BRUSH_CD_9x9",
        (BrushShape::Circle, 8) => "EDITOR_SPRITE_BRUSH_CD_15x15",
        (BrushShape::Circle, 11) => "EDITOR_SPRITE_BRUSH_CD_19x19",
        // Sizes without a button fall back to the size-0 sprite,
        // mirroring the pressed-button fallback below.
        _ => "EDITOR_SPRITE_BRUSH_CD_1x1",
    }
}

/// Typed form of [`brush_size_sprite`]: the editor sprite whose
/// `pngfiles` bitmap the size button draws.
pub fn brush_size_editor_sprite(shape: BrushShape, size: i32) -> EditorSprite {
    use EditorSprite::*;
    match (shape, size) {
        (_, 0) => BrushCd1x1,
        (BrushShape::Square, 1) => BrushSd3x3,
        (BrushShape::Square, 2) => BrushSd5x5,
        (BrushShape::Square, 4) => BrushSd7x7,
        (BrushShape::Square, 6) => BrushSd9x9,
        (BrushShape::Square, 8) => BrushSd15x15,
        (BrushShape::Square, 11) => BrushSd19x19,
        (BrushShape::Circle, 1) => BrushCd3x3,
        (BrushShape::Circle, 2) => BrushCd5x5,
        (BrushShape::Circle, 4) => BrushCd7x7,
        (BrushShape::Circle, 6) => BrushCd9x9,
        (BrushShape::Circle, 8) => BrushCd15x15,
        (BrushShape::Circle, 11) => BrushCd19x19,
        _ => BrushCd1x1,
    }
}

/// Editor sprite on a shape toggle (`BrushSizePanel`): the 9x9
/// artwork of the shape, regardless of the current size.
pub fn brush_shape_sprite(shape: BrushShape) -> EditorSprite {
    match shape {
        BrushShape::Square => EditorSprite::BrushSd9x9,
        BrushShape::Circle => EditorSprite::BrushCd9x9,
    }
}

/// Which size button is pressed for a GUI brush size
/// (`OnUpdateBrushSize` switch): unknown sizes press size 0.
pub fn brush_size_pressed(size: i32) -> i32 {
    if BRUSH_SIZE_BUTTONS.iter().any(|button| button.size == size) {
        size
    } else {
        0
    }
}

/// Shape button tooltips, square first as laid out.
pub const BRUSH_SHAPE_TOOLTIPS: [(BrushShape, &str); 2] = [
    (BrushShape::Square, "Square brush"),
    (BrushShape::Circle, "Circle brush"),
];

/// Icon edge in pixels for a panel's large/small icon mode
/// (`RENDER_SIZE_32x32` / `RENDER_SIZE_16x16`).
pub fn palette_icon_px(large_icons: bool) -> u32 {
    if large_icons {
        32
    } else {
        16
    }
}

/// The twelve Tools-panel brushes (`BrushToolPanel`), in
/// `GetSelectedBrush` priority order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolBrush {
    OptionalBorder,
    Eraser,
    NormalDoor,
    LockedDoor,
    MagicDoor,
    QuestDoor,
    HatchDoor,
    WindowDoor,
    ProtectionZone,
    NoPvp,
    NoLogout,
    PvpZone,
}

impl ToolBrush {
    pub const ALL: [ToolBrush; 12] = [
        ToolBrush::OptionalBorder,
        ToolBrush::Eraser,
        ToolBrush::NormalDoor,
        ToolBrush::LockedDoor,
        ToolBrush::MagicDoor,
        ToolBrush::QuestDoor,
        ToolBrush::HatchDoor,
        ToolBrush::WindowDoor,
        ToolBrush::ProtectionZone,
        ToolBrush::NoPvp,
        ToolBrush::NoLogout,
        ToolBrush::PvpZone,
    ];

    pub fn tooltip(self) -> &'static str {
        match self {
            ToolBrush::OptionalBorder => "Optional Border Tool",
            ToolBrush::Eraser => "Eraser",
            ToolBrush::NormalDoor => "Normal Door Tool",
            ToolBrush::LockedDoor => "Locked Door Tool",
            ToolBrush::MagicDoor => "Magic Door Tool",
            ToolBrush::QuestDoor => "Quest Door Tool",
            ToolBrush::HatchDoor => "Hatch Window Tool",
            ToolBrush::WindowDoor => "Window Tool",
            ToolBrush::ProtectionZone => "PZ Tool",
            ToolBrush::NoPvp => "NO PVP Tool",
            ToolBrush::NoLogout => "No Logout Tool",
            ToolBrush::PvpZone => "PVP Zone Tool",
        }
    }

    /// Editor sprite the tool button draws: the brush's
    /// `getLookID()` (`FlagBrush`/`DoorBrush`/
    /// `OptionalBorderBrush` in `brush.cpp`; the eraser's look id
    /// is `EDITOR_SPRITE_ERASER`).
    pub fn editor_sprite(self) -> EditorSprite {
        use EditorSprite::*;
        match self {
            ToolBrush::OptionalBorder => OptionalBorderTool,
            ToolBrush::Eraser => Eraser,
            ToolBrush::NormalDoor => DoorNormal,
            ToolBrush::LockedDoor => DoorLocked,
            ToolBrush::MagicDoor => DoorMagic,
            ToolBrush::QuestDoor => DoorQuest,
            ToolBrush::HatchDoor => WindowHatch,
            ToolBrush::WindowDoor => WindowNormal,
            ToolBrush::ProtectionZone => PzTool,
            ToolBrush::NoPvp => NopvpTool,
            ToolBrush::NoLogout => NologTool,
            ToolBrush::PvpZone => PvpzTool,
        }
    }

    /// Button rows as `LoadAllContents` lays them out: large icons
    /// put the flag brushes beside optional-border/eraser and the
    /// doors on the second row; small icons put the doors first
    /// (after a 20px spacer) and the flags on the second row.
    pub fn layout_rows(large_icons: bool) -> [Vec<ToolBrush>; 2] {
        use ToolBrush::*;
        if large_icons {
            [
                vec![
                    OptionalBorder,
                    Eraser,
                    ProtectionZone,
                    NoPvp,
                    NoLogout,
                    PvpZone,
                ],
                vec![
                    NormalDoor, LockedDoor, MagicDoor, QuestDoor, HatchDoor, WindowDoor,
                ],
            ]
        } else {
            [
                vec![
                    OptionalBorder,
                    Eraser,
                    NormalDoor,
                    LockedDoor,
                    MagicDoor,
                    QuestDoor,
                    HatchDoor,
                    WindowDoor,
                ],
                vec![ProtectionZone, NoPvp, NoLogout, PvpZone],
            ]
        }
    }
}

/// `BrushToolPanel` state: lazily loaded contents, icon size and
/// the pressed button. Changing the icon size invalidates the
/// contents (the next switch-in reloads at the new size), which
/// also drops the pressed state with the destroyed buttons.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BrushToolPanelState {
    pub loaded: bool,
    pub large_icons: bool,
    pub selected: Option<ToolBrush>,
}

impl Default for BrushToolPanelState {
    fn default() -> Self {
        Self {
            loaded: false,
            large_icons: true,
            selected: None,
        }
    }
}

impl BrushToolPanelState {
    pub fn load(&mut self) {
        self.loaded = true;
    }

    pub fn invalidate(&mut self) {
        if self.loaded {
            self.loaded = false;
            self.selected = None;
        }
    }

    pub fn set_icon_size(&mut self, large_icons: bool) {
        self.invalidate();
        self.large_icons = large_icons;
    }

    pub fn deselect_all(&mut self) {
        if self.loaded {
            self.selected = None;
        }
    }

    /// `SelectBrush`: deselects everything first, then presses the
    /// brush's button; a brush the panel does not own (`None`
    /// here) leaves everything deselected and returns false.
    pub fn select(&mut self, brush: Option<ToolBrush>) -> bool {
        self.deselect_all();
        match brush {
            Some(brush) if self.loaded => {
                self.selected = Some(brush);
                true
            }
            _ => false,
        }
    }

    /// `GetSelectedBrush`. The original dereferences the buttons
    /// without a loaded check; unloaded here reads as no selection
    /// instead of crashing.
    pub fn selected_brush(&self) -> Option<ToolBrush> {
        if self.loaded {
            self.selected
        } else {
            None
        }
    }
}

/// `GUI::SetBrushThickness` modifier arithmetic:
/// `max(low, 1) / max(ceil, 1)` as floats.
pub fn thickness_modifier(low: i32, ceil: i32) -> f32 {
    (low.max(1) as f32) / (ceil.max(1) as f32)
}

/// Slider position (1..=10) to thickness numerator
/// (`BrushThicknessPanel` lookup table, denominator 100).
pub const THICKNESS_LOOKUP: [i32; 10] = [1, 2, 3, 5, 8, 13, 23, 35, 50, 80];

/// `BrushThicknessPanel` state: slider (default position 5), the
/// "Use custom thickness" checkbox and the GUI-side modifier the
/// panel drives.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BrushThicknessPanelState {
    pub slider: i32,
    pub use_custom: bool,
    pub modifier: f32,
}

impl Default for BrushThicknessPanelState {
    fn default() -> Self {
        // Slider 5 and the checkbox off are the panel's; the
        // modifier starts at the GUI's 0.0 (`custom_thickness_mod`)
        // and only the doodad page's switch-in applies the
        // slider lookup — checking the box before ever entering
        // the page would paint with a 0 modifier.
        Self {
            slider: 5,
            use_custom: false,
            modifier: 0.0,
        }
    }
}

impl BrushThicknessPanelState {
    fn lookup(&self) -> i32 {
        THICKNESS_LOOKUP[(self.slider.clamp(1, 10) - 1) as usize]
    }

    /// `OnScroll`: scrolling checks the checkbox and sets
    /// thickness `(lookup, 100)` with custom thickness on.
    pub fn on_scroll(&mut self, position: i32) {
        self.slider = position.clamp(1, 10);
        self.use_custom = true;
        self.modifier = thickness_modifier(self.lookup(), 100);
    }

    /// `OnClickCustomThickness`: toggling the checkbox only flips
    /// the use flag; the modifier is left as it was.
    pub fn on_checkbox(&mut self, checked: bool) {
        self.use_custom = checked;
    }

    /// `OnSwitchIn`: re-applies the slider's thickness to the
    /// modifier without touching the use flag.
    pub fn on_switch_in(&mut self) {
        self.modifier = thickness_modifier(self.lookup(), 100);
    }

    /// The override handed to doodad painting: the modifier while
    /// custom thickness is on, else the brush's own thickness.
    pub fn custom_thickness(&self) -> Option<f32> {
        self.use_custom.then_some(self.modifier)
    }
}

/// `BrushButton` spec: sprite from the brush's look id, tooltip is
/// the brush name, 64x64 render size is asserted against in the
/// original, and key presses forward to the canvas
/// (`GUI::AddPendingCanvasEvent`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrushButtonSpec {
    pub brush_name: String,
    pub look_id: u32,
    pub render_px: u32,
}

impl BrushButtonSpec {
    pub fn new(brush_name: impl Into<String>, look_id: u32, large_icons: bool) -> Self {
        Self {
            brush_name: brush_name.into(),
            look_id,
            render_px: palette_icon_px(large_icons),
        }
    }

    pub fn tooltip(&self) -> &str {
        &self.brush_name
    }

    /// The original asserts the render size is not 64x64.
    pub fn render_size_valid(&self) -> bool {
        self.render_px != 64
    }
}

/// Keys `MonsterListBox::OnKeyDown` (`palette_monster.cpp`)
/// distinguishes; everything else is skipped to the parent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MonsterListKey {
    Space,
    Delete,
    Backspace,
    Other,
}

/// What `MonsterListBox::OnKeyDown` does with a key: send the
/// tick event for the selected row, or `event.Skip()`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MonsterListKeyAction {
    Tick,
    PassThrough,
}

/// `MonsterListBox::OnKeyDown`: Space ticks/unticks the selected
/// row; Delete/Backspace only untick (an unticked selection is
/// skipped, so the key still reaches the frame); no selection
/// always skips. Both lists (main and ticked) share the handler,
/// so on the ticked list Space also unticks.
pub fn monster_list_key_action(
    key: MonsterListKey,
    has_selection: bool,
    selected_ticked: bool,
) -> MonsterListKeyAction {
    match key {
        MonsterListKey::Space if has_selection => MonsterListKeyAction::Tick,
        MonsterListKey::Delete | MonsterListKey::Backspace if has_selection && selected_ticked => {
            MonsterListKeyAction::Tick
        }
        _ => MonsterListKeyAction::PassThrough,
    }
}

/// One creature-palette spin control's range (`wxSpinCtrl`
/// min/max in `palette_monster.cpp` / `palette_npc.cpp`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CreatureSpinSpec {
    pub min: i32,
    pub max: i32,
}

impl CreatureSpinSpec {
    pub const fn new(min: i32, max: i32) -> Self {
        Self { min, max }
    }

    pub fn clamp(&self, value: i32) -> i32 {
        value.clamp(self.min, self.max.max(self.min))
    }
}

/// Monster "Spawn time" spin: 0..=86400 (a day), seeded from
/// `DEFAULT_SPAWN_MONSTER_TIME`.
pub const MONSTER_SPAWN_TIME_SPIN: CreatureSpinSpec = CreatureSpinSpec::new(0, 86400);
/// NPC "Spawntime" spin: 0..=3600, seeded from
/// `DEFAULT_SPAWN_NPC_TIME` — a separate value from the monster
/// one (`GUI::spawn_npc_time` vs `spawn_monster_time`).
pub const NPC_SPAWN_TIME_SPIN: CreatureSpinSpec = CreatureSpinSpec::new(0, 3600);
/// "Spawn density %" spin: 0..=100 (`SPAWN_MONSTER_DENSITY`).
pub const SPAWN_DENSITY_SPIN: CreatureSpinSpec = CreatureSpinSpec::new(0, 100);
/// "Default weight %" spin: 0..=100 (`MONSTER_DEFAULT_WEIGHT`,
/// written to the settings on every change).
pub const MONSTER_WEIGHT_SPIN: CreatureSpinSpec = CreatureSpinSpec::new(0, 100);

/// "Spawn size" spin: 1..=`MAX_SPAWN_*_RADIUS` (the setting is
/// the max, so a max below 1 still leaves a usable 1..=1).
pub fn spawn_size_spin(max_radius: i32) -> CreatureSpinSpec {
    CreatureSpinSpec::new(1, max_radius.max(1))
}

/// Which creature-palette brush is selected, for the settings
/// `GetSelectedBrush` writes (`palette_monster.cpp` /
/// `palette_npc.cpp`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CreaturePaletteBrush {
    Monster,
    SpawnMonster,
    Npc,
    SpawnNpc,
}

/// The creature-palette spin values, as the panels hold them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CreatureSpinValues {
    pub monster_spawn_time: i32,
    pub monster_spawn_size: i32,
    pub spawn_density: i32,
    pub monster_weight: i32,
    pub npc_spawn_time: i32,
    pub npc_spawn_size: i32,
}

/// Settings written when a creature brush is selected
/// (`MonsterPalettePanel::GetSelectedBrush` /
/// `NpcPalettePanel::GetSelectedBrush`): only the spawn brushes
/// persist their spins — Place Monster/Npc merely push the spawn
/// time into the GUI, so a time changed there and never followed
/// by selecting Place Spawn is lost on restart. The default
/// weight is not here: its spin handler writes
/// `MONSTER_DEFAULT_WEIGHT` on every change instead. Values are
/// clamped to their spin ranges (the size spins to the
/// `MAX_SPAWN_*_RADIUS` maxima passed in).
pub fn creature_settings_on_select(
    brush: CreaturePaletteBrush,
    values: &CreatureSpinValues,
    max_monster_radius: i32,
    max_npc_radius: i32,
) -> Vec<(&'static str, i32)> {
    match brush {
        CreaturePaletteBrush::Monster | CreaturePaletteBrush::Npc => Vec::new(),
        CreaturePaletteBrush::SpawnMonster => vec![
            (
                "CURRENT_SPAWN_MONSTER_RADIUS",
                spawn_size_spin(max_monster_radius).clamp(values.monster_spawn_size),
            ),
            (
                "DEFAULT_SPAWN_MONSTER_TIME",
                MONSTER_SPAWN_TIME_SPIN.clamp(values.monster_spawn_time),
            ),
            (
                "SPAWN_MONSTER_DENSITY",
                SPAWN_DENSITY_SPIN.clamp(values.spawn_density),
            ),
        ],
        CreaturePaletteBrush::SpawnNpc => vec![
            (
                "CURRENT_SPAWN_NPC_RADIUS",
                spawn_size_spin(max_npc_radius).clamp(values.npc_spawn_size),
            ),
            (
                "DEFAULT_SPAWN_NPC_TIME",
                NPC_SPAWN_TIME_SPIN.clamp(values.npc_spawn_time),
            ),
        ],
    }
}

/// `BrushListType` (`palette_brushlist.h`): how a brush-list palette
/// page (terrain/doodad/item/raw) draws its brushes. The setting
/// strings are `listTypeMap`; anything else is ignored by
/// `SetListType(wxString)`, leaving the current type in place.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum BrushListType {
    LargeIcons,
    SmallIcons,
    /// `BrushPanel::listType` starts here; palette creation then
    /// applies the `PALETTE_*_STYLE` setting over it.
    #[default]
    Listbox,
    /// In `listTypeMap` but with no `LoadContents` case: the switch
    /// falls to `default`, `brushbox` stays null and the following
    /// `ASSERT(brushbox != nullptr)` / `sizer->Add(brushbox->...)`
    /// is the original's crash. Modelled, not reproduced: the GUI
    /// falls back to the listbox rows.
    TextListbox,
}

impl BrushListType {
    /// `listTypeMap` lookup (exact, case-sensitive).
    pub fn from_setting(setting: &str) -> Option<Self> {
        match setting {
            "large icons" => Some(Self::LargeIcons),
            "small icons" => Some(Self::SmallIcons),
            "listbox" => Some(Self::Listbox),
            "textlistbox" => Some(Self::TextListbox),
            _ => None,
        }
    }

    /// The `listTypeMap` key / `PALETTE_*_STYLE` value.
    pub fn setting_name(self) -> &'static str {
        match self {
            Self::LargeIcons => "large icons",
            Self::SmallIcons => "small icons",
            Self::Listbox => "listbox",
            Self::TextListbox => "textlistbox",
        }
    }

    /// Preferences choice order (`AddPaletteStyleChoice`): Large
    /// Icons / Small Icons / Listbox with Icons. `TextListbox` and
    /// unknown settings select nothing (`wxNOT_FOUND`), and
    /// `SetPaletteStyleChoice` then writes nothing back.
    pub fn preference_choice(self) -> Option<usize> {
        match self {
            Self::LargeIcons => Some(0),
            Self::SmallIcons => Some(1),
            Self::Listbox => Some(2),
            Self::TextListbox => None,
        }
    }

    /// `SetPaletteStyleChoice`: choice index to setting value;
    /// no selection writes nothing.
    pub fn from_preference_choice(choice: Option<usize>) -> Option<Self> {
        match choice {
            Some(0) => Some(Self::LargeIcons),
            Some(1) => Some(Self::SmallIcons),
            Some(2) => Some(Self::Listbox),
            _ => None,
        }
    }

    /// Icon-grid styles draw `BrushIconBox` cells instead of
    /// `BrushListBox` rows.
    pub fn is_icon_grid(self) -> bool {
        matches!(self, Self::LargeIcons | Self::SmallIcons)
    }

    /// `BrushIconBox::cellSize`: 36 for 32x32 icons, 20 for 16x16.
    /// `None` for the listbox styles (32 px rows, `OnMeasureItem`).
    pub fn icon_cell_px(self) -> Option<i32> {
        match self {
            Self::LargeIcons => Some(36),
            Self::SmallIcons => Some(20),
            Self::Listbox | Self::TextListbox => None,
        }
    }

    /// Sprite render size inside an icon cell (`RENDER_SIZE_*`).
    pub fn icon_sprite_px(self) -> Option<i32> {
        match self {
            Self::LargeIcons => Some(32),
            Self::SmallIcons => Some(16),
            Self::Listbox | Self::TextListbox => None,
        }
    }
}

/// One `BrushPanel`'s list-type/loaded state. `SetListType`
/// invalidates the contents only on an actual change (the next
/// display reloads in the new style and `LoadContents` selects
/// the first brush again); `ReloadSettings` re-applies the
/// setting to every page and then invalidates the whole palette
/// window regardless.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BrushPanelListState {
    pub list_type: BrushListType,
    pub loaded: bool,
}

impl BrushPanelListState {
    /// `BrushPanel::SetListType(BrushListType)`: returns whether
    /// the contents were invalidated.
    pub fn set_list_type(&mut self, new_type: BrushListType) -> bool {
        if self.list_type != new_type {
            self.invalidate_contents();
            self.list_type = new_type;
            true
        } else {
            false
        }
    }

    /// `BrushPanel::SetListType(wxString)`: unknown strings are
    /// silently ignored.
    pub fn set_list_type_setting(&mut self, setting: &str) -> bool {
        match BrushListType::from_setting(setting) {
            Some(new_type) => self.set_list_type(new_type),
            None => false,
        }
    }

    /// `BrushPanel::InvalidateContents`.
    pub fn invalidate_contents(&mut self) {
        self.loaded = false;
    }

    /// `BrushPanel::LoadContents`: no-op when already loaded,
    /// otherwise marks loaded and reports which box was created
    /// (`None` for the text-listbox crash case above). A fresh
    /// load selects the first brush.
    pub fn load_contents(&mut self) -> Option<BrushListType> {
        if self.loaded {
            return None;
        }
        self.loaded = true;
        match self.list_type {
            BrushListType::TextListbox => None,
            other => Some(other),
        }
    }
}

/// `BrushPalettePanel::GetListType`: the first page's type, or
/// listbox when the palette has no pages at all.
pub fn palette_list_type(first_page: Option<BrushListType>) -> BrushListType {
    first_page.unwrap_or(BrushListType::Listbox)
}

/// `BrushIconBox::UpdateLayout` columns: whole cells that fit the
/// client width, at least one.
pub fn icon_grid_columns(client_width_px: i32, cell_px: i32) -> i32 {
    if cell_px <= 0 {
        return 1;
    }
    (client_width_px / cell_px).max(1)
}

/// `BrushIconBox` row count for `count` brushes.
pub fn icon_grid_rows(count: i32, columns: i32) -> i32 {
    let columns = columns.max(1);
    (count.max(0) + columns - 1) / columns
}

/// `BrushIconBox::HitTest` without scrolling: brush index under a
/// client point, or `None` left/above the grid, past the last
/// column, or past the last brush.
pub fn icon_grid_hit_test(
    x_px: i32,
    y_px: i32,
    cell_px: i32,
    columns: i32,
    count: i32,
) -> Option<i32> {
    if x_px < 0 || y_px < 0 || cell_px <= 0 {
        return None;
    }
    let column = x_px / cell_px;
    if column >= columns {
        return None;
    }
    let index = (y_px / cell_px) * columns + column;
    (index < count).then_some(index)
}

/// Selection state of one loaded `BrushBoxInterface` (a
/// `BrushListBox` or a `BrushIconBox` over one tileset category).
/// The two boxes disagree about deselection, and the difference is
/// observable through `BrushPalettePanel::SelectBrush` /
/// `OnSwitchingPage` (which call `SelectBrush(nullptr)` on the
/// losing side): the listbox only ever moves its selection to a
/// listed brush — a null or unlisted target returns false and
/// leaves the row selected, so `GetSelectedBrush` keeps reporting
/// it (and with no selection at all it reports the first brush) —
/// while the icon box clears `selectedIndex` first, so a null or
/// unlisted target deselects and `GetSelectedBrush` reports none.
/// `TextListbox` never loads a box in the original; it is modelled
/// with the listbox rules, as the GUI falls back to listbox rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BrushBoxState {
    pub list_type: BrushListType,
    pub selected: Option<usize>,
}

impl BrushBoxState {
    /// A freshly created box: nothing selected until
    /// `LoadContents` calls `SelectFirstBrush`.
    pub fn new(list_type: BrushListType) -> Self {
        Self {
            list_type,
            selected: None,
        }
    }

    /// `SelectFirstBrush`: the listbox selects row 0 (and scrolls
    /// up a line) even before checking the count — on an empty
    /// category wx keeps no selection — the icon box only when
    /// the category is non-empty. Both end at row 0 or none.
    pub fn select_first(&mut self, count: usize) {
        self.selected = (count > 0).then_some(0);
    }

    /// `GetSelectedBrush` as an index into the category: the
    /// listbox falls back to the first brush when nothing is
    /// selected, the icon box reports none. A selection past the
    /// end (the category shrank under it) is the original's
    /// out-of-bounds read; modelled as no selection.
    pub fn selected_brush(&self, count: usize) -> Option<usize> {
        match self.selected.filter(|index| *index < count) {
            Some(index) => Some(index),
            None if !self.list_type.is_icon_grid() && count > 0 => Some(0),
            None => None,
        }
    }

    /// `SelectBrush(whatBrush)` as an index (`None` = the null
    /// brush): returns whether the brush was found. The icon box
    /// deselects on a miss, the listbox keeps its selection.
    pub fn select_brush(&mut self, count: usize, target: Option<usize>) -> bool {
        let found = target.filter(|index| *index < count);
        if self.list_type.is_icon_grid() || found.is_some() {
            self.selected = found;
        }
        found.is_some()
    }
}

/// Keys `BrushListBox::OnKey` / `BrushIconBox::OnKey` distinguish;
/// everything else is `Other`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BrushListKey {
    Up,
    Down,
    Left,
    Right,
    PageUp,
    PageDown,
    Home,
    End,
    Other,
}

/// What a brush-list key press does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BrushListKeyAction {
    /// `event.Skip()`: the `wxVListBox` itself moves the
    /// selection (and fires the listbox event that selects the
    /// brush). Left/Right skip too but move nothing.
    ListSelection,
    /// Forwarded to the map tab (`AddPendingEvent` /
    /// `AddPendingCanvasEvent`): canvas keys — arrows scroll,
    /// PageUp/PageDown change floor, letters are hotkeys.
    ForwardToCanvas,
}

/// `BrushListBox::OnKey`: the switch's case labels sit inside the
/// `LISTBOX_EATS_ALL_EVENTS` check, so PageUp/PageDown/Home/End
/// jump straight to the `event.Skip()` and always stay with the
/// list, while the arrows stay only when the setting is on
/// (its default) and are forwarded to the map otherwise. Every
/// other key is forwarded.
pub fn brush_list_box_key_action(key: BrushListKey, eats_all_events: bool) -> BrushListKeyAction {
    use BrushListKey::*;
    match key {
        PageUp | PageDown | Home | End => BrushListKeyAction::ListSelection,
        Up | Down | Left | Right if eats_all_events => BrushListKeyAction::ListSelection,
        _ => BrushListKeyAction::ForwardToCanvas,
    }
}

/// `BrushIconBox::OnKey`: every key goes to the map, like the old
/// toggle buttons — arrows scroll the canvas even with the grid
/// focused, and there is no keyboard brush selection.
pub fn brush_icon_box_key_action(_key: BrushListKey) -> BrushListKeyAction {
    BrushListKeyAction::ForwardToCanvas
}

/// The selection a `BrushListBox` key press lands on
/// (`wxVListBox::OnKeyDown` movement, shared with the .dat debug
/// list): Up/Down step one row, PageUp/PageDown one visible page,
/// Home/End jump to the ends, Left/Right and forwarded keys move
/// nothing. `None` when the key is not the list's (see
/// `brush_list_box_key_action`) or the list is empty.
pub fn brush_list_box_key_selection(
    key: BrushListKey,
    eats_all_events: bool,
    selected: Option<usize>,
    count: usize,
    page_rows: usize,
) -> Option<usize> {
    use crate::controls::{dat_debug_key, DatDebugKey};
    if brush_list_box_key_action(key, eats_all_events) != BrushListKeyAction::ListSelection {
        return None;
    }
    let movement = match key {
        BrushListKey::Up => DatDebugKey::Up,
        BrushListKey::Down => DatDebugKey::Down,
        BrushListKey::PageUp => DatDebugKey::PageUp,
        BrushListKey::PageDown => DatDebugKey::PageDown,
        BrushListKey::Home => DatDebugKey::Home,
        BrushListKey::End => DatDebugKey::End,
        BrushListKey::Left | BrushListKey::Right | BrushListKey::Other => return None,
    };
    dat_debug_key(selected, count, page_rows, movement)
}

/// `BrushListBox::OnDrawItem`'s creature fallback: when the
/// brush's look-id sprite is missing, the row draws the creature
/// sprite of the monster (else NPC) type sharing the brush's
/// name, and look type 0 — including no such creature at all —
/// becomes 197, the Carl-bot tribute. The icon box has no such
/// fallback; its cell stays blank.
pub fn brush_list_row_look_type(monster_look_type: Option<i32>, npc_look_type: Option<i32>) -> i32 {
    match monster_look_type.or(npc_look_type) {
        Some(look_type) if look_type != 0 => look_type,
        _ => 197,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palette_names_and_size_memory() {
        assert_eq!(PaletteType::Terrain.name(), "Terrain Palette");
        assert_eq!(PaletteType::Npc.name(), "Npc Palette");
        assert_eq!(PaletteType::Raw.name(), "RAW Palette");
        assert_eq!(PaletteType::Unknown.name(), "Unknown");
        let mut panel = PalettePanelState::default();
        assert_eq!(panel.switch_in(), 0);
        panel.switch_out(4);
        assert_eq!(panel.switch_in(), 4);
        assert_eq!(PALETTE_REFRESH_DELAY_MS, 100);
    }

    #[test]
    fn palette_window_pages_and_content() {
        use PaletteType::*;
        // New window starts on Terrain; same/unknown page no-op.
        let mut window = PaletteWindowState::default();
        assert_eq!(window.page, Terrain);
        assert!(!window.select_page(Terrain));
        assert!(!window.select_page(Unknown));
        assert!(window.select_page(Monster));
        assert_eq!(window.page, Monster);
        // Each window owns its page.
        let other = PaletteWindowState::default();
        assert_eq!(other.page, Terrain);
        // Content mapping + short labels for all nine pages.
        let expected = [
            (Terrain, PalettePageContent::Brush, "Terrain"),
            (Doodad, PalettePageContent::Brush, "Doodad"),
            (Item, PalettePageContent::Item, "Item"),
            (House, PalettePageContent::Special, "House"),
            (Waypoint, PalettePageContent::Special, "Waypoint"),
            (Zones, PalettePageContent::Special, "Zones"),
            (Monster, PalettePageContent::Special, "Monster"),
            (Npc, PalettePageContent::Special, "Npc"),
            (Raw, PalettePageContent::Item, "RAW"),
        ];
        for (page, content, label) in expected {
            assert_eq!(page.content(), content, "{page:?}");
            assert_eq!(page.short_name(), label, "{page:?}");
        }
        // Tool panels per page (`Create*Palette`): Tools only
        // terrain, thickness only doodad, Brush Size on
        // terrain/doodad/item/house/RAW.
        let panels = |tools, thickness, brush_size| PaletteToolPanels {
            tools,
            thickness,
            brush_size,
        };
        assert_eq!(Terrain.tool_panels(), panels(true, false, true));
        assert_eq!(Doodad.tool_panels(), panels(false, true, true));
        assert_eq!(Item.tool_panels(), panels(false, false, true));
        assert_eq!(House.tool_panels(), panels(false, false, true));
        assert_eq!(Raw.tool_panels(), panels(false, false, true));
        for page in [Waypoint, Zones, Monster, Npc, Unknown] {
            assert_eq!(page.tool_panels(), panels(false, false, false), "{page:?}");
        }
    }

    #[test]
    fn palette_window_dispatch_effects_and_keys() {
        use PaletteType::*;
        use PaletteWindowEffect::*;
        // Choicebook labels: zones singular, Npc casing.
        assert_eq!(Zones.name(), "Zone Palette");
        assert_eq!(Waypoint.name(), "Waypoint Palette");
        assert_eq!(PALETTE_WINDOW_SIZE, (230, 250));
        assert_eq!(PALETTE_WINDOW_MIN_SIZE, (225, 250));
        assert_eq!(PALETTE_CHOICEBOOK_MIN_SIZE, (225, 300));
        // Create*/ReloadSettings keys: terrain shares the
        // toolbar key, creature/waypoint/zones read none.
        assert_eq!(
            Terrain.list_style_key(),
            Some(ConfigKey::PaletteTerrainStyle)
        );
        assert_eq!(Doodad.list_style_key(), Some(ConfigKey::PaletteDoodadStyle));
        assert_eq!(Item.list_style_key(), Some(ConfigKey::PaletteItemStyle));
        assert_eq!(Raw.list_style_key(), Some(ConfigKey::PaletteRawStyle));
        for page in [House, Waypoint, Zones, Monster, Npc, Unknown] {
            assert_eq!(page.list_style_key(), None, "{page:?}");
        }
        assert_eq!(
            Terrain.toolbar_icon_key(),
            Some(ConfigKey::UseLargeTerrainToolbar)
        );
        assert_eq!(
            Doodad.toolbar_icon_key(),
            Some(ConfigKey::UseLargeDoodadSizebar)
        );
        assert_eq!(
            Item.toolbar_icon_key(),
            Some(ConfigKey::UseLargeItemSizebar)
        );
        assert_eq!(
            House.toolbar_icon_key(),
            Some(ConfigKey::UseLargeHouseSizebar)
        );
        assert_eq!(Raw.toolbar_icon_key(), Some(ConfigKey::UseLargeRawSizebar));
        for page in [Waypoint, Zones, Monster, Npc, Unknown] {
            assert_eq!(page.toolbar_icon_key(), None, "{page:?}");
        }
        // ReloadSettings order; monster/NPC untouched, then
        // InvalidateContents.
        let reload = palette_reload_settings_effects();
        assert_eq!(
            &reload[..10],
            [
                SetListType(Terrain),
                SetToolbarIconSize(Terrain),
                SetListType(Doodad),
                SetToolbarIconSize(Doodad),
                SetMap(House),
                SetToolbarIconSize(House),
                SetMap(Waypoint),
                SetMap(Zones),
                SetListType(Item),
                SetToolbarIconSize(Item),
            ]
        );
        assert_eq!(&reload[10..12], [SetListType(Raw), SetToolbarIconSize(Raw)]);
        assert_eq!(
            &reload[12..],
            palette_invalidate_contents_effects().as_slice()
        );
        assert!(!reload[..12].contains(&OnUpdate(Monster)));
        // Invalidate: pages in choicebook order, current page
        // loads, then monster/npc/house/waypoint/zones update.
        let invalidate = palette_invalidate_contents_effects();
        assert_eq!(invalidate.len(), 9 + 1 + 5);
        assert_eq!(invalidate[0], InvalidatePage(Terrain));
        assert_eq!(invalidate[8], InvalidatePage(Raw));
        assert_eq!(invalidate[9], LoadCurrentContents);
        assert_eq!(
            &invalidate[10..],
            [
                OnUpdate(Monster),
                OnUpdate(Npc),
                OnUpdate(House),
                OnUpdate(Waypoint),
                OnUpdate(Zones),
            ]
        );
        // OnUpdate: house gets only SetMap (it updates inside).
        assert_eq!(
            palette_on_update_effects(),
            [
                OnUpdate(Monster),
                OnUpdate(Npc),
                SetMap(House),
                SetMap(Waypoint),
                OnUpdate(Waypoint),
                SetMap(Zones),
                OnUpdate(Zones),
            ]
        );
        // OnSelectBrush attempt order, recorded.
        let attempts = |is_house, primary, selectable: &[PaletteType]| {
            let mut tried = Vec::new();
            let page = palette_select_brush_page(is_house, primary, |candidate| {
                tried.push(candidate);
                selectable.contains(&candidate)
            });
            (page, tried)
        };
        // House brush wins over any primary, result ignored.
        assert_eq!(attempts(true, Raw, &[]), (Some(House), vec![House]));
        assert_eq!(attempts(true, Unknown, &[Terrain]).0, Some(House));
        // Primary page before terrain; terrain primary is
        // just the terrain-first order.
        assert_eq!(
            attempts(false, Raw, &[Terrain, Raw]),
            (Some(Raw), vec![Raw])
        );
        assert_eq!(
            attempts(false, Doodad, &[Terrain]),
            (Some(Terrain), vec![Doodad, Terrain])
        );
        assert_eq!(
            attempts(false, Terrain, &[Doodad]),
            (Some(Doodad), vec![Terrain, Doodad])
        );
        // House/waypoint/zones/unknown primaries try nothing
        // first; waypoint/zones are never searched.
        for primary in [House, Waypoint, Zones, Unknown] {
            assert_eq!(
                attempts(false, primary, &[]),
                (None, vec![Terrain, Doodad, Item, Monster, Npc, Raw]),
                "{primary:?}"
            );
        }
        // A failed primary is not retried in the main order.
        assert_eq!(
            attempts(false, Item, &[Raw]),
            (Some(Raw), vec![Item, Terrain, Doodad, Monster, Npc, Raw])
        );
        // OnClose / OnKey.
        assert_eq!(palette_close_action(true), PaletteCloseAction::HideAndVeto);
        assert_eq!(palette_close_action(false), PaletteCloseAction::Destroy);
        assert!(palette_key_forwards(true));
        assert!(!palette_key_forwards(false));
        // Unknown page switch fires no switch pair.
        let mut sizes = PaletteBrushSizes::default();
        assert_eq!(sizes.switch_page(Terrain, Unknown, 4), None);
        assert_eq!(sizes.last_brush_size(Terrain), 0);
    }

    #[test]
    fn palette_page_switch_restores_per_page_sizes() {
        use PaletteType::*;
        assert_eq!(PALETTE_PAGES.len(), 9);
        assert_eq!(PALETTE_PAGES[0], Terrain);
        assert_eq!(PALETTE_PAGES[8], Raw);
        // Seeds clamp to the spin ranges.
        let sizes = PaletteBrushSizes::new(99, 0, 30, 5);
        assert_eq!(sizes.monster_spawn_size, 30);
        assert_eq!(sizes.npc_spawn_size, 1);
        let mut sizes = PaletteBrushSizes::new(3, 2, 30, 30);
        // Same page: no switch pair, nothing stored.
        assert_eq!(sizes.switch_page(Terrain, Terrain, 4), None);
        assert_eq!(sizes.last_brush_size(Terrain), 0);
        // Terrain remembers 4, doodad starts at 0 and remembers 11.
        assert_eq!(sizes.switch_page(Terrain, Doodad, 4), Some(0));
        assert_eq!(sizes.switch_page(Doodad, Terrain, 11), Some(4));
        assert_eq!(sizes.switch_page(Terrain, Doodad, 4), Some(11));
        // House/waypoint/zones/raw each keep their own size.
        assert_eq!(sizes.switch_page(Doodad, House, 11), Some(0));
        assert_eq!(sizes.switch_page(House, Raw, 2), Some(0));
        assert_eq!(sizes.switch_page(Raw, House, 6), Some(2));
        // Monster/NPC restore the spawn spin, not last_brush_size:
        // leaving monster at 8 stores it but never reads it back.
        assert_eq!(sizes.switch_page(House, Monster, 2), Some(3));
        assert_eq!(sizes.switch_page(Monster, Npc, 8), Some(2));
        assert_eq!(sizes.last_brush_size(Monster), 8);
        assert_eq!(sizes.switch_page(Npc, Monster, 2), Some(3));
        // OnUpdateBrushSize on the monster page writes the spin,
        // clamped: 0 and over-max come back clamped on switch-in.
        sizes.on_update_brush_size(Monster, 0);
        assert_eq!(sizes.monster_spawn_size, 1);
        assert_eq!(sizes.switch_page(Monster, Terrain, 0), Some(4));
        assert_eq!(sizes.switch_page(Terrain, Monster, 4), Some(1));
        sizes.on_update_brush_size(Monster, 99);
        assert_eq!(sizes.monster_spawn_size, 30);
        // Updates on other pages touch neither spin.
        sizes.on_update_brush_size(Terrain, 7);
        sizes.on_update_brush_size(Raw, 7);
        assert_eq!(sizes.monster_spawn_size, 30);
        assert_eq!(sizes.npc_spawn_size, 2);
        sizes.on_update_brush_size(Npc, 9);
        assert_eq!(sizes.npc_spawn_size, 9);
        // GetSelectedBrushSize: spin on creature pages, 0 elsewhere.
        assert_eq!(sizes.selected_brush_size(Monster), 30);
        assert_eq!(sizes.selected_brush_size(Npc), 9);
        for page in [Terrain, Doodad, Item, House, Waypoint, Zones, Raw] {
            assert_eq!(sizes.selected_brush_size(page), 0, "{page:?}");
        }
        // Reseeding keeps remembered page sizes.
        sizes.reseed_spawn_sizes(5, 6, 30, 30);
        assert_eq!(sizes.monster_spawn_size, 5);
        assert_eq!(sizes.last_brush_size(Terrain), 4);
    }

    #[test]
    fn brush_size_buttons_sprites_and_fallback() {
        let sizes: Vec<i32> = BRUSH_SIZE_BUTTONS.iter().map(|b| b.size).collect();
        assert_eq!(sizes, [0, 1, 2, 4, 6, 8, 11]);
        assert_eq!(BRUSH_SIZE_BUTTONS[3].tooltip, "Brush size 5");
        assert_eq!(BRUSH_SIZE_BUTTONS[6].tooltip, "Brush size 12");
        // Size 0 is circular under both shapes.
        assert_eq!(
            brush_size_sprite(BrushShape::Square, 0),
            "EDITOR_SPRITE_BRUSH_CD_1x1"
        );
        assert_eq!(
            brush_size_sprite(BrushShape::Square, 8),
            "EDITOR_SPRITE_BRUSH_SD_15x15"
        );
        assert_eq!(
            brush_size_sprite(BrushShape::Circle, 11),
            "EDITOR_SPRITE_BRUSH_CD_19x19"
        );
        assert_eq!(brush_size_pressed(6), 6);
        assert_eq!(brush_size_pressed(3), 0);
        assert_eq!(brush_size_pressed(-1), 0);
        assert_eq!(palette_icon_px(true), 32);
        assert_eq!(palette_icon_px(false), 16);
        // Typed sprites agree with the name form, shape toggles
        // draw the 9x9 artwork.
        for shape in [BrushShape::Square, BrushShape::Circle] {
            for size in [0, 1, 2, 4, 6, 8, 11, 3] {
                assert_eq!(
                    brush_size_editor_sprite(shape, size).name(),
                    brush_size_sprite(shape, size)
                );
            }
        }
        assert_eq!(
            brush_shape_sprite(BrushShape::Square),
            EditorSprite::BrushSd9x9
        );
        assert_eq!(
            brush_shape_sprite(BrushShape::Circle),
            EditorSprite::BrushCd9x9
        );
    }

    #[test]
    fn tool_panel_layout_select_and_invalidate() {
        let large = ToolBrush::layout_rows(true);
        assert_eq!(large[0][2], ToolBrush::ProtectionZone);
        assert_eq!(large[1][0], ToolBrush::NormalDoor);
        let small = ToolBrush::layout_rows(false);
        assert_eq!(small[0][2], ToolBrush::NormalDoor);
        assert_eq!(small[1][0], ToolBrush::ProtectionZone);
        assert_eq!(ToolBrush::HatchDoor.tooltip(), "Hatch Window Tool");
        // Every tool draws its brush look-id editor sprite.
        let sprites: Vec<EditorSprite> = ToolBrush::ALL
            .iter()
            .map(|tool| tool.editor_sprite())
            .collect();
        assert_eq!(
            sprites,
            [
                EditorSprite::OptionalBorderTool,
                EditorSprite::Eraser,
                EditorSprite::DoorNormal,
                EditorSprite::DoorLocked,
                EditorSprite::DoorMagic,
                EditorSprite::DoorQuest,
                EditorSprite::WindowHatch,
                EditorSprite::WindowNormal,
                EditorSprite::PzTool,
                EditorSprite::NopvpTool,
                EditorSprite::NologTool,
                EditorSprite::PvpzTool,
            ]
        );
        assert_eq!(ToolBrush::NoPvp.tooltip(), "NO PVP Tool");

        let mut panel = BrushToolPanelState::default();
        // Unloaded: selection is a no-op, nothing reads back.
        assert!(!panel.select(Some(ToolBrush::Eraser)));
        assert_eq!(panel.selected_brush(), None);
        panel.load();
        assert!(panel.select(Some(ToolBrush::Eraser)));
        assert_eq!(panel.selected_brush(), Some(ToolBrush::Eraser));
        // A brush the panel does not own deselects and fails.
        assert!(!panel.select(None));
        assert_eq!(panel.selected_brush(), None);
        assert!(panel.select(Some(ToolBrush::PvpZone)));
        panel.set_icon_size(false);
        assert!(!panel.loaded);
        assert!(!panel.large_icons);
        assert_eq!(panel.selected_brush(), None);
    }

    #[test]
    fn thickness_panel_scroll_checkbox_switch_in() {
        let mut panel = BrushThicknessPanelState::default();
        assert_eq!(panel.slider, 5);
        assert_eq!(panel.custom_thickness(), None);
        // The GUI modifier starts at 0.0; only the doodad
        // page's switch-in applies the slider lookup (5 -> 0.08).
        panel.on_checkbox(true);
        assert_eq!(panel.custom_thickness(), Some(0.0));
        panel.on_switch_in();
        assert_eq!(panel.custom_thickness(), Some(0.08));
        panel.on_checkbox(false);
        // Scrolling checks the box and applies lookup/100.
        panel.on_scroll(7);
        assert!(panel.use_custom);
        assert_eq!(panel.custom_thickness(), Some(0.23));
        // Unchecking keeps the modifier for when it is rechecked.
        panel.on_checkbox(false);
        assert_eq!(panel.custom_thickness(), None);
        panel.on_checkbox(true);
        assert_eq!(panel.custom_thickness(), Some(0.23));
        // Switch-in reapplies the slider value, flag untouched.
        panel.modifier = 9.0;
        panel.on_switch_in();
        assert_eq!(panel.modifier, 0.23);
        assert!(panel.use_custom);
        // Ends of the lookup and clamping.
        panel.on_scroll(1);
        assert_eq!(panel.custom_thickness(), Some(0.01));
        panel.on_scroll(99);
        assert_eq!(panel.slider, 10);
        assert_eq!(panel.custom_thickness(), Some(0.80));
        assert_eq!(thickness_modifier(0, 0), 1.0);
        assert_eq!(thickness_modifier(50, 100), 0.5);
    }

    #[test]
    fn brush_button_spec() {
        let button = BrushButtonSpec::new("grass", 4526, true);
        assert_eq!(button.tooltip(), "grass");
        assert_eq!(button.render_px, 32);
        assert!(button.render_size_valid());
        assert_eq!(BrushButtonSpec::new("grass", 4526, false).render_px, 16);
    }

    #[test]
    fn monster_list_keys_and_creature_spins() {
        use MonsterListKey::*;
        use MonsterListKeyAction::*;
        // Space ticks either way; Delete/Backspace only untick.
        assert_eq!(monster_list_key_action(Space, true, false), Tick);
        assert_eq!(monster_list_key_action(Space, true, true), Tick);
        assert_eq!(monster_list_key_action(Delete, true, true), Tick);
        assert_eq!(monster_list_key_action(Backspace, true, true), Tick);
        assert_eq!(monster_list_key_action(Delete, true, false), PassThrough);
        assert_eq!(monster_list_key_action(Backspace, true, false), PassThrough);
        // No selection (or another key) skips to the parent.
        assert_eq!(monster_list_key_action(Space, false, false), PassThrough);
        assert_eq!(monster_list_key_action(Delete, false, true), PassThrough);
        assert_eq!(monster_list_key_action(Other, true, true), PassThrough);

        // Spin ranges from the panels.
        assert_eq!(MONSTER_SPAWN_TIME_SPIN.clamp(90_000), 86_400);
        assert_eq!(NPC_SPAWN_TIME_SPIN.clamp(90_000), 3_600);
        assert_eq!(SPAWN_DENSITY_SPIN.clamp(-1), 0);
        assert_eq!(MONSTER_WEIGHT_SPIN.clamp(255), 100);
        assert_eq!(spawn_size_spin(30).clamp(0), 1);
        assert_eq!(spawn_size_spin(0).clamp(5), 1);

        // Only the spawn brushes persist their spins on select.
        let values = CreatureSpinValues {
            monster_spawn_time: 90_000,
            monster_spawn_size: 99,
            spawn_density: 10,
            monster_weight: 100,
            npc_spawn_time: 45,
            npc_spawn_size: 2,
        };
        assert!(
            creature_settings_on_select(CreaturePaletteBrush::Monster, &values, 30, 30).is_empty()
        );
        assert!(creature_settings_on_select(CreaturePaletteBrush::Npc, &values, 30, 30).is_empty());
        assert_eq!(
            creature_settings_on_select(CreaturePaletteBrush::SpawnMonster, &values, 30, 30),
            [
                ("CURRENT_SPAWN_MONSTER_RADIUS", 30),
                ("DEFAULT_SPAWN_MONSTER_TIME", 86_400),
                ("SPAWN_MONSTER_DENSITY", 10),
            ]
        );
        assert_eq!(
            creature_settings_on_select(CreaturePaletteBrush::SpawnNpc, &values, 30, 30),
            [
                ("CURRENT_SPAWN_NPC_RADIUS", 2),
                ("DEFAULT_SPAWN_NPC_TIME", 45),
            ]
        );
    }

    #[test]
    fn per_palette_tileset_search_and_switch_memory() {
        use PaletteType::*;
        // Each brush-list page keeps its own tileset/search;
        // clearing one page leaves the others alone.
        let mut states = PaletteTilesetStates {
            terrain: BrushListPageState {
                tileset: Some("nature".to_owned()),
                search: "grass".to_owned(),
            },
            doodad: BrushListPageState {
                tileset: Some("trees".to_owned()),
                search: "pine".to_owned(),
            },
            ..PaletteTilesetStates::default()
        };
        assert_eq!(states.page(Terrain).unwrap().search, "grass");
        assert_eq!(
            states.page(Doodad).unwrap().tileset.as_deref(),
            Some("trees")
        );
        assert!(states.page(Item).is_some() && states.page(Raw).is_some());
        for page in [House, Waypoint, Zones, Monster, Npc, Unknown] {
            assert!(states.page(page).is_none(), "{page:?}");
        }
        states.clear_filter(Terrain);
        assert_eq!(states.terrain, BrushListPageState::default());
        assert_eq!(states.doodad.search, "pine", "doodad untouched");
        states.reset();
        assert_eq!(states, PaletteTilesetStates::default());

        // Tileset switch memory: selection per page, tool
        // remembered on switch-out, stale-tool quirk.
        let nature = Some("nature".to_owned());
        let walls = Some("walls".to_owned());
        let mut memory: TilesetSwitchMemory<&str> = TilesetSwitchMemory::default();
        // Same tileset: no switch pair, nothing recorded.
        assert_eq!(
            memory.switch_tileset(&nature, &nature, Some("eraser")),
            None
        );
        assert_eq!(memory.remembered_tool(&nature), None);
        // Pick grass in nature, eraser tool active, switch to
        // walls: no remembered tool/selection there yet.
        memory.record_selected(&nature, "grass");
        assert_eq!(
            memory.switch_tileset(&nature, &walls, Some("eraser")),
            Some((None, None))
        );
        // Pick stone wall in walls with no tool, switch back:
        // nature restores its eraser and grass.
        memory.record_selected(&walls, "stone wall");
        assert_eq!(
            memory.switch_tileset(&walls, &nature, None),
            Some((Some("eraser"), Some("grass")))
        );
        // Deselect the tool (pick a list brush) and leave:
        // switch-out records nothing, the stale eraser
        // resurrects on the next return.
        assert_eq!(
            memory.switch_tileset(&nature, &walls, None),
            Some((None, Some("stone wall")))
        );
        assert_eq!(
            memory.switch_tileset(&walls, &nature, None),
            Some((Some("eraser"), Some("grass"))),
            "stale remembered tool"
        );
        // All-brushes pseudo-page is its own key; clear forgets.
        assert_eq!(memory.selected(&None), None);
        memory.clear();
        assert_eq!(memory.selected(&nature), None);
        assert_eq!(memory.remembered_tool(&nature), None);

        // Monster search: apply lower-cases, showing the whole
        // tileset clears only the applied filter, text stays.
        let mut search = MonsterSearchState {
            text: "DraGon".to_owned(),
            applied: String::new(),
        };
        assert!(!search.apply());
        assert_eq!(search.applied, "dragon");
        search.show_whole_tileset();
        assert!(search.applied.is_empty());
        assert_eq!(search.text, "DraGon", "field text survives SelectTileset");
        assert!(!search.apply(), "Enter re-applies it");
        search.text.clear();
        assert!(search.apply(), "empty search reselects first");
    }

    #[test]
    fn brush_list_types_settings_and_icon_grid() {
        use BrushListType::*;
        // listTypeMap, exact and case-sensitive.
        assert_eq!(BrushListType::from_setting("large icons"), Some(LargeIcons));
        assert_eq!(BrushListType::from_setting("small icons"), Some(SmallIcons));
        assert_eq!(BrushListType::from_setting("listbox"), Some(Listbox));
        assert_eq!(
            BrushListType::from_setting("textlistbox"),
            Some(TextListbox)
        );
        assert_eq!(BrushListType::from_setting("Large Icons"), None);
        assert_eq!(BrushListType::from_setting(""), None);
        for kind in [LargeIcons, SmallIcons, Listbox, TextListbox] {
            assert_eq!(BrushListType::from_setting(kind.setting_name()), Some(kind));
        }
        // Preferences choices: textlistbox selects nothing and a
        // no-selection write-back writes nothing.
        assert_eq!(LargeIcons.preference_choice(), Some(0));
        assert_eq!(SmallIcons.preference_choice(), Some(1));
        assert_eq!(Listbox.preference_choice(), Some(2));
        assert_eq!(TextListbox.preference_choice(), None);
        assert_eq!(
            BrushListType::from_preference_choice(Some(1)),
            Some(SmallIcons)
        );
        assert_eq!(BrushListType::from_preference_choice(None), None);
        assert_eq!(BrushListType::from_preference_choice(Some(3)), None);
        // Cell/sprite sizes.
        assert!(LargeIcons.is_icon_grid() && SmallIcons.is_icon_grid());
        assert!(!Listbox.is_icon_grid() && !TextListbox.is_icon_grid());
        assert_eq!(LargeIcons.icon_cell_px(), Some(36));
        assert_eq!(SmallIcons.icon_cell_px(), Some(20));
        assert_eq!(Listbox.icon_cell_px(), None);
        assert_eq!(LargeIcons.icon_sprite_px(), Some(32));
        assert_eq!(SmallIcons.icon_sprite_px(), Some(16));
        // SetListType: change invalidates, same/unknown do not.
        let mut panel = BrushPanelListState::default();
        assert_eq!(panel.list_type, Listbox);
        assert_eq!(panel.load_contents(), Some(Listbox));
        assert_eq!(panel.load_contents(), None);
        assert!(!panel.set_list_type(Listbox));
        assert!(panel.loaded);
        assert!(!panel.set_list_type_setting("bogus"));
        assert!(panel.loaded);
        assert!(panel.set_list_type_setting("large icons"));
        assert!(!panel.loaded);
        assert_eq!(panel.load_contents(), Some(LargeIcons));
        // Text listbox loads no box (original crash case).
        assert!(panel.set_list_type(TextListbox));
        assert_eq!(panel.load_contents(), None);
        assert!(panel.loaded);
        // Empty palette reports listbox.
        assert_eq!(palette_list_type(None), Listbox);
        assert_eq!(palette_list_type(Some(SmallIcons)), SmallIcons);
        // Icon grid layout/hit test.
        assert_eq!(icon_grid_columns(180, 36), 5);
        assert_eq!(icon_grid_columns(35, 36), 1);
        assert_eq!(icon_grid_columns(-10, 36), 1);
        assert_eq!(icon_grid_rows(0, 5), 0);
        assert_eq!(icon_grid_rows(11, 5), 3);
        assert_eq!(icon_grid_hit_test(0, 0, 36, 5, 11), Some(0));
        assert_eq!(icon_grid_hit_test(37, 37, 36, 5, 11), Some(6));
        assert_eq!(icon_grid_hit_test(180, 0, 36, 5, 11), None);
        assert_eq!(icon_grid_hit_test(0, 108, 36, 5, 11), None);
        assert_eq!(icon_grid_hit_test(-1, 0, 36, 5, 11), None);
    }

    #[test]
    fn brush_box_selection_and_list_keys() {
        use BrushListKey::*;
        use BrushListType::*;
        // Listbox: first-brush fallback, a null/unlisted
        // SelectBrush keeps the row (the SelectBrush(nullptr)
        // asymmetry), empty category selects nothing.
        let mut list = BrushBoxState::new(Listbox);
        assert_eq!(list.selected_brush(3), Some(0));
        assert_eq!(list.selected_brush(0), None);
        list.select_first(3);
        assert_eq!(list.selected, Some(0));
        assert!(list.select_brush(3, Some(2)));
        assert!(!list.select_brush(3, None));
        assert_eq!(list.selected, Some(2));
        assert!(!list.select_brush(3, Some(3)));
        assert_eq!(list.selected_brush(3), Some(2));
        list.select_first(0);
        assert_eq!(list.selected, None);
        // Icon box: no fallback, a miss deselects.
        let mut icons = BrushBoxState::new(LargeIcons);
        assert_eq!(icons.selected_brush(3), None);
        icons.select_first(3);
        assert_eq!(icons.selected_brush(3), Some(0));
        assert!(icons.select_brush(3, Some(1)));
        assert!(!icons.select_brush(3, None));
        assert_eq!(icons.selected_brush(3), None);
        assert!(icons.select_brush(3, Some(1)));
        assert!(!icons.select_brush(3, Some(9)));
        assert_eq!(icons.selected, None);
        // OnKey routing: page/home/end always stay with the
        // list (case labels inside the setting check), arrows
        // only when LISTBOX_EATS_ALL_EVENTS, the rest forwards;
        // the icon box forwards everything.
        for key in [PageUp, PageDown, Home, End] {
            assert_eq!(
                brush_list_box_key_action(key, false),
                BrushListKeyAction::ListSelection,
                "{key:?}"
            );
        }
        for key in [Up, Down, Left, Right] {
            assert_eq!(
                brush_list_box_key_action(key, true),
                BrushListKeyAction::ListSelection,
                "{key:?}"
            );
            assert_eq!(
                brush_list_box_key_action(key, false),
                BrushListKeyAction::ForwardToCanvas,
                "{key:?}"
            );
        }
        assert_eq!(
            brush_list_box_key_action(Other, true),
            BrushListKeyAction::ForwardToCanvas
        );
        for key in [Up, Down, PageUp, Home, Other] {
            assert_eq!(
                brush_icon_box_key_action(key),
                BrushListKeyAction::ForwardToCanvas,
                "{key:?}"
            );
        }
        // Selection movement: steps clamp, page steps by the
        // visible rows, left/right and forwarded arrows (setting
        // off) move nothing, empty list never selects.
        assert_eq!(
            brush_list_box_key_selection(Down, true, Some(1), 5, 2),
            Some(2)
        );
        assert_eq!(
            brush_list_box_key_selection(Down, false, Some(1), 5, 2),
            None
        );
        assert_eq!(
            brush_list_box_key_selection(PageDown, false, Some(1), 5, 2),
            Some(3)
        );
        assert_eq!(
            brush_list_box_key_selection(Up, true, Some(0), 5, 2),
            Some(0)
        );
        assert_eq!(
            brush_list_box_key_selection(End, true, Some(0), 5, 2),
            Some(4)
        );
        assert_eq!(
            brush_list_box_key_selection(Home, true, Some(4), 5, 2),
            Some(0)
        );
        assert_eq!(
            brush_list_box_key_selection(Left, true, Some(1), 5, 2),
            None
        );
        assert_eq!(brush_list_box_key_selection(Down, true, None, 0, 2), None);
        // OnDrawItem creature fallback: monster wins over NPC,
        // 0/missing becomes 197.
        assert_eq!(brush_list_row_look_type(Some(21), Some(130)), 21);
        assert_eq!(brush_list_row_look_type(None, Some(130)), 130);
        assert_eq!(brush_list_row_look_type(Some(0), Some(130)), 197);
        assert_eq!(brush_list_row_look_type(None, None), 197);
    }
}
