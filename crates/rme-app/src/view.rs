//! View check-actions (`SHOW_*` plus the ghost/highlight checks): the toggle table, its mapping to
//! `Config::Key` settings, and the pure drawing decisions behind
//! them (`MainMenuBar::OnChangeViewSettings` / `UpdateViewMenu` in
//! `main_menubar.cpp`, `DrawingOptions` in `map_drawer.cpp`).
//!
//! Menu labels and order follow the shipped `data/menubar.xml` View
//! menu (mnemonics stripped), including its `Lights` and
//! `Show Indicators` submenus. `SHOW_EXTRA` is registered in the
//! original but absent from the shipped menubar.xml, so it has no
//! label or hotkey there; it is listed after "Show all floors"
//! (where the ghost items sit) as "Show ingame", because its
//! checked state is exactly `DrawingOptions::ingame`
//! (`ingame = !SHOW_EXTRA`, and the menu checks it when
//! `SHOW_EXTRA` is false).
//!
//! `SHOW_AS_MINIMAP` and `SHOW_AVOIDABLES` have no entry in the
//! original `Settings::IO` table, so they are never written to
//! `rme.cfg` and always start unchecked; toggling them only changes
//! the in-memory setting for the session, exactly as the original
//! `g_settings.setInteger` does. The same holds here: the
//! `Settings` model keeps the value in memory but its serializer
//! skips section-less keys.

use rme_core::{ConfigKey, Position, Settings};

/// Which part of the View menu a toggle sits in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewGroup {
    Main,
    Lights,
    Indicators,
}

/// One `SHOW_*` check-action and the setting it persists to.
#[derive(Debug, Clone, Copy)]
pub struct ViewToggle {
    /// Menubar action name (`MAKE_ACTION` in the original).
    pub action: &'static str,
    /// Menu label from `data/menubar.xml`, mnemonic stripped.
    pub label: &'static str,
    /// The `Config::Key` the checked state persists to. Note the
    /// renames: `SHOW_SPECIAL` -> `SHOW_SPECIAL_TILES`,
    /// `SHOW_ONLY_COLORS` -> `SHOW_ONLY_TILEFLAGS`,
    /// `SHOW_ONLY_MODIFIED` -> `SHOW_ONLY_MODIFIED_TILES`,
    /// `SHOW_PATHING` -> `SHOW_BLOCKING`.
    pub key: ConfigKey,
    /// The menu is checked when the setting is *false*
    /// (`SHOW_EXTRA` only).
    pub inverted: bool,
    pub group: ViewGroup,
}

const fn toggle(
    action: &'static str,
    label: &'static str,
    key: ConfigKey,
    group: ViewGroup,
) -> ViewToggle {
    ViewToggle {
        action,
        label,
        key,
        inverted: false,
        group,
    }
}

/// All 26 View check-actions (23 `SHOW_*` plus ghost/highlight),
/// in View-menu order.
pub const VIEW_TOGGLES: &[ViewToggle] = &[
    toggle(
        "SHOW_SHADE",
        "Show shade",
        ConfigKey::ShowShade,
        ViewGroup::Main,
    ),
    toggle(
        "SHOW_ALL_FLOORS",
        "Show all floors",
        ConfigKey::ShowAllFloors,
        ViewGroup::Main,
    ),
    // Not in the shipped menubar.xml; see the module docs.
    ViewToggle {
        action: "SHOW_EXTRA",
        label: "Show ingame",
        key: ConfigKey::ShowExtra,
        inverted: true,
        group: ViewGroup::Main,
    },
    toggle(
        "GHOST_ITEMS",
        "Ghost loose items",
        ConfigKey::TransparentItems,
        ViewGroup::Main,
    ),
    toggle(
        "GHOST_HIGHER_FLOORS",
        "Ghost higher floors",
        ConfigKey::TransparentFloors,
        ViewGroup::Main,
    ),
    toggle(
        "SHOW_INGAME_BOX",
        "Show client box",
        ConfigKey::ShowIngameBox,
        ViewGroup::Main,
    ),
    toggle(
        "SHOW_LIGHTS",
        "Show lights",
        ConfigKey::ShowLights,
        ViewGroup::Lights,
    ),
    toggle(
        "SHOW_LIGHT_STRENGTH",
        "Show light strength",
        ConfigKey::ShowLightStrength,
        ViewGroup::Lights,
    ),
    toggle(
        "SHOW_GRID",
        "Show Grid",
        ConfigKey::ShowGrid,
        ViewGroup::Main,
    ),
    toggle(
        "HIGHLIGHT_ITEMS",
        "Highlight items",
        ConfigKey::HighlightItems,
        ViewGroup::Main,
    ),
    toggle(
        "SHOW_MONSTERS",
        "Show monsters",
        ConfigKey::ShowMonsters,
        ViewGroup::Main,
    ),
    toggle(
        "SHOW_SPAWNS_MONSTER",
        "Show monsters spawns",
        ConfigKey::ShowSpawnsMonster,
        ViewGroup::Main,
    ),
    toggle(
        "SHOW_NPCS",
        "Show npcs",
        ConfigKey::ShowNpcs,
        ViewGroup::Main,
    ),
    toggle(
        "SHOW_SPAWNS_NPC",
        "Show npcs spawns",
        ConfigKey::ShowSpawnsNpc,
        ViewGroup::Main,
    ),
    toggle(
        "SHOW_SPECIAL",
        "Show special",
        ConfigKey::ShowSpecialTiles,
        ViewGroup::Main,
    ),
    toggle(
        "SHOW_AS_MINIMAP",
        "Show as minimap",
        ConfigKey::ShowAsMinimap,
        ViewGroup::Main,
    ),
    toggle(
        "SHOW_ONLY_COLORS",
        "Only show colors",
        ConfigKey::ShowOnlyTileflags,
        ViewGroup::Main,
    ),
    toggle(
        "SHOW_ONLY_MODIFIED",
        "Only show modified",
        ConfigKey::ShowOnlyModifiedTiles,
        ViewGroup::Main,
    ),
    toggle(
        "SHOW_HOUSES",
        "Show houses",
        ConfigKey::ShowHouses,
        ViewGroup::Main,
    ),
    toggle(
        "SHOW_PATHING",
        "Show pathing",
        ConfigKey::ShowBlocking,
        ViewGroup::Main,
    ),
    toggle(
        "SHOW_TOOLTIPS",
        "Show Tooltips",
        ConfigKey::ShowTooltips,
        ViewGroup::Main,
    ),
    toggle(
        "SHOW_PREVIEW",
        "Show Preview",
        ConfigKey::ShowPreview,
        ViewGroup::Main,
    ),
    toggle(
        "SHOW_WALL_HOOKS",
        "Show Wall Hooks",
        ConfigKey::ShowWallHooks,
        ViewGroup::Indicators,
    ),
    toggle(
        "SHOW_PICKUPABLES",
        "Show Pickupables",
        ConfigKey::ShowPickupables,
        ViewGroup::Indicators,
    ),
    toggle(
        "SHOW_MOVEABLES",
        "Show Moveables",
        ConfigKey::ShowMoveables,
        ViewGroup::Indicators,
    ),
    toggle(
        "SHOW_AVOIDABLES",
        "Show Avoidables",
        ConfigKey::ShowAvoidables,
        ViewGroup::Indicators,
    ),
];

pub fn view_toggle(action: &str) -> Option<&'static ViewToggle> {
    VIEW_TOGGLES.iter().find(|toggle| toggle.action == action)
}

/// Menu check state for a toggle (`MainMenuBar::UpdateViewMenu`).
pub fn view_checked(settings: &Settings, toggle: &ViewToggle) -> bool {
    settings.get_boolean(toggle.key) != toggle.inverted
}

/// Persists a menu check state (`OnChangeViewSettings` writes every
/// toggle back as 0/1, so e.g. a hand-edited `SHOW_GRID=2` becomes
/// 1 on the first toggle).
pub fn set_view_checked(settings: &mut Settings, toggle: &ViewToggle, checked: bool) {
    settings.set_boolean(toggle.key, checked != toggle.inverted);
}

/// Flips one toggle by action name, returning the new check state,
/// or `None` when the action is not a view toggle. Turning
/// `SHOW_ALL_FLOORS` off also forces the selection type to the
/// current floor, as `OnChangeViewSettings` does
/// (`SELECT_CURRENT_FLOOR` = 0 in `gui_ids.h`).
pub fn toggle_view_action(settings: &mut Settings, action: &str) -> Option<bool> {
    let toggle = view_toggle(action)?;
    let checked = !view_checked(settings, toggle);
    set_view_checked(settings, toggle, checked);
    if action == "SHOW_ALL_FLOORS" && !checked {
        settings.set_integer(ConfigKey::SelectionType, 0);
    }
    Some(checked)
}

/// `DrawingOptions` snapshot for one frame, read from the settings
/// the way `MapCanvas::OnPaint` fills it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ViewOptions {
    pub show_shade: bool,
    pub show_all_floors: bool,
    /// `options.ingame = !SHOW_EXTRA`: hide editor extras (brush
    /// preview, selection, light-strength indicators).
    pub ingame: bool,
    pub show_ingame_box: bool,
    pub show_lights: bool,
    pub show_light_strength: bool,
    /// `SHOW_GRID` is an int in the original; any nonzero shows
    /// the grid (`if (options.show_grid && zoom <= 10)`).
    pub show_grid: bool,
    pub show_monsters: bool,
    pub show_spawns_monster: bool,
    pub show_npcs: bool,
    pub show_spawns_npc: bool,
    pub show_special_tiles: bool,
    pub show_as_minimap: bool,
    pub show_only_colors: bool,
    pub show_only_modified: bool,
    pub show_houses: bool,
    pub show_blocking: bool,
    pub show_tooltips: bool,
    pub show_preview: bool,
    pub show_hooks: bool,
    pub show_pickupables: bool,
    pub show_moveables: bool,
    pub show_avoidables: bool,
    /// `TRANSPARENT_ITEMS` (`GHOST_ITEMS`): loose items at half
    /// alpha in `BlitItem`.
    pub transparent_items: bool,
    /// `TRANSPARENT_FLOORS` (`GHOST_HIGHER_FLOORS`): the floor
    /// above drawn ghosted (`DrawHigherFloors`).
    pub transparent_floors: bool,
    /// `HIGHLIGHT_ITEMS`: ground tint darkened by item count.
    pub highlight_items: bool,
    /// `HIDE_ITEMS_WHEN_ZOOMED` (preferences, default on): items
    /// hidden below 3.2 px/tile (divisor zoom > 10).
    pub hide_items_when_zoomed: bool,
    /// `SHOW_PERFORMANCE_STATS`: the FPS/CPU/RAM overlay
    /// (`DrawPerformanceStats`, drawn last).
    pub show_performance_stats: bool,
    /// `SHOW_ITEMS` (default on, no View-menu toggle): pickupable
    /// items are skipped in `BlitItem` when it is off.
    pub show_items: bool,
}

impl ViewOptions {
    pub fn from_settings(settings: &Settings) -> Self {
        let get = |key| settings.get_boolean(key);
        Self {
            show_shade: get(ConfigKey::ShowShade),
            show_all_floors: get(ConfigKey::ShowAllFloors),
            ingame: !get(ConfigKey::ShowExtra),
            show_ingame_box: get(ConfigKey::ShowIngameBox),
            show_lights: get(ConfigKey::ShowLights),
            show_light_strength: get(ConfigKey::ShowLightStrength),
            show_grid: settings.get_integer(ConfigKey::ShowGrid) != 0,
            show_monsters: get(ConfigKey::ShowMonsters),
            show_spawns_monster: get(ConfigKey::ShowSpawnsMonster),
            show_npcs: get(ConfigKey::ShowNpcs),
            show_spawns_npc: get(ConfigKey::ShowSpawnsNpc),
            show_special_tiles: get(ConfigKey::ShowSpecialTiles),
            show_as_minimap: get(ConfigKey::ShowAsMinimap),
            show_only_colors: get(ConfigKey::ShowOnlyTileflags),
            show_only_modified: get(ConfigKey::ShowOnlyModifiedTiles),
            show_houses: get(ConfigKey::ShowHouses),
            show_blocking: get(ConfigKey::ShowBlocking),
            show_tooltips: get(ConfigKey::ShowTooltips),
            show_preview: get(ConfigKey::ShowPreview),
            show_hooks: get(ConfigKey::ShowWallHooks),
            show_pickupables: get(ConfigKey::ShowPickupables),
            show_moveables: get(ConfigKey::ShowMoveables),
            show_avoidables: get(ConfigKey::ShowAvoidables),
            transparent_items: get(ConfigKey::TransparentItems),
            transparent_floors: get(ConfigKey::TransparentFloors),
            highlight_items: get(ConfigKey::HighlightItems),
            hide_items_when_zoomed: get(ConfigKey::HideItemsWhenZoomed),
            show_performance_stats: get(ConfigKey::ShowPerformanceStats),
            show_items: get(ConfigKey::ShowItems),
        }
    }

    /// `DrawingOptions::SetIngame`: the set a screenshot frame
    /// draws with (`MapCanvas::OnPaint` while
    /// `screenshot_buffer` is set) — monsters and NPCs shown,
    /// spawns, houses, shade, grid and every editor extra off,
    /// all floors, items never hidden by zoom.
    pub fn ingame() -> Self {
        Self {
            show_shade: false,
            show_all_floors: true,
            ingame: true,
            show_ingame_box: false,
            show_lights: false,
            show_light_strength: false,
            show_grid: false,
            show_monsters: true,
            show_spawns_monster: false,
            show_npcs: true,
            show_spawns_npc: false,
            show_special_tiles: false,
            show_as_minimap: false,
            show_only_colors: false,
            show_only_modified: false,
            show_houses: false,
            show_blocking: false,
            show_tooltips: false,
            show_preview: false,
            show_hooks: false,
            show_pickupables: false,
            show_moveables: false,
            show_avoidables: false,
            transparent_items: false,
            transparent_floors: false,
            highlight_items: false,
            hide_items_when_zoomed: false,
            show_performance_stats: false,
            show_items: true,
        }
    }

    /// `BuildingPreviewCanvas::ConfigureDrawingOptions`:
    /// `SetIngame` plus monsters and NPCs off, whatever the
    /// View toggles say. The building-walls panel previews on
    /// the main canvas, so while it is open the canvas draws
    /// with these instead of the settings.
    pub fn building_preview() -> Self {
        Self {
            show_monsters: false,
            show_npcs: false,
            ..Self::ingame()
        }
    }

    /// `DrawingOptions::isOnlyColors`: tiles draw as flat colour
    /// squares and contents are hidden.
    pub fn only_colors(&self) -> bool {
        self.show_as_minimap || self.show_only_colors
    }

    /// `DrawingOptions::isTooltips`.
    pub fn tooltips(&self) -> bool {
        self.show_tooltips && !self.only_colors()
    }

    /// `DrawingOptions::isTileIndicators`: the per-tile editor
    /// indicators (pickupable/moveable, house exit, spawn
    /// markers) only run when one of these toggles is on and
    /// only-colors is off. Note `show_avoidables` alone does
    /// not enable them in the original.
    pub fn tile_indicators(&self) -> bool {
        !self.only_colors()
            && (self.show_pickupables
                || self.show_moveables
                || self.show_houses
                || self.show_spawns_monster
                || self.show_spawns_npc)
    }
}

/// Floors drawn for `floor`, topmost (largest z, the lowest floor)
/// first: `MapDrawer::SetupVars` starts at the ground layer (7)
/// above ground, or two floors below the current one underground,
/// and always ends at the current floor. Without all-floors only
/// the current floor draws.
pub fn floor_draw_order(floor: i32, show_all_floors: bool) -> Vec<i32> {
    if !show_all_floors {
        return vec![floor];
    }
    let start_z = if floor < 8 { 7 } else { (floor + 2).min(15) };
    (floor..=start_z).rev().collect()
}

/// Screen offset of a tile on floor `z` relative to the current
/// floor, in tiles (`getDrawPosition`: each floor below the
/// current one shifts one tile south-east).
pub fn floor_offset_tiles(floor: i32, z: i32) -> i32 {
    z - floor
}

/// Whether the shade quad is drawn: `DrawShade` darkens everything
/// below the current floor with black at alpha 128 just before the
/// current floor draws, when more than one floor is shown.
pub fn shade_applies(options: &ViewOptions, floor: i32) -> bool {
    options.show_shade && floor_draw_order(floor, options.show_all_floors).len() > 1
}

/// Inputs to the ground tint computation (`MapDrawer::DrawTile`).
#[derive(Debug, Clone, Copy, Default)]
pub struct TintInputs {
    pub blocking: bool,
    pub house_id: Option<u32>,
    /// House being painted (`current_house_id`), 0 when none.
    pub current_house_id: u32,
    pub protection_zone: bool,
    pub pvp_zone: bool,
    pub no_logout: bool,
    pub no_pvp: bool,
    /// The tile belongs to the zone brush's selected zone.
    pub zone_active: bool,
    pub zone_count: usize,
    /// Spawn areas covering the tile (`getSpawnMonsterCount`).
    pub spawn_monster_count: u32,
    pub spawn_npc_count: u32,
    /// Items on the tile (`HIGHLIGHT_ITEMS` factor by count).
    pub item_count: usize,
    /// The tile's last item is a border piece, which suppresses
    /// the highlight (`!tile->items.back()->isBorder()`).
    pub last_item_is_border: bool,
    /// Outside the preview focus set (`IsPreviewDimmed`): the
    /// tint base is (96, 96, 96) instead of white.
    pub preview_dimmed: bool,
}

/// The `(r, g, b)` multiplier `DrawTile` applies to the ground (and
/// border items), starting from white. In only-colors mode a
/// non-white tint is drawn as a flat square at alpha 128 instead.
pub fn tile_tint(options: &ViewOptions, inputs: &TintInputs) -> (u8, u8, u8) {
    let base = rme_editor::application::preview_dimmed_tint(inputs.preview_dimmed);
    let (mut r, mut g, mut b) = (u16::from(base.0), u16::from(base.1), u16::from(base.2));
    let showspecial = options.show_only_colors || options.show_special_tiles;
    if options.show_blocking && inputs.blocking {
        g = g / 3 * 2;
        b = b / 3 * 2;
    }
    if options.highlight_items
        && !options.show_as_minimap
        && inputs.item_count > 0
        && !inputs.last_item_is_border
    {
        // `DrawTile`: r and g scaled by a per-count factor, so
        // tiles carrying items stand out blue-ish against ground.
        const FACTOR: [f32; 5] = [0.75, 0.6, 0.48, 0.40, 0.33];
        let factor = FACTOR[inputs.item_count.min(5) - 1];
        g = (g as f32 * factor) as u16;
        r = (r as f32 * factor) as u16;
    }
    if options.show_spawns_monster && inputs.spawn_monster_count > 0 {
        let f = 0.7f32.powi(inputs.spawn_monster_count as i32);
        g = (g as f32 * f) as u16;
        b = (b as f32 * f) as u16;
    }
    if options.show_spawns_npc && inputs.spawn_npc_count > 0 {
        let f = 0.7f32.powi(inputs.spawn_npc_count as i32);
        g = (g as f32 * f) as u16;
        b = (b as f32 * f) as u16;
    }
    if options.show_houses && inputs.house_id.is_some() {
        r /= 2;
        if inputs.house_id != Some(inputs.current_house_id) {
            g /= 2;
        }
    } else if showspecial && inputs.protection_zone {
        r /= 2;
        b /= 2;
    }
    if showspecial && inputs.pvp_zone {
        g = r / 4;
        b = b / 3 * 2;
    }
    if showspecial && inputs.zone_active {
        b = (b as f32 / 1.3) as u16;
        r = (r as f32 / 1.5) as u16;
        g /= 2;
    }
    if showspecial && ((inputs.zone_count > 0 && !inputs.zone_active) || inputs.zone_count > 1) {
        r = (r as f32 / 1.4) as u16;
        g = (g as f32 / 1.6) as u16;
        b = (b as f32 / 1.3) as u16;
    }
    if showspecial && inputs.no_logout {
        b /= 2;
    }
    if showspecial && inputs.no_pvp {
        g /= 2;
    }
    (r as u8, g as u8, b as u8)
}

/// Client-box geometry in tile coordinates (`DrawIngameBox`),
/// relative to the centre ("player") tile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IngameBox {
    /// 19x15 client buffer (`ClientMapWidth + 1` by
    /// `ClientMapHeight + 1`): min offset and size.
    pub buffer_min: (i32, i32),
    pub buffer_size: (i32, i32),
    /// 15x11 actually-visible area inside the buffer.
    pub visible_min: (i32, i32),
    pub visible_size: (i32, i32),
}

pub fn ingame_box_tiles() -> IngameBox {
    // buffer_tiles 19x15, offset 19/2=9, 15/2=7;
    // visible_tiles 15x11, offset 15/2=7, 11/2=5.
    IngameBox {
        buffer_min: (-9, -7),
        buffer_size: (19, 15),
        visible_min: (-7, -5),
        visible_size: (15, 11),
    }
}

/// Grid line positions along one axis: tile boundaries every
/// `zoom` pixels starting from `origin` (the screen position of a
/// tile boundary), covering `[start, end]`. The original draws
/// white lines at alpha 128 over the whole canvas
/// (`MapDrawer::DrawGrid`), gated by `zoom <= 10` in its divisor
/// zoom, i.e. at least 3.2 px per tile here.
pub fn grid_line_positions(origin: f32, zoom: f32, start: f32, end: f32) -> Vec<f32> {
    if zoom <= 0.0 {
        return Vec::new();
    }
    let first = origin + ((start - origin) / zoom).ceil() * zoom;
    let mut positions = Vec::new();
    let mut position = first;
    while position <= end {
        positions.push(position);
        position += zoom;
    }
    positions
}

pub fn grid_visible(options: &ViewOptions, zoom_px_per_tile: f32) -> bool {
    options.show_grid && zoom_px_per_tile >= 3.2
}

/// Which item indicators a tile shows (`DrawTileIndicators`): the
/// editor-sprite indicators for pickupable/moveable items (a
/// combined sprite when an item is both) and avoidable items.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ItemIndicators {
    pub pickupable: bool,
    pub moveable: bool,
    pub avoidable: bool,
    /// Per-item indicator counts (`DrawTileIndicators` draws
    /// one indicator per item, so a pickupable-only and a
    /// moveable-only item draw two separate indicators, not
    /// the combined one).
    pub pickupable_only: u32,
    pub moveable_only: u32,
    pub pickupable_moveable: u32,
    pub avoidable_items: u32,
    /// Ground avoidable: drawn white regardless of house
    /// tiles and without the zoom gate.
    pub avoidable_ground: bool,
}

/// Hook indicator polygon in 32px tile coordinates
/// (`DrawHookIndicator`, blue at alpha 200): a south hook points
/// down-left of centre, an east hook right-down. `None` for items
/// without a hook.
pub fn hook_polygon(hook_south: bool, hook_east: bool) -> Option<[(f32, f32); 4]> {
    if hook_south {
        // x -= 10, y += 10 from the tile origin the caller passes
        // (draw position after elevation); points relative to it.
        Some([(-10.0, 10.0), (0.0, 10.0), (10.0, 20.0), (0.0, 20.0)])
    } else if hook_east {
        Some([(10.0, -10.0), (20.0, 0.0), (10.0, 10.0), (0.0, 0.0)])
    } else {
        None
    }
}

/// Light-strength indicator square (`DrawLightStrength`): a
/// colour square of `size` px (in 32px tile coordinates) at
/// `offset` from the tile's top-left, over a black square one
/// pixel larger on the top/left. `None` when the item emits no
/// light.
pub fn light_strength_square(intensity: u8) -> Option<(i32, i32)> {
    if intensity == 0 {
        return None;
    }
    let start_offset = (32 - i32::from(intensity)).max(16);
    Some((start_offset, 32 - start_offset))
}

/// Alpha for one item blit under `GHOST_ITEMS`
/// (`MapDrawer::BlitItem`, non-ephemeral): halved unless the item
/// is a splash, or a ground/border piece whose sprite is a single
/// tile. The original compares `GameSprite::getWidth/Height`
/// against 1, but those return the sprite sheet size in *pixels*
/// (32 or 64), so in practice ground and border pieces ghost too,
/// despite the "except ground" help text; that behaviour is kept
/// by passing the pixel size here.
pub fn ghost_item_alpha(
    transparent_items: bool,
    is_ground_tile: bool,
    is_splash: bool,
    is_border: bool,
    sprite_width_px: u32,
    sprite_height_px: u32,
    alpha: u8,
) -> u8 {
    let big_sprite = sprite_width_px > 1 || sprite_height_px > 1;
    if transparent_items
        && (!is_ground_tile || big_sprite)
        && !is_splash
        && (!is_border || big_sprite)
    {
        alpha / 2
    } else {
        alpha
    }
}

/// The floor `DrawHigherFloors` ghosts over the current one:
/// `floor - 1`, except at floor 0 and at the ground layer
/// boundary (floor 8, where the floor above is the surface).
pub fn ghost_higher_floor(options: &ViewOptions, floor: i32) -> Option<i32> {
    if options.transparent_floors && floor != 0 && floor != 8 {
        Some(floor - 1)
    } else {
        None
    }
}

/// Whether loose items are hidden at this zoom
/// (`hide_items_when_zoomed && zoom > 10` in divisor zoom, i.e.
/// below 3.2 px per tile).
pub fn items_hidden_when_zoomed(options: &ViewOptions, zoom_px_per_tile: f32) -> bool {
    options.hide_items_when_zoomed && zoom_px_per_tile < 3.2
}

/// Selection mode radio/check actions (Edit → Selection Mode in
/// `data/menubar.xml`): compensate is a check on
/// `COMPENSATED_SELECT` (default on), the rest are radios on
/// `SELECTION_TYPE` (`SELECT_CURRENT_FLOOR` 0, `SELECT_ALL_FLOORS`
/// 1, `SELECT_VISIBLE_FLOORS` 2 in `gui_ids.h`).
pub fn selection_mode_checked(settings: &Settings, action: &str) -> Option<bool> {
    let selection_type = settings.get_integer(ConfigKey::SelectionType);
    Some(match action {
        "SELECT_MODE_COMPENSATE" => settings.get_boolean(ConfigKey::CompensatedSelect),
        "SELECT_MODE_CURRENT" => selection_type == 0,
        "SELECT_MODE_LOWER" => selection_type == 1,
        // `LoadValues` checks Visible for any other stored value.
        "SELECT_MODE_VISIBLE" => selection_type != 0 && selection_type != 1,
        _ => return None,
    })
}

/// Applies one Selection Mode action (`OnSelectionTypeChange`):
/// compensate flips, radios set the type. Returns the new check
/// state, or `None` for other actions. Lower/Visible are only
/// reachable while all floors show (the original disables them
/// otherwise and forces current-floor), but the setting write
/// itself is unconditional there too.
pub fn set_selection_mode(settings: &mut Settings, action: &str) -> Option<bool> {
    match action {
        "SELECT_MODE_COMPENSATE" => {
            let checked = !settings.get_boolean(ConfigKey::CompensatedSelect);
            settings.set_boolean(ConfigKey::CompensatedSelect, checked);
            Some(checked)
        }
        "SELECT_MODE_CURRENT" => {
            settings.set_integer(ConfigKey::SelectionType, 0);
            Some(true)
        }
        "SELECT_MODE_LOWER" => {
            settings.set_integer(ConfigKey::SelectionType, 1);
            Some(true)
        }
        "SELECT_MODE_VISIBLE" => {
            settings.set_integer(ConfigKey::SelectionType, 2);
            Some(true)
        }
        _ => None,
    }
}

/// One floor's rectangle of a boundbox selection, inclusive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BoundboxRect {
    pub z: i32,
    pub min_x: i32,
    pub min_y: i32,
    pub max_x: i32,
    pub max_y: i32,
}

/// Boundbox selection rectangles by selection type
/// (`MapCanvas::OnMouseRelease`): current floor only; all floors
/// from 15 down to the current one ("Lower Floors"); or visible
/// floors (7 down to current above ground, current+2 down to
/// current underground). With compensation the rectangle starts
/// shifted north-west by the surface offset and steps south-east
/// one tile per floor at and below the ground layer, so the same
/// screen column is selected on every floor. An unknown stored
/// type leaves the original's start/end at their (0, 0, 0)
/// initialisers, so the action-button boundbox selects the tile
/// at the origin if one exists (the properties-button boundbox
/// has its own switch and selects nothing then; the GUI guards
/// that path).
pub fn boundbox_rects(
    start: Position,
    end: Position,
    floor: i32,
    selection_type: i32,
    compensated: bool,
) -> Vec<BoundboxRect> {
    let (mut min_x, mut max_x) = (start.x.min(end.x), start.x.max(end.x));
    let (mut min_y, mut max_y) = (start.y.min(end.y), start.y.max(end.y));
    let start_z = match selection_type {
        0 => {
            return vec![BoundboxRect {
                z: floor,
                min_x,
                min_y,
                max_x,
                max_y,
            }]
        }
        1 => 15,
        2 => {
            if floor < 8 {
                7
            } else {
                (floor + 2).min(15)
            }
        }
        _ => {
            return vec![BoundboxRect {
                z: 0,
                min_x: 0,
                min_y: 0,
                max_x: 0,
                max_y: 0,
            }]
        }
    };
    if compensated && floor < 7 {
        let shift = 7 - floor;
        min_x -= shift;
        max_x -= shift;
        min_y -= shift;
        max_y -= shift;
    }
    let mut rects = Vec::new();
    let mut z = start_z;
    while z >= floor {
        rects.push(BoundboxRect {
            z,
            min_x,
            min_y,
            max_x,
            max_y,
        });
        if compensated && z <= 7 {
            min_x += 1;
            max_x += 1;
            min_y += 1;
            max_y += 1;
        }
        z -= 1;
    }
    rects
}

/// Which `getBrushColor` bucket a brush preview falls in
/// (`MapDrawer::DrawBrush` + `BrushColor`): terrain/table/carpet
/// use the cursor colour, house/flag the alternate cursor
/// colour, spawn/eraser the invalid red, everything else
/// (zone, raw handled by sprite, ...) the blank white.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BrushPreviewColor {
    Brush,
    HouseFlag,
    SpawnEraser,
    Valid,
    Invalid,
    Blank,
}

/// `MapDrawer::getBrushColor`: settings channels truncate to
/// `uint8_t` exactly as the C++ assignment does.
pub fn brush_preview_color(settings: &Settings, kind: BrushPreviewColor) -> [u8; 4] {
    let channel = |key| settings.get_integer(key) as u8;
    match kind {
        BrushPreviewColor::Brush => [
            channel(ConfigKey::CursorRed),
            channel(ConfigKey::CursorGreen),
            channel(ConfigKey::CursorBlue),
            channel(ConfigKey::CursorAlpha),
        ],
        BrushPreviewColor::HouseFlag => [
            channel(ConfigKey::CursorAltRed),
            channel(ConfigKey::CursorAltGreen),
            channel(ConfigKey::CursorAltBlue),
            channel(ConfigKey::CursorAltAlpha),
        ],
        BrushPreviewColor::SpawnEraser | BrushPreviewColor::Invalid => [166, 0, 0, 128],
        BrushPreviewColor::Valid => [0, 166, 0, 128],
        BrushPreviewColor::Blank => [255, 255, 255, 128],
    }
}

/// `MapDrawer::getCheckColor` (door / house-exit /
/// optional-border previews): green where the brush can draw,
/// red where it cannot.
pub fn brush_check_color(settings: &Settings, can_draw: bool) -> [u8; 4] {
    brush_preview_color(
        settings,
        if can_draw {
            BrushPreviewColor::Valid
        } else {
            BrushPreviewColor::Invalid
        },
    )
}

/// Tiles a brush preview fills (`DrawBrush`, non-dragging):
/// the square `-radius..=radius` block, or the circle of
/// tiles whose centre distance is `< radius + 0.005` (the
/// loop runs one tile past the radius on every side, which
/// matters at radius 0: only the centre qualifies).
pub fn brush_preview_cells(center: Position, radius: i32, circle: bool) -> Vec<Position> {
    let radius = radius.max(0);
    let mut cells = Vec::new();
    for dy in -radius - 1..=radius + 1 {
        for dx in -radius - 1..=radius + 1 {
            let inside = if circle {
                ((dx * dx + dy * dy) as f64).sqrt() < f64::from(radius) + 0.005
            } else {
                dx.abs() <= radius && dy.abs() <= radius
            };
            if inside {
                cells.push(center.offset(dx, dy, 0));
            }
        }
    }
    cells
}

/// Wall-brush preview (`DrawBrush` wall branch): only the
/// perimeter of the square footprint is filled (top and
/// bottom rows whole, side columns between them); a single
/// tile at radius 0.
pub fn wall_preview_cells(center: Position, radius: i32) -> Vec<Position> {
    brush_preview_cells(center, radius, false)
        .into_iter()
        .filter(|cell| {
            radius == 0
                || (cell.x - center.x).abs() == radius
                || (cell.y - center.y).abs() == radius
        })
        .collect()
}

/// Shift-drag draw footprint (`dragging_draw` release in
/// `OnMouseActionRelease`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DragDrawShape {
    /// Wall brush: the rectangle perimeter only.
    WallPerimeter,
    /// Square brush shape: the whole rectangle.
    Square,
    /// Circle brush shape: a circle whose diameter is the
    /// larger drag extent, anchored at the press tile and
    /// extending towards the release tile.
    Circle,
}

/// Tiles a `dragging_draw` release stamps, in the original's
/// scan order (wall/square scan the border ring too, but only
/// draw tiles are returned; the border list is
/// [`dragging_draw_border_positions`]).
pub fn dragging_draw_positions(
    start: Position,
    end: Position,
    shape: DragDrawShape,
) -> Vec<Position> {
    let (min_x, max_x) = (start.x.min(end.x), start.x.max(end.x));
    let (min_y, max_y) = (start.y.min(end.y), start.y.max(end.y));
    match shape {
        DragDrawShape::WallPerimeter => {
            let mut cells = Vec::new();
            for y in min_y..=max_y {
                for x in min_x..=max_x {
                    if x == min_x || x == max_x || y == min_y || y == max_y {
                        cells.push(Position::new(x, y, start.z));
                    }
                }
            }
            cells
        }
        DragDrawShape::Square => {
            let mut cells = Vec::new();
            for x in min_x..=max_x {
                for y in min_y..=max_y {
                    cells.push(Position::new(x, y, start.z));
                }
            }
            cells
        }
        DragDrawShape::Circle => {
            let width = (max_x - min_x).max(max_y - min_y);
            let start_x = if end.x < start.x {
                start.x - width
            } else {
                start.x
            };
            let start_y = if end.y < start.y {
                start.y - width
            } else {
                start.y
            };
            let center_x = start_x + width / 2;
            let center_y = start_y + width / 2;
            let radii = f64::from(width) / 2.0 + 0.005;
            let mut cells = Vec::new();
            for y in start_y - 1..=start_y + width + 1 {
                for x in start_x - 1..=start_x + width + 1 {
                    let dx = f64::from(center_x - x);
                    let dy = f64::from(center_y - y);
                    if (dx * dx + dy * dy).sqrt() < radii {
                        cells.push(Position::new(x, y, start.z));
                    }
                }
            }
            cells
        }
    }
}

/// The `tilestoborder` list of `MapCanvas::getTilesToDraw`
/// (non-fill): the tiles the editor's second batch re-runs
/// borderize/wallize/carpetize/tableize on after a stamp.
/// Square: the whole `(2*radius+3)^2` block (the
/// `abs(x)-radius < 2` test passes for every scanned tile),
/// i.e. the footprint dilated by one. Circle: only the ring
/// `|distance-radius| < 1.5` — the disc interior is *not*
/// reprocessed, so interior wall/carpet/table pieces keep
/// their seed shape and interior ground borders are not
/// recomputed, exactly as in the original. Scan order is
/// the original's (y outer, x inner).
pub fn brush_border_cells(center: Position, radius: i32, circle: bool) -> Vec<Position> {
    let radius = radius.max(0);
    let mut cells = Vec::new();
    for dy in -radius - 1..=radius + 1 {
        for dx in -radius - 1..=radius + 1 {
            let inside = if circle {
                (((dx * dx + dy * dy) as f64).sqrt() - f64::from(radius)).abs() < 1.5
            } else {
                (dx.abs() - radius < 2) && (dy.abs() - radius < 2)
            };
            if inside {
                cells.push(center.offset(dx, dy, 0));
            }
        }
    }
    cells
}

/// The `tilestoborder` list of a wall-brush click
/// (`OnMouseActionClick` wall branch): the square
/// `center ± radius` perimeter is drawn, and the border list
/// is the frame of the rectangle expanded by one tile —
/// `x <= min+1 || x >= max-1 || y <= min+1 || y >= max-1` —
/// so at radius 0/1 it is the whole expanded block and from
/// radius 2 on the deep interior is excluded.
pub fn wall_border_cells(center: Position, radius: i32) -> Vec<Position> {
    let radius = radius.max(0);
    dragging_draw_border_positions(
        center.offset(-radius, -radius, 0),
        center.offset(radius, radius, 0),
        DragDrawShape::WallPerimeter,
    )
}

/// The `tilestoborder` list of a `dragging_draw` release, in
/// the original's scan order. Wall: the two-tile frame of the
/// expanded rectangle (as [`wall_border_cells`]). Square:
/// the one-tile frame of the expanded rectangle (the
/// rectangle interior is not reprocessed). Circle: the ring
/// `|distance-radii| < 1.5` around the same centre/radii as
/// [`dragging_draw_positions`], in `float` arithmetic as in
/// the original.
pub fn dragging_draw_border_positions(
    start: Position,
    end: Position,
    shape: DragDrawShape,
) -> Vec<Position> {
    let (min_x, max_x) = (start.x.min(end.x), start.x.max(end.x));
    let (min_y, max_y) = (start.y.min(end.y), start.y.max(end.y));
    match shape {
        DragDrawShape::WallPerimeter => {
            let mut cells = Vec::new();
            for y in min_y - 1..=max_y + 1 {
                for x in min_x - 1..=max_x + 1 {
                    if x <= min_x + 1 || x >= max_x - 1 || y <= min_y + 1 || y >= max_y - 1 {
                        cells.push(Position::new(x, y, start.z));
                    }
                }
            }
            cells
        }
        DragDrawShape::Square => {
            let mut cells = Vec::new();
            for x in min_x - 1..=max_x + 1 {
                for y in min_y - 1..=max_y + 1 {
                    if x <= min_x || x >= max_x || y <= min_y || y >= max_y {
                        cells.push(Position::new(x, y, start.z));
                    }
                }
            }
            cells
        }
        DragDrawShape::Circle => {
            let width = (max_x - min_x).max(max_y - min_y);
            let start_x = if end.x < start.x {
                start.x - width
            } else {
                start.x
            };
            let start_y = if end.y < start.y {
                start.y - width
            } else {
                start.y
            };
            let center_x = start_x + width / 2;
            let center_y = start_y + width / 2;
            let radii = width as f32 / 2.0 + 0.005;
            let mut cells = Vec::new();
            for y in start_y - 1..=start_y + width + 1 {
                for x in start_x - 1..=start_x + width + 1 {
                    let dx = (center_x - x) as f32;
                    let dy = (center_y - y) as f32;
                    let distance = (dx * dx + dy * dy).sqrt();
                    if (distance - radii).abs() < 1.5 {
                        cells.push(Position::new(x, y, start.z));
                    }
                }
            }
            cells
        }
    }
}

/// Spawn `dragging_draw` release: centre tile and radius from
/// the drag rectangle, capped at `MAX_SPAWN_*_RADIUS`
/// (integer divisions as in the original).
pub fn spawn_drag_centre_radius(
    start: Position,
    end: Position,
    max_radius: i32,
) -> (Position, i32) {
    let (min_x, max_x) = (start.x.min(end.x), start.x.max(end.x));
    let (min_y, max_y) = (start.y.min(end.y), start.y.max(end.y));
    let centre = Position::new(
        min_x + (max_x - min_x) / 2,
        min_y + (max_y - min_y) / 2,
        start.z,
    );
    let radius = max_radius.min(((max_x - min_x) / 2 + (max_y - min_y) / 2) / 2);
    (centre, radius)
}

/// Waypoint pin outline in 32px tile coordinates
/// (`DrawBrushIndicator`: the pin body over a black circle of
/// radius 16 at alpha 0x50, body at alpha 0xB4 with a black
/// outline; green where a tile exists, red where not —
/// `getColor`).
pub const WAYPOINT_PIN: [(f32, f32); 8] = [
    (1.0, -4.0),
    (31.0, -4.0),
    (31.0, 11.0),
    (21.0, 11.0),
    (16.0, 16.0),
    (11.0, 11.0),
    (1.0, 11.0),
    (1.0, -4.0),
];

/// Inputs to the secondary-map (paste/doodad preview) ground
/// tint (`DrawSecondaryMap`), which starts from grey 160 and
/// differs from `DrawTile`'s tint in several factors.
#[derive(Debug, Clone, Copy, Default)]
pub struct SecondaryTintInputs {
    pub blocking: bool,
    pub house_id: Option<u32>,
    pub current_house_id: u32,
    pub protection_zone: bool,
    pub pvp_zone: bool,
    pub zone_active: bool,
    pub no_logout: bool,
    pub no_pvp: bool,
}

/// The `(r, g, b)` multiplier for a secondary-map tile. The
/// PVP branch keeps the original's bug: `b` derives from the
/// already-reduced `r`, not from `b`.
pub fn secondary_tint(options: &ViewOptions, inputs: &SecondaryTintInputs) -> (u8, u8, u8) {
    let (mut r, mut g, mut b) = (160u16, 160u16, 160u16);
    if options.show_blocking && inputs.blocking {
        g = g / 3 * 2;
        b = b / 3 * 2;
    }
    if options.show_houses && inputs.house_id.is_some() {
        r /= 2;
        if inputs.house_id != Some(inputs.current_house_id) {
            g /= 2;
        }
    } else if options.show_special_tiles && inputs.protection_zone {
        r /= 2;
        b /= 2;
    }
    if options.show_special_tiles && inputs.pvp_zone {
        r = r / 3 * 2;
        b = r / 3 * 2;
    }
    if options.show_special_tiles && inputs.zone_active {
        r = r / 3 * 2;
        b = b / 3 * 2;
    }
    if options.show_special_tiles && inputs.no_logout {
        b /= 2;
    }
    if options.show_special_tiles && inputs.no_pvp {
        g /= 2;
    }
    (r as u8, g as u8, b as u8)
}

/// Colour an ephemeral (secondary-map) item blits with
/// (`DrawTileContents` ephemeral branch): the call passes
/// `160` as red and shifts the tint channels into
/// green/blue, with the tint's blue (255) as alpha — kept
/// verbatim, bug included. Border/dimmed items pass the tile
/// tint, the rest the ephemeral default (160, 160, 160).
pub fn ephemeral_item_color(tint: (u8, u8, u8)) -> [u8; 4] {
    [160, tint.0, tint.1, 255]
}

/// Draw layer of a tile item (`TileItemLayers::collect`):
/// 0 border, 1 bottom, 2 common, 3 top. Anything not
/// `alwaysOnBottom` is common; on the bottom, order 1 is
/// border, 3 is top, and every other order (including the
/// 0 left by a present-but-false clip/bottom/top flag) is
/// bottom.
pub fn tile_item_layer(always_on_bottom: bool, always_on_top_order: i32) -> usize {
    if !always_on_bottom {
        2
    } else {
        match always_on_top_order {
            1 => 0,
            3 => 3,
            _ => 1,
        }
    }
}

/// What `BlitItem` does with one item before sprite lookup.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlitDecision {
    Draw,
    Skip,
    /// Flat square instead of a sprite (unknown type, stairs,
    /// nothing-special), RGBA.
    Square([u8; 4]),
}

/// `MapDrawer::BlitItem` pre-checks, both overloads. The
/// position overload (dragging shadow onto an empty tile)
/// skips unknown types instead of drawing the red square,
/// and its pickupable gate is inverted (`show_items` hides
/// them there) — both kept as in the original. `known` is
/// whether the item database has the id (`type.id == 0`).
#[allow(clippy::too_many_arguments)]
pub fn blit_decision(
    id: u16,
    known: bool,
    is_metaitem: bool,
    pickupable: bool,
    ephemeral: bool,
    ingame: bool,
    show_items: bool,
    position_overload: bool,
    tint: (u8, u8, u8),
    alpha: u8,
) -> BlitDecision {
    if !known {
        return if position_overload {
            BlitDecision::Skip
        } else {
            BlitDecision::Square([255, 0, 0, 255])
        };
    }
    if !ingame {
        // ITEM_STAIRS / ITEM_NOTHING_SPECIAL (+ 2187) hacks.
        if id == 469 {
            return BlitDecision::Square([tint.0, tint.1, 0, alpha / 3 * 2]);
        }
        if id == 470 || id == 2187 {
            return BlitDecision::Square([tint.0, 0, 0, alpha / 3 * 2]);
        }
    }
    if is_metaitem {
        return BlitDecision::Skip;
    }
    if !ephemeral && pickupable && (show_items == position_overload) {
        return BlitDecision::Skip;
    }
    BlitDecision::Draw
}

/// Selected entities draw at half tint (`BlitItem` /
/// `BlitCreature`), except ingame and for ephemeral blits.
pub fn selected_tint(
    tint: (u8, u8, u8),
    selected: bool,
    ingame: bool,
    ephemeral: bool,
) -> (u8, u8, u8) {
    if selected && !ingame && !ephemeral {
        (tint.0 / 2, tint.1 / 2, tint.2 / 2)
    } else {
        tint
    }
}

/// Whether pickupable/moveable/avoidable item indicators
/// draw at this zoom (`DrawTileIndicators`: divisor zoom
/// `< 10`, i.e. more than 3.2 px per tile; the avoidable
/// ground indicator and the house-exit/spawn indicators
/// have no zoom gate).
pub fn item_indicators_visible(zoom_px_per_tile: f32) -> bool {
    zoom_px_per_tile > 3.2
}

/// One tooltip entry (`TooltipEntry`): label + value, the
/// value truncated at 1024 bytes with an ellipsis
/// (`MapTooltip::addEntry`).
pub fn tooltip_entry(label: &str, value: &str) -> (String, String) {
    let value = if value.len() > 1024 {
        let mut end = 1024;
        while !value.is_char_boundary(end) {
            end -= 1;
        }
        format!("{}...", &value[..end])
    } else {
        value.to_owned()
    };
    (label.to_owned(), value)
}

/// Tooltip entries for one item (`WriteTooltip`): nothing
/// for ids below 100 or items without action/unique id or
/// text.
pub fn item_tooltip_entries(
    id: u16,
    action_id: Option<u16>,
    unique_id: Option<u16>,
    text: Option<&str>,
) -> Vec<(String, String)> {
    if id < 100 {
        return Vec::new();
    }
    let action = action_id.filter(|action| *action > 0);
    let unique = unique_id.filter(|unique| *unique > 0);
    let text = text.filter(|text| !text.is_empty());
    if action.is_none() && unique.is_none() && text.is_none() {
        return Vec::new();
    }
    let mut entries = vec![tooltip_entry("id: ", &id.to_string())];
    if let Some(action) = action {
        entries.push(tooltip_entry("aid: ", &action.to_string()));
    }
    if let Some(unique) = unique {
        entries.push(tooltip_entry("uid: ", &unique.to_string()));
    }
    if let Some(text) = text {
        entries.push(tooltip_entry("text: ", text));
    }
    entries
}

/// Lines a tooltip occupies (`MeasureTooltipText`): each
/// entry's value splits on newlines, an empty value still
/// takes one line, and a trailing newline adds a line.
pub fn tooltip_line_count(entries: &[(String, String)]) -> usize {
    entries
        .iter()
        .map(|(_, value)| {
            if value.is_empty() {
                1
            } else {
                value.matches('\n').count() + 1
            }
        })
        .sum()
}

/// Global tooltip fade step (`DrawTooltips`): 0.02 per frame
/// towards 1 while tooltips show, towards 0 otherwise. (In
/// the original the fade-out is mostly dead — `DrawMap`
/// clears the tooltip list before `DrawTooltips` runs — but
/// the fade-in is visible.)
pub fn tooltip_fade_step(fade: f32, enabled: bool) -> f32 {
    if enabled {
        (fade + 0.02).min(1.0)
    } else {
        (fade - 0.02).max(0.0)
    }
}

/// Tooltip scale (`DrawTooltips`): `clamp(1 / zoom, 0.55, 1)`
/// in divisor zoom, i.e. the px-per-tile ratio clamped.
pub fn tooltip_scale(zoom_px_per_tile: f32) -> f32 {
    (zoom_px_per_tile / 32.0).clamp(0.55, 1.0)
}

/// Label/value text colours for a tooltip background
/// (`RenderTooltipText` luminance split at 128).
pub fn tooltip_text_colors(background: (u8, u8, u8)) -> (u8, u8) {
    let luminance = 0.299 * f32::from(background.0)
        + 0.587 * f32::from(background.1)
        + 0.114 * f32::from(background.2);
    if luminance > 128.0 {
        (100, 0)
    } else {
        (180, 255)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toggle_table_covers_all_show_actions() {
        assert_eq!(VIEW_TOGGLES.len(), 26);
        let mut actions: Vec<&str> = VIEW_TOGGLES.iter().map(|toggle| toggle.action).collect();
        actions.sort_unstable();
        actions.dedup();
        assert_eq!(actions.len(), 26);
        // Every action is a registered check action in rme-data.
        for toggle in VIEW_TOGGLES {
            assert_eq!(
                rme_data::menu_action_kind(toggle.action),
                Some(rme_data::MenuItemKind::Check),
                "{}",
                toggle.action
            );
        }
    }

    #[test]
    fn defaults_match_original_settings() {
        let settings = Settings::new();
        let checked = |action: &str| view_checked(&settings, view_toggle(action).unwrap());
        // Default 1 in Settings::IO.
        for action in [
            "SHOW_SHADE",
            "SHOW_ALL_FLOORS",
            "SHOW_LIGHTS",
            "SHOW_LIGHT_STRENGTH",
            "SHOW_MONSTERS",
            "SHOW_SPAWNS_MONSTER",
            "SHOW_NPCS",
            "SHOW_SPAWNS_NPC",
            "SHOW_SPECIAL",
            "SHOW_HOUSES",
            "SHOW_TOOLTIPS",
        ] {
            assert!(checked(action), "{action} should start checked");
        }
        // Default 0, plus the never-persisted pair.
        for action in [
            "SHOW_INGAME_BOX",
            "SHOW_GRID",
            "SHOW_AS_MINIMAP",
            "SHOW_ONLY_COLORS",
            "SHOW_ONLY_MODIFIED",
            "SHOW_PATHING",
            "SHOW_PREVIEW",
            "SHOW_WALL_HOOKS",
            "SHOW_PICKUPABLES",
            "SHOW_MOVEABLES",
            "SHOW_AVOIDABLES",
            "GHOST_ITEMS",
            "GHOST_HIGHER_FLOORS",
            "HIGHLIGHT_ITEMS",
        ] {
            assert!(!checked(action), "{action} should start unchecked");
        }
        // SHOW_EXTRA defaults to 1, so the ingame check starts off.
        assert!(!checked("SHOW_EXTRA"));
        let options = ViewOptions::from_settings(&settings);
        assert!(!options.ingame);
        assert!(options.show_all_floors && options.show_shade);
        assert!(!options.only_colors());
        assert!(options.tooltips());
    }

    #[test]
    fn mapping_renames_and_inversion_roundtrip() {
        let mut settings = Settings::new();
        // Renames land on the original setting names.
        assert_eq!(
            toggle_view_action(&mut settings, "SHOW_SPECIAL"),
            Some(false)
        );
        assert!(!settings.get_boolean(ConfigKey::ShowSpecialTiles));
        assert_eq!(
            toggle_view_action(&mut settings, "SHOW_ONLY_COLORS"),
            Some(true)
        );
        assert!(settings.get_boolean(ConfigKey::ShowOnlyTileflags));
        assert_eq!(
            toggle_view_action(&mut settings, "SHOW_ONLY_MODIFIED"),
            Some(true)
        );
        assert!(settings.get_boolean(ConfigKey::ShowOnlyModifiedTiles));
        assert_eq!(
            toggle_view_action(&mut settings, "SHOW_PATHING"),
            Some(true)
        );
        assert!(settings.get_boolean(ConfigKey::ShowBlocking));
        // Inversion: checking SHOW_EXTRA clears the setting and
        // turns ingame rendering on.
        assert_eq!(toggle_view_action(&mut settings, "SHOW_EXTRA"), Some(true));
        assert!(!settings.get_boolean(ConfigKey::ShowExtra));
        assert!(ViewOptions::from_settings(&settings).ingame);
        assert_eq!(toggle_view_action(&mut settings, "SHOW_EXTRA"), Some(false));
        assert!(settings.get_boolean(ConfigKey::ShowExtra));
        // Unknown actions are not view toggles.
        assert_eq!(toggle_view_action(&mut settings, "AUTOMAGIC"), None);
    }

    #[test]
    fn unpersisted_toggles_stay_in_memory_only() {
        let mut settings = Settings::new();
        assert_eq!(
            toggle_view_action(&mut settings, "SHOW_AS_MINIMAP"),
            Some(true)
        );
        assert_eq!(
            toggle_view_action(&mut settings, "SHOW_AVOIDABLES"),
            Some(true)
        );
        assert!(ViewOptions::from_settings(&settings).show_as_minimap);
        assert!(ViewOptions::from_settings(&settings).show_avoidables);
        // Like the original Settings::IO, rme.cfg never gains them,
        // so a reload starts unchecked again.
        let text = settings.to_config_string();
        assert!(!text.contains("SHOW_AS_MINIMAP"), "{text}");
        assert!(!text.contains("SHOW_AVOIDABLES"), "{text}");
        let reloaded = Settings::from_config_str(&text);
        assert!(!view_checked(
            &reloaded,
            view_toggle("SHOW_AS_MINIMAP").unwrap()
        ));
        // Persisted toggles do survive the roundtrip.
        toggle_view_action(&mut settings, "SHOW_GRID");
        let reloaded = Settings::from_config_str(&settings.to_config_string());
        assert!(view_checked(&reloaded, view_toggle("SHOW_GRID").unwrap()));
    }

    #[test]
    fn all_floors_off_forces_selection_type() {
        let mut settings = Settings::new();
        settings.set_integer(ConfigKey::SelectionType, 2);
        toggle_view_action(&mut settings, "SHOW_ALL_FLOORS");
        assert_eq!(settings.get_integer(ConfigKey::SelectionType), 0);
        // Turning it back on leaves the selection type alone.
        settings.set_integer(ConfigKey::SelectionType, 2);
        toggle_view_action(&mut settings, "SHOW_ALL_FLOORS");
        assert_eq!(settings.get_integer(ConfigKey::SelectionType), 2);
    }

    #[test]
    fn screenshot_options_are_set_ingame() {
        // `DrawingOptions::SetIngame`: creatures shown, spawns
        // and editor extras off; the building preview differs
        // only by creatures off.
        let options = ViewOptions::ingame();
        assert!(options.ingame && options.show_all_floors && options.show_items);
        assert!(options.show_monsters && options.show_npcs);
        assert!(!options.show_spawns_monster && !options.show_spawns_npc);
        assert!(!options.show_houses && !options.show_shade && !options.show_grid);
        assert!(!options.show_preview && !options.show_performance_stats);
        assert!(!options.hide_items_when_zoomed);
        let preview = ViewOptions::building_preview();
        assert!(!preview.show_monsters && !preview.show_npcs);
        assert_eq!(
            ViewOptions {
                show_monsters: true,
                show_npcs: true,
                ..preview
            },
            options
        );
    }

    #[test]
    fn building_preview_options_are_ingame_without_creatures() {
        let options = ViewOptions::building_preview();
        assert!(options.ingame && options.show_all_floors);
        assert!(!options.show_monsters && !options.show_npcs);
        assert!(!options.show_spawns_monster && !options.show_spawns_npc);
        assert!(!options.show_shade && !options.show_houses);
        assert!(!options.show_special_tiles && !options.show_grid);
        assert!(!options.hide_items_when_zoomed);
        assert!(!options.only_colors() && !options.tooltips());
    }

    #[test]
    fn floor_order_and_shade() {
        assert_eq!(floor_draw_order(7, true), vec![7]);
        assert_eq!(floor_draw_order(5, true), vec![7, 6, 5]);
        assert_eq!(floor_draw_order(0, true), vec![7, 6, 5, 4, 3, 2, 1, 0]);
        assert_eq!(floor_draw_order(8, true), vec![10, 9, 8]);
        assert_eq!(floor_draw_order(15, true), vec![15]);
        assert_eq!(floor_draw_order(5, false), vec![5]);
        assert_eq!(floor_offset_tiles(5, 7), 2);
        assert_eq!(floor_offset_tiles(9, 11), 2);
        assert_eq!(floor_offset_tiles(7, 7), 0);

        let mut settings = Settings::new();
        let options = ViewOptions::from_settings(&settings);
        assert!(shade_applies(&options, 5));
        assert!(!shade_applies(&options, 7));
        toggle_view_action(&mut settings, "SHOW_SHADE");
        assert!(!shade_applies(&ViewOptions::from_settings(&settings), 5));
        toggle_view_action(&mut settings, "SHOW_ALL_FLOORS");
        toggle_view_action(&mut settings, "SHOW_SHADE");
        assert!(!shade_applies(&ViewOptions::from_settings(&settings), 5));
    }

    #[test]
    fn tint_matches_draw_tile() {
        let settings = Settings::new();
        let options = ViewOptions::from_settings(&settings);
        // Plain tile: white. PZ with special on: r,b halved.
        assert_eq!(tile_tint(&options, &TintInputs::default()), (255, 255, 255));
        // Preview-dimmed tiles start from (96, 96, 96); the
        // other adjustments operate on the dimmed base.
        let dimmed = TintInputs {
            preview_dimmed: true,
            ..TintInputs::default()
        };
        assert_eq!(tile_tint(&options, &dimmed), (96, 96, 96));
        let pz = TintInputs {
            protection_zone: true,
            ..Default::default()
        };
        assert_eq!(tile_tint(&options, &pz), (127, 255, 127));
        // House (not current): r,g halved; current house: only r.
        let house = TintInputs {
            house_id: Some(3),
            current_house_id: 0,
            ..Default::default()
        };
        assert_eq!(tile_tint(&options, &house), (127, 127, 255));
        let current = TintInputs {
            current_house_id: 3,
            ..house
        };
        assert_eq!(tile_tint(&options, &current), (127, 255, 255));
        // Spawn coverage darkens g,b by 0.7 per covering area.
        let spawn = TintInputs {
            spawn_monster_count: 2,
            ..Default::default()
        };
        assert_eq!(tile_tint(&options, &spawn), (255, 124, 124));
        // Blocking only tints with pathing on: g,b to 2/3.
        let blocking = TintInputs {
            blocking: true,
            ..Default::default()
        };
        assert_eq!(tile_tint(&options, &blocking), (255, 255, 255));
        let mut settings = Settings::new();
        toggle_view_action(&mut settings, "SHOW_PATHING");
        let options = ViewOptions::from_settings(&settings);
        assert_eq!(tile_tint(&options, &blocking), (255, 170, 170));
        // Special off hides the PZ tint, only-colors brings it back.
        toggle_view_action(&mut settings, "SHOW_SPECIAL");
        let options = ViewOptions::from_settings(&settings);
        assert_eq!(tile_tint(&options, &pz), (255, 255, 255));
        toggle_view_action(&mut settings, "SHOW_ONLY_COLORS");
        let options = ViewOptions::from_settings(&settings);
        assert!(options.only_colors());
        assert!(!options.tooltips());
        assert_eq!(tile_tint(&options, &pz), (127, 255, 127));
        // PVP zone: g = r/4, b to 2/3 (after the PZ branch is skipped
        // only when not PZ; here both flags set, PZ applies first).
        let pvp = TintInputs {
            pvp_zone: true,
            ..Default::default()
        };
        assert_eq!(tile_tint(&options, &pvp), (255, 63, 170));
    }

    #[test]
    fn grid_ingame_box_hook_light_and_tooltip_geometry() {
        assert_eq!(
            grid_line_positions(10.0, 32.0, 0.0, 100.0),
            vec![10.0, 42.0, 74.0]
        );
        assert_eq!(
            grid_line_positions(-5.0, 16.0, 0.0, 64.0),
            vec![11.0, 27.0, 43.0, 59.0]
        );
        assert!(grid_line_positions(0.0, 0.0, 0.0, 10.0).is_empty());
        let mut settings = Settings::new();
        assert!(!grid_visible(&ViewOptions::from_settings(&settings), 32.0));
        settings.set_integer(ConfigKey::ShowGrid, 2);
        let options = ViewOptions::from_settings(&settings);
        assert!(options.show_grid);
        assert!(grid_visible(&options, 32.0));
        assert!(!grid_visible(&options, 2.0));

        assert_eq!(
            ingame_box_tiles(),
            IngameBox {
                buffer_min: (-9, -7),
                buffer_size: (19, 15),
                visible_min: (-7, -5),
                visible_size: (15, 11),
            }
        );
        assert!(hook_polygon(false, false).is_none());
        assert_eq!(hook_polygon(true, false).unwrap()[0], (-10.0, 10.0));
        assert_eq!(hook_polygon(false, true).unwrap()[0], (10.0, -10.0));
        assert_eq!(light_strength_square(0), None);
        assert_eq!(light_strength_square(7), Some((25, 7)));
        assert_eq!(light_strength_square(20), Some((16, 16)));

        assert!(item_tooltip_entries(99, Some(1), None, None).is_empty());
        assert!(item_tooltip_entries(100, None, None, None).is_empty());
        assert!(item_tooltip_entries(100, Some(0), Some(0), Some("")).is_empty());
        assert_eq!(
            item_tooltip_entries(4526, Some(7), Some(9), Some("hi")),
            vec![
                ("id: ".to_owned(), "4526".to_owned()),
                ("aid: ".to_owned(), "7".to_owned()),
                ("uid: ".to_owned(), "9".to_owned()),
                ("text: ".to_owned(), "hi".to_owned()),
            ]
        );
    }

    #[test]
    fn ghost_highlight_toggles_map_and_persist() {
        let mut settings = Settings::new();
        assert_eq!(toggle_view_action(&mut settings, "GHOST_ITEMS"), Some(true));
        assert!(settings.get_boolean(ConfigKey::TransparentItems));
        assert_eq!(
            toggle_view_action(&mut settings, "GHOST_HIGHER_FLOORS"),
            Some(true)
        );
        assert!(settings.get_boolean(ConfigKey::TransparentFloors));
        assert_eq!(
            toggle_view_action(&mut settings, "HIGHLIGHT_ITEMS"),
            Some(true)
        );
        assert!(settings.get_boolean(ConfigKey::HighlightItems));
        let options = ViewOptions::from_settings(&settings);
        assert!(options.transparent_items && options.transparent_floors && options.highlight_items);
        // Hide-items-when-zoomed defaults on (preferences).
        assert!(options.hide_items_when_zoomed);
        assert!(items_hidden_when_zoomed(&options, 2.0));
        assert!(!items_hidden_when_zoomed(&options, 3.2));
        // All three persist in rme.cfg under their setting names.
        let text = settings.to_config_string();
        for name in ["TRANSPARENT_ITEMS", "TRANSPARENT_FLOORS", "HIGHLIGHT_ITEMS"] {
            assert!(text.contains(name), "{name} missing from {text}");
        }
        let reloaded = Settings::from_config_str(&text);
        assert!(view_checked(&reloaded, view_toggle("GHOST_ITEMS").unwrap()));
    }

    #[test]
    fn highlight_tint_factors() {
        let mut settings = Settings::new();
        toggle_view_action(&mut settings, "HIGHLIGHT_ITEMS");
        let options = ViewOptions::from_settings(&settings);
        let with_items = |count, border| TintInputs {
            item_count: count,
            last_item_is_border: border,
            ..Default::default()
        };
        // No items / last item border: no highlight.
        assert_eq!(tile_tint(&options, &with_items(0, false)), (255, 255, 255));
        assert_eq!(tile_tint(&options, &with_items(3, true)), (255, 255, 255));
        // r and g scaled, b untouched; factor caps at five items.
        assert_eq!(tile_tint(&options, &with_items(1, false)), (191, 191, 255));
        assert_eq!(tile_tint(&options, &with_items(2, false)), (153, 153, 255));
        assert_eq!(tile_tint(&options, &with_items(5, false)), (84, 84, 255));
        assert_eq!(tile_tint(&options, &with_items(9, false)), (84, 84, 255));
        // As-minimap skips the tint computation entirely.
        toggle_view_action(&mut settings, "SHOW_AS_MINIMAP");
        let options = ViewOptions::from_settings(&settings);
        assert_eq!(tile_tint(&options, &with_items(2, false)), (255, 255, 255));
    }

    #[test]
    fn ghost_alpha_and_higher_floor() {
        // Loose item: halved. Splash: exempt.
        assert_eq!(
            ghost_item_alpha(true, false, false, false, 32, 32, 255),
            127
        );
        assert_eq!(ghost_item_alpha(true, false, true, false, 32, 32, 255), 255);
        // Ground/border with a real (32px) sprite ghost too, as in
        // the original; a hypothetical 1px sprite would be exempt.
        assert_eq!(ghost_item_alpha(true, true, false, false, 32, 32, 96), 48);
        assert_eq!(ghost_item_alpha(true, true, false, false, 1, 1, 96), 96);
        assert_eq!(ghost_item_alpha(true, false, false, true, 1, 1, 96), 96);
        assert_eq!(
            ghost_item_alpha(false, false, false, false, 32, 32, 255),
            255
        );

        let mut settings = Settings::new();
        assert_eq!(
            ghost_higher_floor(&ViewOptions::from_settings(&settings), 6),
            None
        );
        toggle_view_action(&mut settings, "GHOST_HIGHER_FLOORS");
        let options = ViewOptions::from_settings(&settings);
        assert_eq!(ghost_higher_floor(&options, 6), Some(5));
        assert_eq!(ghost_higher_floor(&options, 9), Some(8));
        assert_eq!(ghost_higher_floor(&options, 8), None);
        assert_eq!(ghost_higher_floor(&options, 0), None);
    }

    #[test]
    fn selection_modes_and_boundbox_rects() {
        let mut settings = Settings::new();
        // Compensate defaults on, current floor is the default type.
        assert_eq!(
            selection_mode_checked(&settings, "SELECT_MODE_COMPENSATE"),
            Some(true)
        );
        assert_eq!(
            selection_mode_checked(&settings, "SELECT_MODE_CURRENT"),
            Some(true)
        );
        assert_eq!(
            set_selection_mode(&mut settings, "SELECT_MODE_LOWER"),
            Some(true)
        );
        assert_eq!(settings.get_integer(ConfigKey::SelectionType), 1);
        assert_eq!(
            selection_mode_checked(&settings, "SELECT_MODE_VISIBLE"),
            Some(false)
        );
        assert_eq!(
            set_selection_mode(&mut settings, "SELECT_MODE_COMPENSATE"),
            Some(false)
        );
        assert!(!settings.get_boolean(ConfigKey::CompensatedSelect));
        assert_eq!(set_selection_mode(&mut settings, "AUTOMAGIC"), None);
        // A hand-edited unknown type checks Visible (LoadValues).
        settings.set_integer(ConfigKey::SelectionType, 9);
        assert_eq!(
            selection_mode_checked(&settings, "SELECT_MODE_VISIBLE"),
            Some(true)
        );

        let start = Position::new(102, 103, 5);
        let end = Position::new(100, 101, 5);
        // Current floor: normalised rectangle only.
        assert_eq!(
            boundbox_rects(start, end, 5, 0, true),
            vec![BoundboxRect {
                z: 5,
                min_x: 100,
                min_y: 101,
                max_x: 102,
                max_y: 103
            }]
        );
        // Lower floors, compensated at floor 5: shifted -2 until
        // the ground layer, then stepping south-east per floor.
        let rects = boundbox_rects(start, end, 5, 1, true);
        assert_eq!(rects.len(), 11);
        assert_eq!(
            rects[0],
            BoundboxRect {
                z: 15,
                min_x: 98,
                min_y: 99,
                max_x: 100,
                max_y: 101
            }
        );
        assert_eq!(
            rects[8],
            BoundboxRect {
                z: 7,
                min_x: 98,
                min_y: 99,
                max_x: 100,
                max_y: 101
            }
        );
        assert_eq!(
            rects[9],
            BoundboxRect {
                z: 6,
                min_x: 99,
                min_y: 100,
                max_x: 101,
                max_y: 102
            }
        );
        assert_eq!(
            rects[10],
            BoundboxRect {
                z: 5,
                min_x: 100,
                min_y: 101,
                max_x: 102,
                max_y: 103
            }
        );
        // Visible floors underground: current+2 down, no shift.
        let rects = boundbox_rects(start, end, 9, 2, true);
        assert_eq!(
            rects.iter().map(|rect| rect.z).collect::<Vec<_>>(),
            vec![11, 10, 9]
        );
        assert!(rects.iter().all(|rect| rect.min_x == 100));
        // Visible above ground starts at the ground layer;
        // uncompensated keeps the rectangle on every floor.
        let rects = boundbox_rects(start, end, 5, 2, false);
        assert_eq!(
            rects.iter().map(|rect| rect.z).collect::<Vec<_>>(),
            vec![7, 6, 5]
        );
        assert!(rects.iter().all(|rect| rect.min_x == 100));
        // Unknown type: start/end stay at the (0, 0, 0)
        // initialisers, so the origin tile is the whole box.
        assert_eq!(
            boundbox_rects(start, end, 5, 9, true),
            vec![BoundboxRect {
                z: 0,
                min_x: 0,
                min_y: 0,
                max_x: 0,
                max_y: 0
            }]
        );
    }
    #[test]
    fn map_drawer_brush_tooltip_secondary_and_blit_quirks() {
        let mut settings = Settings::new();
        // Cursor colour defaults (0,166,0,128); alt truncates.
        assert_eq!(
            brush_preview_color(&settings, BrushPreviewColor::Brush),
            [0, 166, 0, 128]
        );
        settings.set_integer(ConfigKey::CursorAltRed, 300);
        settings.set_integer(ConfigKey::CursorAltAlpha, -1);
        let alt = brush_preview_color(&settings, BrushPreviewColor::HouseFlag);
        assert_eq!(alt[0], 44);
        assert_eq!(alt[3], 255);
        assert_eq!(
            brush_preview_color(&settings, BrushPreviewColor::SpawnEraser),
            [166, 0, 0, 128]
        );
        assert_eq!(brush_check_color(&settings, true), [0, 166, 0, 128]);
        assert_eq!(brush_check_color(&settings, false), [166, 0, 0, 128]);
        assert_eq!(
            brush_preview_color(&settings, BrushPreviewColor::Blank),
            [255, 255, 255, 128]
        );

        let center = Position::new(100, 100, 7);
        assert_eq!(brush_preview_cells(center, 0, false), vec![center]);
        assert_eq!(brush_preview_cells(center, 1, false).len(), 9);
        // Circle radius 1: centre + orthogonal neighbours only
        // (diagonals are sqrt(2) > 1.005).
        assert_eq!(brush_preview_cells(center, 1, true).len(), 5);
        assert_eq!(brush_preview_cells(center, 2, true).len(), 13);
        // Wall preview is the perimeter only.
        assert_eq!(wall_preview_cells(center, 0), vec![center]);
        assert_eq!(wall_preview_cells(center, 1).len(), 8);
        assert_eq!(wall_preview_cells(center, 2).len(), 16);

        // `dragging_draw` footprints: square fill, wall
        // perimeter, circle anchored at the press tile, and
        // the spawn centre/radius derivation.
        let a = Position::new(10, 10, 7);
        let b = Position::new(13, 12, 7);
        assert_eq!(
            dragging_draw_positions(a, b, DragDrawShape::Square).len(),
            12
        );
        assert_eq!(
            dragging_draw_positions(b, a, DragDrawShape::WallPerimeter).len(),
            10
        );
        assert_eq!(
            dragging_draw_positions(a, a, DragDrawShape::WallPerimeter),
            vec![a]
        );
        // Circle width 4 from (10,10) to (14,12): centre
        // (12,12), radii 2.005 — the radius-2 disc.
        let circle = dragging_draw_positions(a, Position::new(14, 12, 7), DragDrawShape::Circle);
        assert_eq!(circle.len(), 13);
        assert!(circle.contains(&Position::new(12, 10, 7)));
        assert!(!circle.contains(&a));
        assert_eq!(
            spawn_drag_centre_radius(a, Position::new(18, 14, 7), 30),
            (Position::new(14, 12, 7), 3)
        );
        assert_eq!(
            spawn_drag_centre_radius(a, Position::new(110, 110, 7), 30).1,
            30
        );
        assert_eq!(spawn_drag_centre_radius(a, a, 30), (a, 0));

        // `tilestoborder` lists: square is the dilated block,
        // circle only the |dist-radius| < 1.5 ring (interior
        // excluded, one tile past the disc included).
        assert_eq!(brush_border_cells(center, 0, false).len(), 9);
        assert_eq!(brush_border_cells(center, 1, false).len(), 25);
        assert_eq!(brush_border_cells(center, 0, true).len(), 9);
        let ring = brush_border_cells(center, 4, true);
        assert!(!ring.contains(&center));
        assert!(!ring.contains(&Position::new(102, 100, 7))); // dist 2
        assert!(ring.contains(&Position::new(103, 100, 7))); // dist 3
        assert!(ring.contains(&Position::new(104, 100, 7))); // dist 4
        assert!(ring.contains(&Position::new(105, 100, 7))); // dist 5, not drawn
        assert!(!ring.contains(&Position::new(106, 100, 7))); // dist 6
                                                              // Wall click frame: whole expanded block at radius
                                                              // 0/1, centre excluded from radius 2 on.
        assert_eq!(wall_border_cells(center, 0).len(), 9);
        assert_eq!(wall_border_cells(center, 1).len(), 25);
        let frame = wall_border_cells(center, 2);
        assert_eq!(frame.len(), 48);
        assert!(!frame.contains(&center));
        // `dragging_draw` border lists: square one-tile frame
        // of the expanded rectangle, wall two-tile frame,
        // circle ring around the anchored centre.
        let square_border = dragging_draw_border_positions(a, b, DragDrawShape::Square);
        assert_eq!(square_border.len(), 28); // 6x5 expanded, 2 interior
        assert!(!square_border.contains(&Position::new(11, 11, 7)));
        assert!(square_border.contains(&Position::new(9, 9, 7)));
        let wall_border = dragging_draw_border_positions(a, b, DragDrawShape::WallPerimeter);
        assert_eq!(wall_border.len(), 6 * 5);
        let circle_border =
            dragging_draw_border_positions(a, Position::new(14, 12, 7), DragDrawShape::Circle);
        assert!(circle_border.contains(&Position::new(12, 10, 7)));
        assert!(circle_border.contains(&Position::new(12, 9, 7))); // dist 3 vs radii 2.005
        assert!(!circle_border.contains(&Position::new(12, 12, 7)));

        // Secondary tint: grey 160 base, PVP bug (b from new r).
        let options = ViewOptions::from_settings(&Settings::new());
        assert_eq!(
            secondary_tint(&options, &SecondaryTintInputs::default()),
            (160, 160, 160)
        );
        let pvp = SecondaryTintInputs {
            pvp_zone: true,
            ..Default::default()
        };
        // r = 160/3*2 = 106, b = 106/3*2 = 70 (not 106).
        assert_eq!(secondary_tint(&options, &pvp), (106, 160, 70));
        let house = SecondaryTintInputs {
            house_id: Some(3),
            ..Default::default()
        };
        assert_eq!(secondary_tint(&options, &house), (80, 80, 160));
        // Ephemeral channel shift.
        assert_eq!(ephemeral_item_color((80, 80, 160)), [160, 80, 80, 255]);

        // Layers: present-but-false flag (order 0, on bottom)
        // is bottom, not common.
        assert_eq!(tile_item_layer(false, 1), 2);
        assert_eq!(tile_item_layer(true, 1), 0);
        assert_eq!(tile_item_layer(true, 3), 3);
        assert_eq!(tile_item_layer(true, 2), 1);
        assert_eq!(tile_item_layer(true, 0), 1);
        assert_eq!(tile_item_layer(true, 7), 1);

        // Blit pre-checks.
        let draw = |id, known, meta, pickup, eph, ingame, show, pos| {
            blit_decision(
                id,
                known,
                meta,
                pickup,
                eph,
                ingame,
                show,
                pos,
                (200, 100, 50),
                96,
            )
        };
        assert_eq!(
            draw(999, false, false, false, false, false, true, false),
            BlitDecision::Square([255, 0, 0, 255])
        );
        assert_eq!(
            draw(999, false, false, false, false, false, true, true),
            BlitDecision::Skip
        );
        assert_eq!(
            draw(469, true, false, false, false, false, true, false),
            BlitDecision::Square([200, 100, 0, 64])
        );
        assert_eq!(
            draw(2187, true, false, false, false, false, true, false),
            BlitDecision::Square([200, 0, 0, 64])
        );
        // Ingame disables the hacks; metaitems never draw.
        assert_eq!(
            draw(469, true, false, false, false, true, true, false),
            BlitDecision::Draw
        );
        assert_eq!(
            draw(100, true, true, false, false, false, true, false),
            BlitDecision::Skip
        );
        // Pickupable gate, and its inversion in the position
        // overload; ephemeral bypasses both.
        assert_eq!(
            draw(100, true, false, true, false, false, false, false),
            BlitDecision::Skip
        );
        assert_eq!(
            draw(100, true, false, true, false, false, true, false),
            BlitDecision::Draw
        );
        assert_eq!(
            draw(100, true, false, true, false, false, true, true),
            BlitDecision::Skip
        );
        assert_eq!(
            draw(100, true, false, true, true, false, false, false),
            BlitDecision::Draw
        );
        assert_eq!(
            selected_tint((200, 100, 50), true, false, false),
            (100, 50, 25)
        );
        assert_eq!(
            selected_tint((200, 100, 50), true, true, false),
            (200, 100, 50)
        );
        assert_eq!(
            selected_tint((200, 100, 50), true, false, true),
            (200, 100, 50)
        );

        // Indicator gates: avoidables alone do not enable tile
        // indicators; only-colors disables them.
        let mut settings = Settings::new();
        for key in [
            ConfigKey::ShowHouses,
            ConfigKey::ShowSpawnsMonster,
            ConfigKey::ShowSpawnsNpc,
        ] {
            settings.set_boolean(key, false);
        }
        settings.set_boolean(ConfigKey::ShowAvoidables, true);
        let options = ViewOptions::from_settings(&settings);
        assert!(!options.tile_indicators());
        settings.set_boolean(ConfigKey::ShowPickupables, true);
        let options = ViewOptions::from_settings(&settings);
        assert!(options.tile_indicators());
        settings.set_boolean(ConfigKey::ShowOnlyTileflags, true);
        assert!(!ViewOptions::from_settings(&settings).tile_indicators());
        assert!(!item_indicators_visible(3.2));
        assert!(item_indicators_visible(3.21));

        // Tooltips: truncation, line counting, fade, scale,
        // luminance colours.
        let long = "x".repeat(2000);
        let entry = tooltip_entry("text: ", &long);
        assert_eq!(entry.1.len(), 1027);
        assert!(entry.1.ends_with("..."));
        assert_eq!(tooltip_line_count(&[("a".into(), "".into())]), 1);
        assert_eq!(tooltip_line_count(&[("a".into(), "x\ny\n".into())]), 3);
        assert_eq!(tooltip_fade_step(0.0, true), 0.02);
        assert_eq!(tooltip_fade_step(0.99, true), 1.0);
        assert_eq!(tooltip_fade_step(0.01, false), 0.0);
        assert_eq!(tooltip_scale(32.0), 1.0);
        assert_eq!(tooltip_scale(16.0), 0.55);
        assert_eq!(tooltip_scale(64.0), 1.0);
        assert_eq!(tooltip_text_colors((255, 255, 255)), (100, 0));
        assert_eq!(tooltip_text_colors((0, 255, 0)), (100, 0));
        assert_eq!(tooltip_text_colors((0, 0, 255)), (180, 255));
        // show_items defaults on, building preview forces it.
        assert!(ViewOptions::from_settings(&Settings::new()).show_items);
        assert!(ViewOptions::building_preview().show_items);
    }
}
