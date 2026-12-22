//! Headless editing: selection, actions with undo/redo, clipboard and the
//! basic brushes. GUI code drives these operations; nothing here depends on
//! a windowing toolkit, mirroring the split the C++ editor lacks.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use rme_core::{
    ConfigKey, House, Item, Map, Position, Settings, SpawnArea, Tile, TileFlags, Waypoint,
};

pub mod about_games;
pub mod application;
pub mod art_provider;
pub mod bitmap;
mod border_table;
pub mod building;
pub mod carpet_table;
pub mod cleanup;
pub mod common;
pub mod container_properties;
pub mod controls;
pub mod convert;
pub mod copybuffer;
pub mod doodad;
pub mod editor_save;
pub mod gl_renderer;
pub mod ground;
pub mod house_zone_spawn;
pub mod import_map;
pub mod jump;
pub mod lua_scripts_window;
pub mod map_menu;
pub mod map_popup;
pub mod map_window;
pub mod minimap_window;
pub mod old_properties;
pub mod palette_common;
pub mod palette_monster;
pub mod palette_npc;
pub mod png_files;
pub mod preferences;
pub mod properties;
pub mod raw;
pub mod search;
mod shape_tables;
pub mod status_bar;
pub mod wall;
pub mod welcome_dialog;
pub mod window;

pub use about_games::{
    game_tick_due, snake_color, GameEvent, GameKey, SnakeDir, SnakeGame, TetrisColor, TetrisGame,
    SNAKE_MAP_HEIGHT, SNAKE_MAP_WIDTH, TETRIS_MAP_HEIGHT, TETRIS_MAP_WIDTH,
};
pub use art_provider::{
    art_id, decode_xpm, selection_marker_bitmap, ArtBitmap, ArtClient, ArtProvider, EditorSprite,
    EDITOR_SPRITE_LAST, GL_BGRA, GL_CLAMP_TO_EDGE,
};
pub use bitmap::{
    auto_suggest_brushes, convert_bitmap, decode_image, detect_colors, find_matching_color,
    ground_brush_colors, recalculate_pixel_counts, BitmapConvertSettings, BitmapPreset,
    ColorMapping, ConvertOutcome, DetectedColor, MatchMode, RgbaImage, MAX_DETECTED_COLORS,
    SCALE_FACTORS,
};
pub use building::{
    opening_name, BuildingFloor, BuildingScan, BuildingScope, BuildingWall, BuildingWalls,
    OpeningAction, OpeningGroup, WallChange, WallReplacementPlan, WallReplacementRequest,
    WallStyle,
};
pub use carpet_table::{CarpetBrushes, TableBrushes};
pub use cleanup::{
    clean_invalid_items, clear_invalid_house_tiles, corpse_item_ids, count_monsters_on_selection,
    edit_monster_spawn_time, remove_corpses, remove_duplicated_items, remove_empty_monster_spawns,
    remove_empty_npc_spawns, remove_items_by_id, remove_monsters_on_selection,
    remove_unreachable_tiles, ClearInvalidHouses,
};
pub use common::MtRand;
pub use container_properties::{
    container_add_insert_index, container_edit_dialog_position, container_edit_window,
    container_popup_entries, container_slot_click, container_slot_layout, container_slot_rows,
    container_slot_sprite_id, ContainerEditWindow, ContainerPopupAction, ContainerPopupEntry,
    ContainerSlotLayout, ContainerWindowKind, ADD_CONTAINER_ITEM_ONLY_PICKUPABLES,
    ADD_CONTAINER_ITEM_TITLE, CONTAINER_EDIT_DIALOG_OFFSET, REMOVE_CONTAINER_ITEM_TEXT,
    REMOVE_CONTAINER_ITEM_TITLE,
};
pub use controls::{
    dat_debug_key, dat_debug_rows, parse_clipboard_position, text_filter_digits, DatDebugKey,
    DatDebugRow, DcButton, DcButtonKind, DcRenderSize, NumberTextCtrl, PositionCtrl,
    ReplaceItemsButton, DAT_DEBUG_LABEL_X, DAT_DEBUG_LABEL_Y, DAT_DEBUG_LIST_MIN_HEIGHT,
    DAT_DEBUG_LIST_MIN_WIDTH, DAT_DEBUG_ROW_HEIGHT, DC_DARK_HIGHLIGHT, DC_HIGHLIGHT,
    DC_LIGHT_SHADOW, DC_SHADOW, EDITOR_SPRITE_SELECTION_MARKER, POSITION_CTRL_FIELD_HEIGHT,
    POSITION_CTRL_FIELD_NAMES, POSITION_CTRL_FIELD_WIDTHS, POSITION_CTRL_PADDING,
    POSITION_CTRL_PROPORTIONS,
};
pub use convert::{convert_map, convert_map_with_progress, ConvertStats};
pub use copybuffer::{
    delete_selection, move_selection, rotate_selected_items, CopyBuffer, CopyOutcome, MoveOptions,
    MoveReborder, Reborder,
};
pub use doodad::{BrushShape, DoodadBrushes, DoodadPaintOptions};
pub use editor_save::{
    backup_date_string, begin_save, civil_from_unix, delete_old_backups, finish_save,
    unnamed_aux_names, ExternalNames, SaveBackups, SaveSession,
};
pub use ground::{BorderItemInfo, GroundBrushes, PaintMode};
pub use house_zone_spawn::{
    add_house, add_waypoint, add_zone, clean_deleted_zones, edit_house, export_zones_xml,
    house_description, house_goto_position, house_name_duplicate_count, house_palette_town_choices,
    houses_for_town, import_zones_xml, paint_flag, paint_house, paint_house_exit, paint_monster,
    paint_npc, paint_spawn_monster, paint_spawn_npc, paint_waypoint, paint_zone, remove_house,
    remove_waypoint, remove_zone, rename_waypoint, rename_zone, undraw_flag, undraw_house,
    undraw_monster, undraw_npc, undraw_spawn_monster, undraw_spawn_npc, undraw_zone,
    waypoint_can_draw, zone_position, HouseEdit, HouseExitBrush, HousePaintOptions, HousePalette,
    HousePaletteBrush, HousePaletteSelectBrush, MonsterBrush, MonsterPaintOptions, NpcBrush,
    NpcPaintOptions, SpawnMonsterBrush, SpawnMonsterOptions, SpawnNpcBrush, WaypointBrush,
    WaypointLabelEdit, WaypointPalette, ZoneLabelEdit, ZonePalette,
};
pub use import_map::{
    house_import_type_for_choice, import_map, import_needs_resize, spawn_import_type_for_choice,
    ImportMapOptions, ImportMapOutcome, ImportType, HOUSE_IMPORT_CHOICES, SPAWN_IMPORT_CHOICES,
};
pub use jump::{
    builtin_jump_brushes, jump_brush_ok_result, jump_list_move, jump_list_page_amount,
    search_jump_brushes, FindItemDialogState, FindItemFocus, FindItemOkOutcome, JumpBrushEntry,
    JumpBrushKind, JumpBrushResults, JumpBrushTarget, JumpDoorBrush, JumpItemMode, JumpItemSearch,
    JumpSpecialBrush,
};
pub use lua_scripts_window::{
    reload_log_lines, LuaScriptsWindowState, ScriptColumn, ScriptRow, ScriptRunDecision,
    CONSOLE_BACKGROUND, CONSOLE_ERROR_TEXT, CONSOLE_FONT_SIZE, CONSOLE_INITIAL_HEIGHT,
    CONSOLE_TEXT, DISABLED_ROW_TEXT, LIST_INITIAL_HEIGHT, PANE_BEST_SIZE, PANE_CAPTION,
    PANE_MIN_SIZE, SCRIPT_BUTTONS, SCRIPT_COLUMNS,
};
pub use map_menu::{
    map_description, map_statistics, MapProperties, MapStatistics, TownsDraft, MAP_MAX_DIMENSION,
    MAP_MIN_DIMENSION, OTBM_VERSION_LABELS,
};
pub use map_popup::{
    map_popup_entries, MapPopupAction, MapPopupEntry, MapPopupFacts, MapPopupSelectedItem,
    MapPopupTile,
};
pub use map_window::{
    arrow_scroll_start, camera_click_scroll_delta, camera_zoom_normal_scroll_delta,
    center_from_view_start_int, center_on_position, center_tiles_from_view_start, clamp_center,
    clamp_view_start, fit_center, pan_scroll_delta, screen_center_tile,
    screen_center_tile_from_start, scroll_event_delta, scroll_relative_center, set_zoom,
    thumb_position_max, view_size, view_start_int, view_start_px, visible_span_px,
    zoom_px_per_tile, zoom_scroll_delta, MapWindowState, ScrollOrientation, ScrollbarState,
    SetCenterOutcome, SetZoomOutcome, SCROLL_LINE_PX, SCROLL_PAGE_PX,
};
pub use minimap_window::{minimap_click_centre, minimap_view_box_visible, MinimapUpdateTimer};
pub use old_properties::{
    apply_old_creature_properties, apply_old_item_properties, apply_old_spawn_properties,
    direction_name, old_creature_draft, old_depot_choices, old_item_draft,
    old_properties_selected_target, old_properties_target, old_spawn_draft, OldApplyOptions,
    OldApplyOutcome, OldCreatureDraft, OldItemDraft, OldItemKind, OldSpawnDraft, MAX_ACTION_ID,
    MAX_UNIQUE_ID, MIN_ACTION_ID, MIN_UNIQUE_ID,
};
pub use palette_common::{
    brush_icon_box_key_action, brush_list_box_key_action, brush_list_box_key_selection,
    brush_list_row_look_type, brush_shape_sprite, brush_size_editor_sprite, brush_size_pressed,
    brush_size_sprite, creature_settings_on_select, icon_grid_columns, icon_grid_hit_test,
    icon_grid_rows, monster_list_key_action, palette_close_action, palette_icon_px,
    palette_invalidate_contents_effects, palette_key_forwards, palette_list_type,
    palette_on_update_effects, palette_reload_settings_effects, palette_select_brush_page,
    spawn_size_spin, thickness_modifier, BrushBoxState, BrushButtonSpec, BrushListKey,
    BrushListKeyAction, BrushListPageState, BrushListType, BrushPanelListState, BrushSizeButton,
    BrushThicknessPanelState, BrushToolPanelState, CreaturePaletteBrush, CreatureSpinSpec,
    CreatureSpinValues, MonsterListKey, MonsterListKeyAction, MonsterSearchState,
    PaletteBrushSizes, PaletteCloseAction, PalettePageContent, PalettePanelState,
    PaletteTilesetStates, PaletteToolPanels, PaletteType, PaletteWindowEffect, PaletteWindowState,
    TilesetSwitchMemory, ToolBrush, BRUSH_SHAPE_TOOLTIPS, BRUSH_SIZE_BUTTONS,
    MONSTER_SPAWN_TIME_SPIN, MONSTER_WEIGHT_SPIN, NPC_SPAWN_TIME_SPIN, PALETTE_CHOICEBOOK_MIN_SIZE,
    PALETTE_PAGES, PALETTE_REFRESH_DELAY_MS, PALETTE_WINDOW_MIN_SIZE, PALETTE_WINDOW_SIZE,
    SPAWN_DENSITY_SPIN, THICKNESS_LOOKUP,
};
pub use palette_monster::{
    monster_button_columns, monster_checkbox_hit, monster_field_columns, monster_highlight_left,
    monster_list_best_size, monster_row_height, monster_row_sprite, ticked_box_title,
    MonsterPalettePanel, MonsterRowSprite, MonsterSelectTarget, MonsterSelectedBrush,
    MonsterTilesetEntry, MonsterTilesetSource, TickedUpdate, DEFAULT_WEIGHT_LABEL,
    DEFAULT_WEIGHT_TOOLTIP, LIST_BEST_WIDTH_DIP, MONSTERS_BOX_TITLE, MONSTER_LIST_BEST_ROWS,
    MONSTER_LIST_TOOLTIP, PLACE_MONSTER_LABEL, PLACE_MONSTER_TOOLTIP, PLACE_SPAWN_TOOLTIP,
    SEARCH_BUTTON_LABEL, SEARCH_BUTTON_TOOLTIP, SEARCH_HINT, SEARCH_TOOLTIP, SPAWN_DENSITY_LABEL,
    SPAWN_DENSITY_TOOLTIP, SPAWN_SIZE_TOOLTIP, SPAWN_TIME_LABEL, SPAWN_TIME_TOOLTIP,
    TICKED_LIST_BEST_ROWS, TICKED_LIST_TOOLTIP, TILESET_TOOLTIP, UNTICK_ALL_LABEL,
    UNTICK_ALL_TOOLTIP,
};
pub use palette_npc::{
    sort_npc_names, NpcPalettePanel, NpcSelectTarget, NpcSelectedBrush, NpcTilesetEntry,
    BRUSHES_BOX_SIZE, BRUSHES_BOX_TITLE, GRID_COLUMNS, GRID_GAP_PX, GRID_GROWABLE_COLUMN,
    NPCS_BOX_TITLE, PLACE_NPC_LABEL, PLACE_SPAWN_LABEL, SPAWNTIME_LABEL, SPAWN_SIZE_LABEL,
    SPIN_SIZE,
};
pub use png_files::{bitmap_from_png_memory, png_bitmap, png_file, png_files, SpriteSize};
pub use properties::{
    add_container_child, apply_item_properties, apply_property_rows, browse_buttons,
    browse_entries, browse_label, can_move_browse_item, delete_browse_items,
    delete_container_child, depot_choices, duplicate_door_positions, house_door_count,
    house_door_id_positions, house_has_door_id, item_at, liquid_choices, liquid_id_from_name,
    liquid_name, move_browse_item, property_controls, property_rows, renumber_house_doors,
    renumber_house_doors_typed, row_value, set_number_row, taken_door_ids, tile_info,
    top_selected_browse_slot, BrowseButtons, DoorControl, ItemSlot, LiquidControl,
    PropertyControls, PropertyKind, PropertyRow, TeleportDestinationCtrl, TileInfo,
};
pub use raw::{add_item_to_tile, create_item, paint_raw, undraw_raw, RawBrush, RawBrushOptions};
pub use search::{
    can_add_rule, count_items, export_search_results, filter_monster_names, find_duplicated_tiles,
    find_items, find_monsters, find_stuff, find_tiles_by_type, find_walls_upon_walls, hit_item,
    item_type_matches, replace_items, search_item_types, search_result_label, transform_item,
    ItemHit, ItemPath, ItemPropertyFilter, ItemTypeQuery, ItemTypeSearch, MonsterHit,
    ReplaceExecuteStart, ReplaceItemsDialogState, ReplaceItemsList, ReplaceOutcome, ReplaceRowDraw,
    ReplaceRule, ReplacingItem, SearchResultWindow, SearchResults, SearchScope, StuffHit,
    StuffSearch, TileSearchType, DEFAULT_SEARCH_LIMIT, REPLACE_ROW_HEIGHT,
};
pub use status_bar::{
    boundbox_status, dragging_status, position_status, selection_count_status, tile_description,
    zoom_status, StatusCreature, StatusItem, StatusTileFacts,
};
pub use wall::{simplified_alignment, WallBrushes};
pub use welcome_dialog::{
    change_lightness, welcome_button_face, welcome_button_rects, welcome_checkbox_setting,
    welcome_checkbox_value, welcome_click_inside, welcome_ellipsize_start, welcome_logo,
    welcome_logo_position, welcome_recent_hover_update, welcome_recent_text, welcome_recent_title,
    welcome_title_anchor, welcome_version_text, WelcomeButtonAction, WelcomePalette,
    WELCOME_BUTTON_SIZE, WELCOME_BUTTON_TOP, WELCOME_CHECKBOX_LABEL, WELCOME_DIALOG_SIZE,
    WELCOME_LOGO_SIZE, WELCOME_LOGO_TOP, WELCOME_OPEN_TITLE, WELCOME_OPEN_WILDCARD,
    WELCOME_RECENT_PADDING, WELCOME_RECENT_PATH_TOP, WELCOME_TITLE, WELCOME_TITLE_POINT_SIZE,
};
pub use window::{
    civil_local_seconds, hide_all_toolbar_panes, load_toolbar_perspective,
    posix_tz_std_offset_seconds, posix_tz_utc_offset_seconds, save_toolbar_perspective,
    screenshot_format, screenshot_path, set_toolbar_checked, show_toolbar_pane,
    toggle_toolbar_action, toolbar_brush_click, toolbar_brush_toggles, toolbar_checked,
    toolbar_enablement, toolbar_indicator_click, toolbar_indicator_toggles, toolbar_pane,
    toolbar_position_valid, toolbar_size_art_id, toolbar_size_toggles, toolbar_sizes_click,
    toolbar_standard_action, toolbar_toggle, tzif_utc_offset_seconds, BrushSizeStep,
    ScreenshotFormat, ToolbarEnablement, ToolbarIcon, ToolbarLoadEntry, ToolbarPane,
    ToolbarPosition, ToolbarPositionField, ToolbarSizesClick, ToolbarToggle, ToolbarTool,
    BRUSHES_TOOLS, BRUSHES_TOOL_BRUSHES, BRUSH_SIZE_STEPS, INDICATORS_TOOLS, SIZES_SHAPE_TOOLS,
    STANDARD_TOOLS, TOOLBAR_ICON_SIZE, TOOLBAR_PANES, TOOLBAR_PANE_ORDER,
    TOOLBAR_POSITION_FIELD_SIZES, TOOLBAR_POSITION_GO_SIZE, TOOLBAR_POSITION_GO_TOOLTIP,
    TOOLBAR_POSITION_TOOLTIPS, TOOLBAR_TOGGLES,
};

/// One selectable entity on a tile (`Item::selected`,
/// `Monster::selected`, `Npc::selected`, `SpawnMonster::selected`,
/// `SpawnNpc::selected` in the original). Items and creatures are
/// identified by index into the tile / spawn-area creature list —
/// the value model has no object identity, so an edit that inserts
/// or removes entries before a selected one can shift what an index
/// points at; callers clear or rebuild the selection after such
/// edits, as the GUI does on undo/redo and map load.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SelectedEntity {
    Ground,
    Item(usize),
    /// Index into `Map::monster_spawns`; the spawn centre is the
    /// tile position the entity is selected under.
    MonsterSpawn(usize),
    Monster {
        area: usize,
        creature: usize,
    },
    /// Index into `Map::npc_spawns`.
    NpcSpawn(usize),
    Npc {
        area: usize,
        creature: usize,
    },
}

impl SelectedEntity {
    pub fn is_item(self) -> bool {
        matches!(self, Self::Ground | Self::Item(_))
    }
    pub fn is_monster(self) -> bool {
        matches!(self, Self::Monster { .. })
    }
}

/// The `SHOW_*` view toggles that gate which entity a selection
/// click picks (`MapCanvas::OnMouseActionClick`): monster spawn,
/// then monster, then NPC spawn, then NPC, then the top item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SelectionVisibility {
    pub show_spawns_monster: bool,
    pub show_monsters: bool,
    pub show_spawns_npc: bool,
    pub show_npcs: bool,
}

impl Default for SelectionVisibility {
    /// The shipped settings defaults (all shown).
    fn default() -> Self {
        Self {
            show_spawns_monster: true,
            show_monsters: true,
            show_spawns_npc: true,
            show_npcs: true,
        }
    }
}

/// The editor selection (`selection.cpp`): a set of tiles, each
/// either selected whole (boundbox / `Tile::select` — every item,
/// creature and spawn on it) or carrying a set of individually
/// selected entities (Ctrl-click toggles the top entity, a plain
/// click selects only it). `len` counts tiles, as
/// `Selection::size` does.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Selection {
    positions: BTreeSet<Position>,
    entities: BTreeMap<Position, BTreeSet<SelectedEntity>>,
}

impl Selection {
    pub fn new() -> Self {
        Self::default()
    }

    /// Select the whole tile (`Selection::add(tile)`), superseding
    /// any entity selection on it.
    pub fn insert(&mut self, position: Position) {
        self.entities.remove(&position);
        self.positions.insert(position);
    }

    /// Drop a tile from the selection entirely
    /// (`Selection::remove(tile)`).
    pub fn remove(&mut self, position: Position) {
        self.positions.remove(&position);
        self.entities.remove(&position);
    }

    pub fn toggle(&mut self, position: Position) {
        if self.contains(position) {
            self.remove(position);
        } else {
            self.insert(position);
        }
    }

    pub fn select_rectangle(&mut self, a: Position, b: Position) {
        let (min_x, max_x) = (a.x.min(b.x), a.x.max(b.x));
        let (min_y, max_y) = (a.y.min(b.y), a.y.max(b.y));
        for y in min_y..=max_y {
            for x in min_x..=max_x {
                self.insert(Position::new(x, y, a.z));
            }
        }
    }

    pub fn clear(&mut self) {
        self.positions.clear();
        self.entities.clear();
    }

    pub fn contains(&self, position: Position) -> bool {
        self.positions.contains(&position)
            || self
                .entities
                .get(&position)
                .is_some_and(|set| !set.is_empty())
    }

    /// Tile count (`Selection::size`), whole and partial alike.
    pub fn len(&self) -> usize {
        self.iter().count()
    }

    pub fn is_empty(&self) -> bool {
        self.positions.is_empty() && self.entities.values().all(|set| set.is_empty())
    }

    /// Selected tile positions in sorted order, whole and partial.
    pub fn iter(&self) -> impl Iterator<Item = Position> + '_ {
        let mut all: Vec<Position> = self.positions.iter().copied().collect();
        all.extend(
            self.entities
                .iter()
                .filter(|(_, set)| !set.is_empty())
                .map(|(position, _)| *position),
        );
        all.sort();
        all.dedup();
        all.into_iter()
    }

    pub fn is_whole_tile(&self, position: Position) -> bool {
        self.positions.contains(&position)
    }

    /// Individually selected entities on a tile; `None` for a
    /// whole-tile or unselected tile.
    pub fn entities_at(&self, position: Position) -> Option<&BTreeSet<SelectedEntity>> {
        self.entities.get(&position).filter(|set| !set.is_empty())
    }

    pub fn is_entity_selected(&self, position: Position, entity: SelectedEntity) -> bool {
        self.is_whole_tile(position)
            || self
                .entities
                .get(&position)
                .is_some_and(|set| set.contains(&entity))
    }

    /// `Selection::add(tile, item/monster/npc/spawn)`: a no-op on a
    /// whole-tile selection, which already covers the entity.
    pub fn add_entity(&mut self, position: Position, entity: SelectedEntity) {
        if !self.is_whole_tile(position) {
            self.entities.entry(position).or_default().insert(entity);
        }
    }

    /// Follow two items swapping places on a tile (Browse Field
    /// Up/Down): an entity selection naming either index names the
    /// same item after the swap, as the original's per-item
    /// `selected` flags travel with the items. A whole-tile
    /// selection needs no adjustment.
    pub fn swap_item_entities(&mut self, position: Position, a: usize, b: usize) {
        if a == b {
            return;
        }
        if let Some(entities) = self.entities.get_mut(&position) {
            let had_a = entities.remove(&SelectedEntity::Item(a));
            let had_b = entities.remove(&SelectedEntity::Item(b));
            if had_a {
                entities.insert(SelectedEntity::Item(b));
            }
            if had_b {
                entities.insert(SelectedEntity::Item(a));
            }
        }
    }

    /// Mirror the entity selection into the creatures'
    /// `Monster::selected` / `Npc::selected` flags and the spawn
    /// centres' `SpawnMonster::selected` / `SpawnNpc::selected`:
    /// whole-tile selection selects every creature landing on the
    /// tile and any spawn centred there (`Tile::select`), entity
    /// selection only the named entries (`Selection::add(tile,
    /// monster/npc/spawn)`). The `Selection` set stays the source
    /// of truth; the GUI calls this once per frame for the active
    /// map so the flags (and `deepCopy`s of the creatures and
    /// spawns) match the original's model.
    /// Mirror the whole selection into the per-entity `selected`
    /// flags (`Item::selected`, `Monster::selected`, ...): items
    /// and creatures/spawns alike. The GUI calls this once per
    /// frame for the active map.
    pub fn sync_selection_flags(&self, map: &mut Map) {
        self.sync_item_selection_flags(map);
        self.sync_creature_selection_flags(map);
        // `Tile::update`'s selected statflag: any selected ground,
        // item, creature or spawn centre on the tile flags it.
        let mut creature_selected: BTreeSet<Position> = BTreeSet::new();
        for area in map.monster_spawns.iter().chain(map.npc_spawns.iter()) {
            if area.selected {
                creature_selected.insert(area.center);
            }
            for creature in &area.creatures {
                if creature.selected {
                    creature_selected.insert(creature_position(area.center, creature));
                }
            }
        }
        for (position, tile) in &mut map.tiles {
            let selected = creature_selected.contains(position)
                || tile.ground.as_ref().is_some_and(|g| g.selected)
                || tile.items.iter().any(|item| item.selected);
            if selected {
                tile.stat_flags.insert(rme_core::TileStatFlags::SELECTED);
            } else {
                tile.stat_flags.remove(rme_core::TileStatFlags::SELECTED);
            }
        }
    }

    /// Mirror the entity selection into the items' `Item::selected`
    /// flags: whole-tile selection selects ground and every item
    /// on the tile (`Tile::select`), entity selection only the
    /// named ground/item. Container contents are not touched —
    /// `Tile::select` never descends into containers. The
    /// `Selection` set stays the source of truth.
    pub fn sync_item_selection_flags(&self, map: &mut Map) {
        for (position, tile) in &mut map.tiles {
            if let Some(ground) = &mut tile.ground {
                if self.is_entity_selected(*position, SelectedEntity::Ground) {
                    ground.select();
                } else {
                    ground.deselect();
                }
            }
            for (index, item) in tile.items.iter_mut().enumerate() {
                if self.is_entity_selected(*position, SelectedEntity::Item(index)) {
                    item.select();
                } else {
                    item.deselect();
                }
            }
        }
    }

    pub fn sync_creature_selection_flags(&self, map: &mut Map) {
        for (npc, areas) in [
            (false, &mut map.monster_spawns),
            (true, &mut map.npc_spawns),
        ] {
            for (area_index, area) in areas.iter_mut().enumerate() {
                let centre = area.center;
                let spawn_entity = if npc {
                    SelectedEntity::NpcSpawn(area_index)
                } else {
                    SelectedEntity::MonsterSpawn(area_index)
                };
                if self.is_entity_selected(centre, spawn_entity) {
                    area.select();
                } else {
                    area.deselect();
                }
                for (creature_index, creature) in area.creatures.iter_mut().enumerate() {
                    let position = creature_position(centre, creature);
                    let entity = if npc {
                        SelectedEntity::Npc {
                            area: area_index,
                            creature: creature_index,
                        }
                    } else {
                        SelectedEntity::Monster {
                            area: area_index,
                            creature: creature_index,
                        }
                    };
                    if self.is_entity_selected(position, entity) {
                        creature.select();
                    } else {
                        creature.deselect();
                    }
                }
            }
        }
    }

    pub fn remove_entity(&mut self, position: Position, entity: SelectedEntity) {
        if let Some(set) = self.entities.get_mut(&position) {
            set.remove(&entity);
            if set.is_empty() {
                self.entities.remove(&position);
            }
        }
    }

    /// Every entity present at `position`, in `Tile::select`
    /// order: ground, monster spawn, NPC spawn, NPCs, monsters,
    /// items. Creatures are the spawn-list entries landing exactly
    /// on the tile.
    pub fn all_entities_at(map: &Map, position: Position) -> Vec<SelectedEntity> {
        let mut entities = Vec::new();
        let tile = map.tiles.get(&position);
        if tile.is_some_and(|tile| tile.ground.is_some()) {
            entities.push(SelectedEntity::Ground);
        }
        for (area, spawn) in map.monster_spawns.iter().enumerate() {
            if spawn.center == position {
                entities.push(SelectedEntity::MonsterSpawn(area));
            }
        }
        for (area, spawn) in map.npc_spawns.iter().enumerate() {
            if spawn.center == position {
                entities.push(SelectedEntity::NpcSpawn(area));
            }
        }
        for (area, spawn) in map.npc_spawns.iter().enumerate() {
            for (creature, entry) in spawn.creatures.iter().enumerate() {
                if creature_position(spawn.center, entry) == position {
                    entities.push(SelectedEntity::Npc { area, creature });
                }
            }
        }
        for (area, spawn) in map.monster_spawns.iter().enumerate() {
            for (creature, entry) in spawn.creatures.iter().enumerate() {
                if creature_position(spawn.center, entry) == position {
                    entities.push(SelectedEntity::Monster { area, creature });
                }
            }
        }
        if let Some(tile) = tile {
            entities.extend((0..tile.items.len()).map(SelectedEntity::Item));
        }
        entities
    }

    /// Turn a whole-tile selection into the equivalent entity set,
    /// so one entity can then be deselected (Ctrl-click on a
    /// boundbox-selected tile). A whole tile with nothing on it
    /// simply drops out, as `Tile::select` on an empty tile does
    /// nothing in the original.
    pub fn expand_whole_tile(&mut self, map: &Map, position: Position) {
        if self.positions.remove(&position) {
            let entities: BTreeSet<SelectedEntity> =
                Self::all_entities_at(map, position).into_iter().collect();
            if !entities.is_empty() {
                self.entities.insert(position, entities);
            }
        }
    }

    /// Ctrl-click: toggle one entity, expanding a whole-tile
    /// selection first. Returns whether it is selected afterwards.
    pub fn toggle_entity(&mut self, map: &Map, position: Position, entity: SelectedEntity) -> bool {
        self.expand_whole_tile(map, position);
        if self.is_entity_selected(position, entity) {
            self.remove_entity(position, entity);
            false
        } else {
            self.add_entity(position, entity);
            true
        }
    }

    /// Whether `Tile::select` would select anything here: the
    /// original returns early on a tile with no ground, items,
    /// monsters, NPC or spawns (`Tile::size() == 0`), so such a
    /// tile never enters the selection set even when a boundbox
    /// covers it. Creatures and spawn centres count, as they do
    /// in `Tile::size`.
    pub fn has_selectable_entities(map: &Map, position: Position) -> bool {
        if map
            .tiles
            .get(&position)
            .is_some_and(|tile| tile.ground.is_some() || !tile.items.is_empty())
        {
            return true;
        }
        map.monster_spawns
            .iter()
            .chain(map.npc_spawns.iter())
            .any(|area| {
                area.center == position
                    || area
                        .creatures
                        .iter()
                        .any(|creature| creature_position(area.center, creature) == position)
            })
    }

    /// `Tile::selectGround`: the ground plus the leading run of
    /// border items (the scan breaks at the first non-border).
    fn select_ground(&mut self, map: &Map, position: Position, is_border: &dyn Fn(u16) -> bool) {
        let Some(tile) = map.tiles.get(&position) else {
            return;
        };
        if tile.ground.is_some() {
            self.add_entity(position, SelectedEntity::Ground);
        }
        for (index, item) in tile.items.iter().enumerate() {
            if !is_border(item.id) {
                break;
            }
            self.add_entity(position, SelectedEntity::Item(index));
        }
    }

    /// `Tile::deselectGround`: ground and the leading border run
    /// leave the selection, expanding a whole-tile selection
    /// first so the rest of the tile stays selected.
    fn deselect_ground(&mut self, map: &Map, position: Position, is_border: &dyn Fn(u16) -> bool) {
        self.expand_whole_tile(map, position);
        self.remove_entity(position, SelectedEntity::Ground);
        if let Some(tile) = map.tiles.get(&position) {
            for (index, item) in tile.items.iter().enumerate() {
                if !is_border(item.id) {
                    break;
                }
                self.remove_entity(position, SelectedEntity::Item(index));
            }
        }
    }

    fn entity_is_border(
        map: &Map,
        position: Position,
        entity: SelectedEntity,
        is_border: &dyn Fn(u16) -> bool,
    ) -> bool {
        let Some(tile) = map.tiles.get(&position) else {
            return false;
        };
        match entity {
            SelectedEntity::Ground => tile.ground.as_ref().is_some_and(|item| is_border(item.id)),
            SelectedEntity::Item(index) => {
                tile.items.get(index).is_some_and(|item| is_border(item.id))
            }
            _ => false,
        }
    }

    /// `Selection::add(tile, item)` with its `BORDER_IS_GROUND`
    /// quirk: adding a border item also selects the ground and
    /// the leading border run (`Tile::selectGround`) — but only
    /// when the item was not already selected, as the original
    /// returns early then. Non-item entities behave as
    /// [`Self::add_entity`].
    pub fn add_entity_with_borders(
        &mut self,
        map: &Map,
        position: Position,
        entity: SelectedEntity,
        border_is_ground: bool,
        is_border: &dyn Fn(u16) -> bool,
    ) {
        if self.is_entity_selected(position, entity) {
            return;
        }
        self.add_entity(position, entity);
        if border_is_ground && Self::entity_is_border(map, position, entity, is_border) {
            self.select_ground(map, position, is_border);
        }
    }

    /// `Selection::remove(tile, item)`: no early return — removing
    /// a border item under `BORDER_IS_GROUND` deselects the ground
    /// and the leading border run even when the item itself was
    /// not selected (or the ground was selected on its own).
    pub fn remove_entity_with_borders(
        &mut self,
        map: &Map,
        position: Position,
        entity: SelectedEntity,
        border_is_ground: bool,
        is_border: &dyn Fn(u16) -> bool,
    ) {
        self.expand_whole_tile(map, position);
        self.remove_entity(position, entity);
        if border_is_ground && Self::entity_is_border(map, position, entity, is_border) {
            self.deselect_ground(map, position, is_border);
        }
    }

    /// Ctrl-click toggle with the border quirk of
    /// [`Self::add_entity_with_borders`] /
    /// [`Self::remove_entity_with_borders`]. Returns whether the
    /// entity is selected afterwards.
    pub fn toggle_entity_with_borders(
        &mut self,
        map: &Map,
        position: Position,
        entity: SelectedEntity,
        border_is_ground: bool,
        is_border: &dyn Fn(u16) -> bool,
    ) -> bool {
        if self.is_entity_selected(position, entity) {
            self.remove_entity_with_borders(map, position, entity, border_is_ground, is_border);
            false
        } else {
            self.add_entity_with_borders(map, position, entity, border_is_ground, is_border);
            true
        }
    }

    /// Plain click: the selection becomes just this entity
    /// (`selection.clear()` + `selection.add(tile, top)`).
    pub fn select_only_entity(&mut self, position: Position, entity: SelectedEntity) {
        self.clear();
        self.add_entity(position, entity);
    }

    /// The entity a selection click at `position` picks, in the
    /// original priority order, gated by the `SHOW_*` toggles.
    /// `metaitem_ids` are skipped for the top item
    /// (`Tile::getTopItem`); pass an empty slice without materials.
    pub fn top_entity_at(
        map: &Map,
        position: Position,
        visibility: SelectionVisibility,
        metaitem_ids: &[u32],
    ) -> Option<SelectedEntity> {
        if visibility.show_spawns_monster {
            if let Some(area) = map
                .monster_spawns
                .iter()
                .position(|spawn| spawn.center == position)
            {
                return Some(SelectedEntity::MonsterSpawn(area));
            }
        }
        if visibility.show_monsters {
            // `Tile::getTopMonster`: the last monster on the tile.
            let mut top = None;
            for (area, spawn) in map.monster_spawns.iter().enumerate() {
                for (creature, entry) in spawn.creatures.iter().enumerate() {
                    if creature_position(spawn.center, entry) == position {
                        top = Some(SelectedEntity::Monster { area, creature });
                    }
                }
            }
            if top.is_some() {
                return top;
            }
        }
        if visibility.show_spawns_npc {
            if let Some(area) = map
                .npc_spawns
                .iter()
                .position(|spawn| spawn.center == position)
            {
                return Some(SelectedEntity::NpcSpawn(area));
            }
        }
        if visibility.show_npcs {
            let mut top = None;
            for (area, spawn) in map.npc_spawns.iter().enumerate() {
                for (creature, entry) in spawn.creatures.iter().enumerate() {
                    if creature_position(spawn.center, entry) == position {
                        top = Some(SelectedEntity::Npc { area, creature });
                    }
                }
            }
            if top.is_some() {
                return top;
            }
        }
        let tile = map.tiles.get(&position)?;
        let is_meta = |id: u16| metaitem_ids.contains(&u32::from(id));
        for (index, item) in tile.items.iter().enumerate().rev() {
            if !is_meta(item.id) {
                return Some(SelectedEntity::Item(index));
            }
        }
        match &tile.ground {
            Some(ground) if !is_meta(ground.id) => Some(SelectedEntity::Ground),
            _ => None,
        }
    }

    /// `Tile::getSelectedItems`: ground first, then items in tile
    /// order, restricted to the selection on this tile.
    pub fn selected_items<'a>(&self, map: &'a Map, position: Position) -> Vec<&'a Item> {
        let Some(tile) = map.tiles.get(&position) else {
            return Vec::new();
        };
        if self.is_whole_tile(position) {
            return tile.ground.iter().chain(tile.items.iter()).collect();
        }
        let Some(entities) = self.entities_at(position) else {
            return Vec::new();
        };
        let mut items = Vec::new();
        if entities.contains(&SelectedEntity::Ground) {
            items.extend(tile.ground.iter());
        }
        for (index, item) in tile.items.iter().enumerate() {
            if entities.contains(&SelectedEntity::Item(index)) {
                items.push(item);
            }
        }
        items
    }

    /// The tile as copy/cut/move see it: only the selected
    /// ground/items, with house id and map flags carried over only
    /// when the ground is selected (`CopyBuffer::copy` builds a
    /// fresh tile and `addItem`s the selected items into it, so
    /// zones, unknown data and the optional-border flag never ride
    /// along — a whole-tile selection is no exception, and a
    /// groundless whole tile carries no house id or flags either).
    /// `None` when the tile is not selected or does not exist.
    pub fn selected_snapshot(&self, map: &Map, position: Position) -> Option<Tile> {
        let tile = map.tiles.get(&position)?;
        if self.is_whole_tile(position) {
            let ground_selected = tile.ground.is_some();
            return Some(Tile {
                flags: if ground_selected {
                    tile.flags
                } else {
                    TileFlags::NONE
                },
                house_id: if ground_selected { tile.house_id } else { None },
                ground: tile.ground.clone(),
                items: tile.items.clone(),
                ..Tile::default()
            });
        }
        let entities = self.entities_at(position)?;
        let ground_selected = entities.contains(&SelectedEntity::Ground);
        Some(Tile {
            flags: if ground_selected {
                tile.flags
            } else {
                TileFlags::NONE
            },
            house_id: if ground_selected { tile.house_id } else { None },
            ground: if ground_selected {
                tile.ground.clone()
            } else {
                None
            },
            items: tile
                .items
                .iter()
                .enumerate()
                .filter(|(index, _)| entities.contains(&SelectedEntity::Item(*index)))
                .map(|(_, item)| item.clone())
                .collect(),
            ..Tile::default()
        })
    }

    /// `Selection::minPosition` / `maxPosition` over selected
    /// tiles, with the original sentinel starts clamping the
    /// result: min starts at (0x10000, 0x10000, 0x10) and max at
    /// (0, 0, 0), so a selection beyond those bounds reports the
    /// sentinel component instead of the true extreme (visible in
    /// Copy Position's min != max range test). `None` when empty,
    /// where the original returns the bare sentinels.
    pub fn min_position(&self) -> Option<Position> {
        if self.is_empty() {
            return None;
        }
        Some(
            self.iter()
                .fold(Position::new(0x10000, 0x10000, 0x10), |min, position| {
                    Position::new(
                        min.x.min(position.x),
                        min.y.min(position.y),
                        min.z.min(position.z),
                    )
                }),
        )
    }

    pub fn max_position(&self) -> Option<Position> {
        if self.is_empty() {
            return None;
        }
        Some(self.iter().fold(Position::new(0, 0, 0), |max, position| {
            Position::new(
                max.x.max(position.x),
                max.y.max(position.y),
                max.z.max(position.z),
            )
        }))
    }
}

/// Absolute position of a spawn-list creature.
pub fn creature_position(center: Position, creature: &rme_core::SpawnedCreature) -> Position {
    Position::new(center.x + creature.x, center.y + creature.y, creature.z)
}

/// One reversible change. Tile-level before/after snapshots keep undo exact
/// even for brushes that touch many tiles; memory cost is bounded by the
/// number of tiles an action actually changed.
#[derive(Debug, Clone, PartialEq)]
pub struct TileChange {
    pub position: Position,
    pub before: Option<Tile>,
    pub after: Option<Tile>,
}

/// Snapshot of the map-level lists that live outside tiles: houses
/// (including exits), waypoints and spawn areas. Brushes that move a
/// house exit or waypoint, or place/remove spawns and creatures,
/// record these so undo/redo stays exact, mirroring the original's
/// `Change::Create(house/waypoint, position)` changes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MapLists {
    pub houses: Vec<House>,
    pub waypoints: Vec<Waypoint>,
    pub monster_spawns: Vec<SpawnArea>,
    pub npc_spawns: Vec<SpawnArea>,
}

impl MapLists {
    pub fn capture(map: &Map) -> Self {
        Self {
            houses: map.houses.clone(),
            waypoints: map.waypoints.clone(),
            monster_spawns: map.monster_spawns.clone(),
            npc_spawns: map.npc_spawns.clone(),
        }
    }

    /// Restore the captured lists onto `map` (undo/redo and
    /// the Lua transaction rollback, whose tile snapshots
    /// carry spawns/houses in the original model).
    pub fn apply(&self, map: &mut Map) {
        map.houses = self.houses.clone();
        // The counter never decreases (Houses::max_house_id), but
        // restored houses raise it like addHouse would.
        map.note_house_ids();
        map.waypoints = self.waypoints.clone();
        map.monster_spawns = self.monster_spawns.clone();
        map.npc_spawns = self.npc_spawns.clone();
    }
}

/// The original `ActionIdentifier` (`action.h`): every batch action
/// carries one, the history window picks its icon from it and
/// `ActionQueue::createLabel` derives the fallback label from it.
/// Our actions keep a more specific label ("Paint grass") but record
/// the same kind, so the history list matches the original's icons
/// and grouping semantics (`isNoSelection`, `hasChanges`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum ActionKind {
    Move,
    Remote,
    Select,
    Unselect,
    DeleteTiles,
    CutTiles,
    PasteTiles,
    Randomize,
    Borderize,
    /// Painting with any brush; the builder default, as most
    /// original batches are `ACTION_DRAW`.
    #[default]
    Draw,
    Erase,
    SwitchDoor,
    RotateItem,
    ReplaceItems,
    ChangeProperties,
    LuaScript,
    ReplaceBuildingWalls,
}

impl ActionKind {
    /// `ActionQueue::createLabel`: the label the original shows when
    /// a batch has none of its own. `ACTION_REMOTE` has none (remote
    /// batches are dropped before they reach the queue).
    pub fn label(self) -> &'static str {
        match self {
            Self::Move => "Move",
            Self::Remote => "",
            Self::Select => "Select",
            Self::Unselect => "Unselect",
            Self::DeleteTiles => "Delete",
            Self::CutTiles => "Cut",
            Self::PasteTiles => "Paste",
            Self::Randomize => "Randomize",
            Self::Borderize => "Borderize",
            Self::Draw => "Draw",
            Self::Erase => "Erase",
            Self::SwitchDoor => "Switch Door",
            Self::RotateItem => "Rotate Item",
            Self::ReplaceItems => "Replace",
            Self::ChangeProperties => "Change Properties",
            Self::LuaScript => "Lua Script",
            Self::ReplaceBuildingWalls => "Replace Building Walls",
        }
    }

    /// The `artprovider` icon name `HistoryListBox::getIconBitmap`
    /// maps this kind to; Lua and building-walls reuse the change
    /// icon, as in the original.
    pub fn icon(self) -> &'static str {
        match self {
            Self::Move => "move",
            Self::Remote => "remote",
            Self::Select => "select",
            Self::Unselect => "unselect",
            Self::DeleteTiles => "delete",
            Self::CutTiles => "cut",
            Self::PasteTiles => "paste",
            Self::Randomize => "randomize",
            Self::Borderize => "borderize",
            Self::Draw => "draw",
            Self::Erase => "erase",
            Self::SwitchDoor => "switch",
            Self::RotateItem => "rotate",
            Self::ReplaceItems => "replace",
            Self::ChangeProperties | Self::LuaScript | Self::ReplaceBuildingWalls => "change",
        }
    }

    /// The `artprovider` id behind [`Self::icon`], for drawing the
    /// real mini bitmap (`wxART_LIST` branch).
    pub fn art_id(self) -> &'static str {
        match self {
            Self::Move => art_id::ART_MOVE,
            Self::Remote => art_id::ART_REMOTE,
            Self::Select => art_id::ART_SELECT,
            Self::Unselect => art_id::ART_UNSELECT,
            Self::DeleteTiles => art_id::ART_DELETE,
            Self::CutTiles => art_id::ART_CUT,
            Self::PasteTiles => art_id::ART_PASTE,
            Self::Randomize => art_id::ART_RANDOMIZE,
            Self::Borderize => art_id::ART_BORDERIZE,
            Self::Draw => art_id::ART_DRAW,
            Self::Erase => art_id::ART_ERASE,
            Self::SwitchDoor => art_id::ART_SWITCH,
            Self::RotateItem => art_id::ART_ROTATE,
            Self::ReplaceItems => art_id::ART_REPLACE,
            Self::ChangeProperties | Self::LuaScript | Self::ReplaceBuildingWalls => {
                art_id::ART_CHANGE
            }
        }
    }

    /// `BatchAction::isNoSelection`: selection-only batches do not
    /// mark the map changed.
    pub fn is_no_selection(self) -> bool {
        !matches!(self, Self::Select | Self::Unselect)
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Action {
    pub kind: ActionKind,
    pub label: String,
    /// `NetworkedAction::owner`: the live client-id bit that made
    /// this change, 0 for local/host edits. A remote batch carries
    /// its sender here so the broadcast can skip that peer
    /// (`DirtyList::owner`); local batches leave it 0.
    pub owner: u32,
    pub changes: Vec<TileChange>,
    /// Map-level lists before/after, when the action touched them.
    pub map_before: Option<MapLists>,
    pub map_after: Option<MapLists>,
    /// Selection before/after, when the action is (or contains) a
    /// selection session. In the original the selected flags live
    /// on the tiles/items themselves, so the tile snapshots in a
    /// selection batch carry them; our selection is a separate
    /// value, so the batch snapshots it whole instead. Restored
    /// only by the `*_with` history methods, which take the live
    /// selection; plain undo/redo leaves it alone.
    pub selection_before: Option<Selection>,
    pub selection_after: Option<Selection>,
}

impl Action {
    /// `BatchAction::empty`: no recorded changes at all. A change
    /// whose before/after tiles are identical still counts — the
    /// original keeps it (e.g. Move to Tileset commits a deep copy
    /// of the selected tile), marking the map changed and leaving
    /// an undo step.
    pub fn is_empty(&self) -> bool {
        self.changes.is_empty()
            && self.map_before == self.map_after
            && self.selection_before == self.selection_after
    }

    /// Approximate resident size, for the `UNDO_MEM_SIZE` limit
    /// (`Action::memsize`/`approx_memsize` in the original: the
    /// action plus its tile snapshots).
    pub fn memsize(&self) -> usize {
        fn tile_size(tile: &Option<Tile>) -> usize {
            tile.as_ref().map_or(0, |tile| {
                128 + tile.items.len() * 96
                    + tile.unknown_children.len() * 64
                    + tile.unknown_tail.len()
            })
        }
        fn lists_size(lists: &Option<MapLists>) -> usize {
            lists.as_ref().map_or(0, |lists| {
                (lists.houses.len()
                    + lists.waypoints.len()
                    + lists.monster_spawns.len()
                    + lists.npc_spawns.len())
                    * 128
            })
        }
        fn selection_size(selection: &Option<Selection>) -> usize {
            selection.as_ref().map_or(0, |selection| {
                64 + selection.len() * 48
                    + selection
                        .entities
                        .values()
                        .map(|set| set.len() * 24)
                        .sum::<usize>()
            })
        }
        64 + self.label.len()
            + self
                .changes
                .iter()
                .map(|change| 64 + tile_size(&change.before) + tile_size(&change.after))
                .sum::<usize>()
            + lists_size(&self.map_before)
            + lists_size(&self.map_after)
            + selection_size(&self.selection_before)
            + selection_size(&self.selection_after)
    }

    /// Folds a sub-action of the same original `BatchAction`
    /// (draw + its border pass) into this one, keeping this
    /// batch's kind and label, so the stroke is one undo step.
    pub fn absorb_batch(&mut self, other: Action) {
        self.merge(other);
    }

    /// `BatchAction::merge`: folds a later same-kind action into
    /// this one, keeping the earliest before-state and the latest
    /// after-state per tile, so one undo undoes the whole group.
    fn merge(&mut self, other: Action) {
        let mut changes: BTreeMap<Position, TileChange> = self
            .changes
            .drain(..)
            .map(|change| (change.position, change))
            .collect();
        for change in other.changes {
            match changes.entry(change.position) {
                std::collections::btree_map::Entry::Occupied(mut entry) => {
                    entry.get_mut().after = change.after;
                }
                std::collections::btree_map::Entry::Vacant(entry) => {
                    entry.insert(change);
                }
            }
        }
        // Identical before/after changes stay: the original's
        // merged batch still holds both actions, so it is not
        // empty and `hasChanges` still counts it (draw a tile,
        // erase it again inside the grouping window).
        self.changes = changes.into_values().collect();
        if self.map_before.is_none() {
            self.map_before = other.map_before;
        }
        if other.map_after.is_some() {
            self.map_after = other.map_after;
        }
        if self.map_before == self.map_after {
            self.map_before = None;
            self.map_after = None;
        }
        if self.selection_before.is_none() {
            self.selection_before = other.selection_before;
        }
        if other.selection_after.is_some() {
            self.selection_after = other.selection_after;
        }
        if self.selection_before == self.selection_after {
            self.selection_before = None;
            self.selection_after = None;
        }
    }

    fn apply(&self, map: &mut Map, forward: bool, selection: Option<&mut Selection>) {
        for change in &self.changes {
            let value = if forward {
                &change.after
            } else {
                &change.before
            };
            match value {
                Some(tile) => {
                    map.tiles.insert(change.position, tile.clone());
                }
                None => {
                    map.tiles.remove(&change.position);
                }
            }
        }
        let lists = if forward {
            &self.map_after
        } else {
            &self.map_before
        };
        if let Some(lists) = lists {
            lists.apply(map);
        }
        if let Some(selection) = selection {
            let snapshot = if forward {
                &self.selection_after
            } else {
                &self.selection_before
            };
            if let Some(snapshot) = snapshot {
                *selection = snapshot.clone();
            }
        }
    }
}

/// The original `DirtyList` (`action.h`): what one committed,
/// undone or redone batch changed, for live broadcast.
/// `NetworkedBatchAction` fills it on commit/undo/redo (never for
/// `ACTION_SELECT` batches — note `ACTION_UNSELECT` is *not*
/// excluded in the original, a quirk kept here) and hands it to
/// `Editor::BroadcastNodes`: a host sends the dirty nodes to the
/// peers that can see them, skipping `owner`; a client sends the
/// changed tiles themselves (`LiveClient::sendChanges`), except
/// for `ACTION_REMOTE` batches, whose tiles came from the server.
/// Map-list changes (house exit, waypoint moves) add nothing, as
/// `CHANGE_MOVE_HOUSE_EXIT`/`CHANGE_MOVE_WAYPOINT` never touched
/// the dirty list either. Every tile change is reported, even one
/// whose before/after tiles are identical: `Action::commit` calls
/// `AddPosition`/`AddChange` unconditionally. `positions` is the
/// server list (`AddPosition`, live server only in the original);
/// `tiles` is the client change list (`AddChange`, live client
/// only, and never for `ACTION_REMOTE` batches, whose tiles came
/// from the server). Both are filled here and the GUI uses the
/// half its session needs.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DirtyList {
    /// Client-id bit of the peer that made the change, 0 = local.
    /// Undo/redo of a remote batch broadcasts with owner 0, as
    /// `NetworkedBatchAction::undo` never restores it.
    pub owner: u32,
    /// Changed tile positions, deduplicated (`AddPosition` node
    /// grouping happens in rme-live).
    pub positions: BTreeSet<Position>,
    /// The tile state after the change per position (`AddChange`
    /// for the client path); `None` = tile cleared.
    pub tiles: Vec<(Position, Option<Tile>)>,
}

impl DirtyList {
    pub fn is_empty(&self) -> bool {
        self.positions.is_empty() && self.tiles.is_empty()
    }
}

/// One selection session (`Selection::start`/`commit`/`finish`):
/// snapshot the selection at `start`, mutate it freely, and
/// `finish` turns the difference into one `ACTION_SELECT` /
/// `ACTION_UNSELECT` batch on the history, so undoing walks the
/// selection back exactly as the original's per-tile selected
/// flags did. `commit` is the original's mid-session flush
/// (plain click: clear, commit, add the top entity — still one
/// batch); with whole-selection snapshots it needs no work, and
/// exists so call sites read like the original. An internal
/// session (`Selection::INTERNAL`, used by action undo/redo in
/// the original) records nothing.
#[derive(Debug, Clone)]
pub struct SelectionSession {
    kind: ActionKind,
    before: Option<Selection>,
}

impl SelectionSession {
    /// `Selection::start(flags, identifier)`: `kind` is `Select`
    /// normally, `Unselect` for a bare clear (empty click,
    /// boundbox press, switching to drawing mode).
    pub fn start(selection: &Selection, kind: ActionKind) -> Self {
        Self {
            kind,
            before: Some(selection.clone()),
        }
    }

    /// `Selection::start(Selection::INTERNAL)`: no undo batch.
    pub fn start_internal() -> Self {
        Self {
            kind: ActionKind::Select,
            before: None,
        }
    }

    pub fn is_internal(&self) -> bool {
        self.before.is_none()
    }

    /// `Selection::commit`: flush the changes so far into the
    /// batch and keep going in the same batch. A no-op here —
    /// the batch is the before/after snapshot pair either way.
    pub fn commit(&mut self, _selection: &Selection) {}

    /// `Selection::finish`: the batch for everything since
    /// `start`, empty when the selection did not change (the
    /// original drops empty actions in `BatchAction::addAction`)
    /// or for an internal session. The label is the kind's
    /// `createLabel` text, as selection batches carry no label
    /// of their own in the original.
    pub fn finish(self, selection: &Selection) -> Action {
        let Some(before) = self.before else {
            return Action::default();
        };
        if before == *selection {
            return Action::default();
        }
        Action {
            kind: self.kind,
            label: self.kind.label().to_owned(),
            selection_before: Some(before),
            selection_after: Some(selection.clone()),
            ..Action::default()
        }
    }

    /// `finish` plus `editor.addBatch(batch, 2)`: the stacking
    /// delay the original passes for selection batches, so rapid
    /// same-kind sessions merge under `GROUP_ACTIONS`.
    pub fn finish_into(self, selection: &Selection, history: &mut History) {
        let action = self.finish(selection);
        history.push_with_stacking_delay(action, 2);
    }
}

/// Collects tile mutations into a single undoable action.
#[derive(Debug, Default)]
pub struct ActionBuilder {
    kind: ActionKind,
    label: String,
    before: BTreeMap<Position, Option<Tile>>,
    keep_unchanged: BTreeSet<Position>,
    map_before: Option<MapLists>,
    selection_before: Option<Selection>,
}

impl ActionBuilder {
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            kind: ActionKind::default(),
            label: label.into(),
            before: BTreeMap::new(),
            keep_unchanged: BTreeSet::new(),
            map_before: None,
            selection_before: None,
        }
    }

    /// Records the original `ActionIdentifier` for this batch;
    /// defaults to `Draw`, the common brush case.
    pub fn with_kind(mut self, kind: ActionKind) -> Self {
        self.kind = kind;
        self
    }

    /// Records the map-level lists (houses, waypoints, spawn areas)
    /// the first time it is called; call before mutating them.
    pub fn record_map_lists(&mut self, map: &Map) {
        if self.map_before.is_none() {
            self.map_before = Some(MapLists::capture(map));
        }
    }

    /// Records the selection the first time it is called; call
    /// before an operation that also moves the selection (paste,
    /// drag-move), then close with `finish_with_selection` so one
    /// undo restores tiles and selection together, as the
    /// original's tile snapshots did.
    pub fn record_selection(&mut self, selection: &Selection) {
        if self.selection_before.is_none() {
            self.selection_before = Some(selection.clone());
        }
    }

    /// Records the current state of `position` the first time it is touched,
    /// then returns a mutable tile to edit (creating it if needed).
    pub fn tile_mut<'a>(&mut self, map: &'a mut Map, position: Position) -> &'a mut Tile {
        self.before
            .entry(position)
            .or_insert_with(|| map.tiles.get(&position).cloned());
        map.tiles.entry(position).or_default()
    }

    /// Records `position` as a change even if the tile ends up
    /// identical, as the original's `Change` on a deep-copied tile
    /// does (Move to Tileset / properties OK): the batch is not
    /// empty, so it marks the map changed and undoes as a no-op.
    pub fn record_unchanged_tile(&mut self, map: &Map, position: Position) {
        self.before
            .entry(position)
            .or_insert_with(|| map.tiles.get(&position).cloned());
        self.keep_unchanged.insert(position);
    }

    pub fn remove_tile(&mut self, map: &mut Map, position: Position) {
        self.before
            .entry(position)
            .or_insert_with(|| map.tiles.get(&position).cloned());
        map.tiles.remove(&position);
    }

    pub fn finish(self, map: &Map) -> Action {
        self.finish_inner(map, None)
    }

    /// `finish` for an operation that also moved the selection:
    /// pairs the `record_selection` snapshot with the selection
    /// as it stands now (dropped when unchanged).
    pub fn finish_with_selection(self, map: &Map, selection: &Selection) -> Action {
        self.finish_inner(map, Some(selection))
    }

    fn finish_inner(self, map: &Map, selection: Option<&Selection>) -> Action {
        let changes = self
            .before
            .into_iter()
            .map(|(position, before)| TileChange {
                position,
                before,
                after: map.tiles.get(&position).cloned(),
            })
            .filter(|change| {
                change.before != change.after || self.keep_unchanged.contains(&change.position)
            })
            .collect();
        let map_after = self.map_before.as_ref().map(|_| MapLists::capture(map));
        let (selection_before, selection_after) = match (self.selection_before, selection) {
            (Some(before), Some(after)) if before != *after => (Some(before), Some(after.clone())),
            _ => (None, None),
        };
        Action {
            kind: self.kind,
            label: self.label,
            owner: 0,
            changes,
            map_before: self.map_before,
            map_after,
            selection_before,
            selection_after,
        }
    }
}

#[derive(Debug)]
pub struct History {
    undo_stack: Vec<Action>,
    redo_stack: Vec<Action>,
    /// Push time (unix seconds) per applied action, parallel to
    /// `undo_stack` (`BatchAction::timestamp`).
    timestamps: Vec<i64>,
    redo_timestamps: Vec<i64>,
    /// Positions whose modified flag `clear_modified_state`
    /// cleared; they count as modified again only when an action
    /// touches them afterwards (`modified_since_clear`).
    modified_baseline: BTreeSet<Position>,
    modified_since_clear: BTreeSet<Position>,
    /// `UNDO_SIZE`: batches kept (the original trims one batch when
    /// the queue exceeds this before adding, so it can hold one
    /// more).
    undo_size: usize,
    /// `UNDO_MEM_SIZE` in bytes.
    undo_mem_bytes: usize,
    /// `GROUP_ACTIONS`.
    group_actions: bool,
    /// `Map::hasChanged`: set by `addBatch`/`undo`/`redo` for
    /// every non-selection batch (remote included, empty and
    /// selection batches excluded) and by the menu operations
    /// that call `Map::doChange` directly; cleared only by
    /// saving (`clearChanges`), never by undoing back to the
    /// saved state or by clearing the queue.
    changed: bool,
    /// `ActionQueue::memory_size` left behind by `clear`: the
    /// original never resets it there, so cleared batches keep
    /// counting against `UNDO_MEM_SIZE` for the rest of the
    /// editor's life.
    memory_size_stale: usize,
    /// Live-broadcast outbox (`NetworkedActionQueue::broadcast`):
    /// every push/undo/redo queues its batch's own dirty list
    /// here, one entry per broadcast as in the original, so a
    /// remote batch's `owner` is never merged away by a later
    /// batch in the same frame. The GUI drains it per frame with
    /// `take_dirty` and forwards each entry to the live session.
    /// Accumulates harmlessly offline — drained and dropped when
    /// no session is running.
    dirty: Vec<DirtyList>,
}

impl Default for History {
    fn default() -> Self {
        Self::new()
    }
}

impl History {
    /// With the shipped settings defaults (400 batches, 40 MiB,
    /// grouping on).
    pub fn new() -> Self {
        Self {
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            timestamps: Vec::new(),
            redo_timestamps: Vec::new(),
            modified_baseline: BTreeSet::new(),
            modified_since_clear: BTreeSet::new(),
            undo_size: 400,
            undo_mem_bytes: 40 * 1024 * 1024,
            group_actions: true,
            changed: false,
            memory_size_stale: 0,
            dirty: Vec::new(),
        }
    }

    pub fn from_settings(settings: &Settings) -> Self {
        let mut history = Self::new();
        history.configure(settings);
        history
    }

    /// Adopts `UNDO_SIZE` / `UNDO_MEM_SIZE` / `GROUP_ACTIONS` from
    /// the settings (preferences apply without reopening the map).
    pub fn configure(&mut self, settings: &Settings) {
        self.undo_size = settings.get_integer(ConfigKey::UndoSize).max(0) as usize;
        self.undo_mem_bytes =
            (settings.get_integer(ConfigKey::UndoMemSize).max(0) as usize) * 1024 * 1024;
        self.group_actions = settings.get_boolean(ConfigKey::GroupActions);
    }

    /// Total approximate size of the queued actions
    /// (`ActionQueue::memory_size`).
    pub fn memory_size(&self) -> usize {
        self.memory_size_stale
            + self
                .undo_stack
                .iter()
                .chain(self.redo_stack.iter())
                .map(Action::memsize)
                .sum::<usize>()
    }

    /// `Map::hasChanged` (the tab title's `*`).
    pub fn changed(&self) -> bool {
        self.changed
    }

    /// `Map::doChange`: mark changed, returning whether this
    /// call flipped the flag (the original updates the title
    /// only then).
    pub fn mark_changed(&mut self) -> bool {
        let flipped = !self.changed;
        self.changed = true;
        flipped
    }

    /// `Map::clearChanges` (after a successful save): returns
    /// whether there were changes.
    pub fn clear_changed(&mut self) -> bool {
        let was = self.changed;
        self.changed = false;
        was
    }

    /// `Editor::hasChanges`: the save query's test — changed,
    /// and either the map still holds tiles or the queue holds
    /// a non-selection batch (an emptied map whose queue was
    /// cleared does not query, though its title keeps the `*`).
    pub fn editor_has_changes(&self, tile_count: usize) -> bool {
        self.changed && (tile_count > 0 || self.has_changes())
    }

    /// Records an action that has already been applied to the map.
    pub fn push(&mut self, action: Action) {
        self.push_with_stacking_delay(action, 0);
    }

    /// `ActionQueue::addBatch(batch, stacking_delay)`: draw strokes
    /// pass 2, so same-kind batches landing within that window
    /// merge into one undo step when `GROUP_ACTIONS` is on; the
    /// queue is trimmed to `UNDO_MEM_SIZE`/`UNDO_SIZE` first, and
    /// the redo tail is dropped.
    pub fn push_with_stacking_delay(&mut self, action: Action, stacking_delay: i64) {
        self.push_at(action, stacking_delay, unix_now());
    }

    fn push_at(&mut self, action: Action, stacking_delay: i64, now: i64) {
        if action.is_empty() {
            return;
        }
        // `addBatch` marks the map changed before the remote
        // batch is dropped from the queue.
        if action.kind.is_no_selection() {
            self.changed = true;
        }
        // `NetworkedBatchAction::addAndCommitAction` broadcasts
        // before `addBatch` drops a remote batch from the queue:
        // record the dirty list either way, queue only local work.
        self.note_dirty(&action, true);
        if action.kind == ActionKind::Remote {
            return;
        }
        self.note_modified(&action);
        self.redo_stack.clear();
        self.redo_timestamps.clear();
        while self.memory_size() > self.undo_mem_bytes && !self.undo_stack.is_empty() {
            self.undo_stack.remove(0);
            self.timestamps.remove(0);
        }
        if self.undo_stack.len() > self.undo_size && !self.undo_stack.is_empty() {
            self.undo_stack.remove(0);
            self.timestamps.remove(0);
        }
        if self.group_actions {
            if let (Some(last), Some(timestamp)) =
                (self.undo_stack.last_mut(), self.timestamps.last_mut())
            {
                if last.kind == action.kind && now - stacking_delay < *timestamp {
                    last.merge(action);
                    *timestamp = now;
                    return;
                }
            }
        }
        self.undo_stack.push(action);
        self.timestamps.push(now);
    }

    /// `ActionQueue::resetTimer`: the last batch's timestamp is
    /// zeroed (`BatchAction::resetTimer`), so the next batch
    /// cannot group into it however soon it lands — mouse
    /// release ends a stroke's grouping. The queue's back is
    /// the redo tail's first entry when undone batches remain
    /// (they are dropped by the next push either way).
    pub fn reset_timer(&mut self) {
        if let Some(timestamp) = self.redo_timestamps.first_mut() {
            *timestamp = 0;
        } else if let Some(timestamp) = self.timestamps.last_mut() {
            *timestamp = 0;
        }
    }

    pub fn undo(&mut self, map: &mut Map) -> Option<&str> {
        self.undo_inner(map, None)
    }

    /// Undo, also restoring the selection snapshot of a
    /// selection-session batch (or of a batch that moved the
    /// selection) into the live selection.
    pub fn undo_with(&mut self, map: &mut Map, selection: &mut Selection) -> Option<&str> {
        self.undo_inner(map, Some(selection))
    }

    fn undo_inner(&mut self, map: &mut Map, selection: Option<&mut Selection>) -> Option<&str> {
        let action = self.undo_stack.pop()?;
        if let Some(timestamp) = self.timestamps.pop() {
            self.redo_timestamps.push(timestamp);
        }
        if action.kind.is_no_selection() {
            self.changed = true;
        }
        action.apply(map, false, selection);
        self.note_dirty(&action, false);
        self.note_modified(&action);
        self.redo_stack.push(action);
        self.redo_stack.last().map(|action| action.label.as_str())
    }

    pub fn redo(&mut self, map: &mut Map) -> Option<&str> {
        self.redo_inner(map, None)
    }

    /// Redo counterpart of `undo_with`.
    pub fn redo_with(&mut self, map: &mut Map, selection: &mut Selection) -> Option<&str> {
        self.redo_inner(map, Some(selection))
    }

    fn redo_inner(&mut self, map: &mut Map, selection: Option<&mut Selection>) -> Option<&str> {
        let action = self.redo_stack.pop()?;
        if action.kind.is_no_selection() {
            self.changed = true;
        }
        action.apply(map, true, selection);
        self.note_dirty(&action, true);
        self.note_modified(&action);
        self.undo_stack.push(action);
        self.timestamps
            .push(self.redo_timestamps.pop().unwrap_or_else(unix_now));
        self.undo_stack.last().map(|action| action.label.as_str())
    }

    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    /// Label of the batch undo would revert, with the
    /// `generateLabels` fallback: a batch without its own label
    /// shows its kind's `createLabel` text.
    pub fn undo_label(&self) -> Option<&str> {
        self.undo_stack.last().map(|action| {
            if action.label.is_empty() {
                action.kind.label()
            } else {
                action.label.as_str()
            }
        })
    }

    pub fn redo_label(&self) -> Option<&str> {
        self.redo_stack.last().map(|action| {
            if action.label.is_empty() {
                action.kind.label()
            } else {
                action.label.as_str()
            }
        })
    }

    /// Number of actions in the queue, applied and undone alike
    /// (`ActionQueue::size`).
    pub fn len(&self) -> usize {
        self.undo_stack.len() + self.redo_stack.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Index of the current state in the history list: 0 is the
    /// freshly opened map, `n` is after the first `n` actions
    /// (`ActionQueue::getCurrentIndex`, the history window's
    /// selected row).
    pub fn current_index(&self) -> usize {
        self.undo_stack.len()
    }

    /// The history window's rows (`ActionsHistoryWindow`): row 0 is
    /// always "Open Map", then one row per action in queue order.
    /// `applied` is false for rows past the current index (undone
    /// actions waiting for redo).
    pub fn entries(&self) -> Vec<HistoryEntry> {
        let mut entries = vec![HistoryEntry {
            index: 0,
            kind: None,
            label: "Open Map".to_owned(),
            applied: true,
        }];
        let actions = self.undo_stack.iter().chain(self.redo_stack.iter().rev());
        for (offset, action) in actions.enumerate() {
            entries.push(HistoryEntry {
                index: offset + 1,
                kind: Some(action.kind),
                label: if action.label.is_empty() {
                    action.kind.label().to_owned()
                } else {
                    action.label.clone()
                },
                applied: offset < self.undo_stack.len(),
            });
        }
        entries
    }

    /// Moves to history row `index`, undoing or redoing as many
    /// steps as needed — `ActionsHistoryWindow::OnListSelected`.
    /// Returns the number of steps moved; out-of-range indices are
    /// clamped to the list, as a list selection always is.
    pub fn goto(&mut self, map: &mut Map, index: usize) -> usize {
        self.goto_inner(map, index, None)
    }

    /// `goto`, restoring selection snapshots along the way.
    pub fn goto_with(&mut self, map: &mut Map, index: usize, selection: &mut Selection) -> usize {
        self.goto_inner(map, index, Some(selection))
    }

    fn goto_inner(
        &mut self,
        map: &mut Map,
        index: usize,
        selection: Option<&mut Selection>,
    ) -> usize {
        let target = index.min(self.len());
        let current = self.current_index();
        if target > current {
            self.redo_steps_inner(map, target - current, selection)
        } else {
            self.undo_steps_inner(map, current - target, selection)
        }
    }

    /// `Editor::undo(count)`: undoes up to `count` actions.
    pub fn undo_steps(&mut self, map: &mut Map, count: usize) -> usize {
        self.undo_steps_inner(map, count, None)
    }

    /// `undo_steps`, restoring selection snapshots along the way.
    pub fn undo_steps_with(
        &mut self,
        map: &mut Map,
        count: usize,
        selection: &mut Selection,
    ) -> usize {
        self.undo_steps_inner(map, count, Some(selection))
    }

    fn undo_steps_inner(
        &mut self,
        map: &mut Map,
        count: usize,
        mut selection: Option<&mut Selection>,
    ) -> usize {
        let mut moved = 0;
        while moved < count && self.undo_inner(map, selection.as_deref_mut()).is_some() {
            moved += 1;
        }
        moved
    }

    /// `Editor::redo(count)`: redoes up to `count` actions.
    pub fn redo_steps(&mut self, map: &mut Map, count: usize) -> usize {
        self.redo_steps_inner(map, count, None)
    }

    /// `redo_steps`, restoring selection snapshots along the way.
    pub fn redo_steps_with(
        &mut self,
        map: &mut Map,
        count: usize,
        selection: &mut Selection,
    ) -> usize {
        self.redo_steps_inner(map, count, Some(selection))
    }

    fn redo_steps_inner(
        &mut self,
        map: &mut Map,
        count: usize,
        mut selection: Option<&mut Selection>,
    ) -> usize {
        let mut moved = 0;
        while moved < count && self.redo_inner(map, selection.as_deref_mut()).is_some() {
            moved += 1;
        }
        moved
    }

    /// `ActionQueue::hasChanges`: any non-selection batch in the
    /// queue, applied or undone.
    pub fn has_changes(&self) -> bool {
        self.undo_stack
            .iter()
            .chain(self.redo_stack.iter())
            .any(|action| !action.is_empty() && action.kind.is_no_selection())
    }

    /// Tiles touched by any queued action, applied or undone:
    /// the original marks a tile modified whenever a change is
    /// applied to it, in either direction (`Tile::modify` in
    /// `Change::undo`/`redo`), and only
    /// `Editor::clearModifiedTileState` (the Clear Modified Tiles
    /// menu item) clears it. Whole-map operations that bypass the
    /// history (borderize/randomize map) are not tracked here.
    pub fn modified_positions(&self) -> std::collections::BTreeSet<Position> {
        let mut positions: BTreeSet<Position> = self
            .undo_stack
            .iter()
            .chain(self.redo_stack.iter())
            .flat_map(|action| &action.changes)
            .filter(|change| change.before != change.after)
            .map(|change| change.position)
            .filter(|position| !self.modified_baseline.contains(position))
            .collect();
        positions.extend(&self.modified_since_clear);
        positions
    }

    /// Queues one batch's dirty list in the broadcast outbox,
    /// mirroring `NetworkedBatchAction::commit`/`undo`:
    /// `ACTION_SELECT` batches stay silent, everything else
    /// (including `ACTION_UNSELECT`) reports its changed tiles,
    /// identical before/after included. The owner is taken from
    /// the batch on commit/redo; undo broadcasts as owner 0, as
    /// the original never restores it there. A repeated position
    /// keeps its first slot with the later tile state, where the
    /// original's client list held both changes in order (the
    /// server list deduplicated by node anyway). `ACTION_REMOTE`
    /// batches fill `positions` but not `tiles`.
    fn note_dirty(&mut self, action: &Action, forward: bool) {
        if action.kind == ActionKind::Select {
            return;
        }
        let mut dirty = DirtyList {
            owner: if forward { action.owner } else { 0 },
            ..DirtyList::default()
        };
        for change in &action.changes {
            dirty.positions.insert(change.position);
            if action.kind == ActionKind::Remote {
                continue;
            }
            let tile = if forward {
                change.after.clone()
            } else {
                change.before.clone()
            };
            if let Some(slot) = dirty
                .tiles
                .iter_mut()
                .find(|(pos, _)| *pos == change.position)
            {
                slot.1 = tile;
            } else {
                dirty.tiles.push((change.position, tile));
            }
        }
        if !dirty.is_empty() {
            self.dirty.push(dirty);
        }
    }

    /// Drains the live-broadcast outbox: one dirty list per
    /// committed/undone/redone batch since the last drain, in
    /// order (`Editor::BroadcastNodes` per batch in the
    /// original).
    pub fn take_dirty(&mut self) -> Vec<DirtyList> {
        std::mem::take(&mut self.dirty)
    }

    fn note_modified(&mut self, action: &Action) {
        if self.modified_baseline.is_empty() {
            return;
        }
        for change in &action.changes {
            if change.before != change.after {
                self.modified_since_clear.insert(change.position);
            }
        }
    }

    /// `Editor::clearModifiedTileState` (Clear Modified State):
    /// every tile stops counting as modified, without touching
    /// the undo queue — undoing/redoing or pushing a new action
    /// afterwards marks the tiles it touches modified again, as
    /// `Change::undo`/`redo` call `Tile::modify` in the original.
    pub fn clear_modified_state(&mut self) {
        // Baseline = every position the queue currently touches
        // (not just the currently-modified ones, so clearing
        // twice does not resurrect the first clear's tiles).
        self.modified_baseline = self
            .undo_stack
            .iter()
            .chain(self.redo_stack.iter())
            .flat_map(|action| &action.changes)
            .filter(|change| change.before != change.after)
            .map(|change| change.position)
            .chain(self.modified_since_clear.iter().copied())
            .collect();
        self.modified_since_clear.clear();
    }

    /// `ActionQueue::clear`: the queue empties, but
    /// `memory_size` is not reset (cleared batches keep
    /// counting against `UNDO_MEM_SIZE`) and the map's changed
    /// flag is untouched (`clearActions` never clears it; the
    /// cleanup operations call `doChange` themselves).
    /// The queue object itself is replaced (`StartLiveServer`
    /// installs a `NetworkedActionQueue`, `CloseLiveServer`
    /// restores a plain one): undo/redo history and the stale
    /// memory count are gone, the map's changed flag (which
    /// lives on the map, not the queue) survives.
    pub fn replace_queue(&mut self) {
        let changed = self.changed;
        let (undo_size, undo_mem_bytes, group_actions) =
            (self.undo_size, self.undo_mem_bytes, self.group_actions);
        *self = Self::new();
        self.changed = changed;
        self.undo_size = undo_size;
        self.undo_mem_bytes = undo_mem_bytes;
        self.group_actions = group_actions;
    }

    pub fn clear(&mut self) {
        self.memory_size_stale = self.memory_size();
        self.undo_stack.clear();
        self.redo_stack.clear();
        self.timestamps.clear();
        self.redo_timestamps.clear();
        self.modified_baseline.clear();
        self.modified_since_clear.clear();
        self.dirty.clear();
    }
}

/// `HistoryListBox::OnMeasureItem`: every row is 24 px tall.
pub const HISTORY_ROW_HEIGHT: u32 = 24;
/// `HistoryListBox::OnDrawItem`: the 16x16 icon sits at (+4, +4)
/// and the label text at (+28, +3).
pub const HISTORY_ICON_X: u32 = 4;
pub const HISTORY_ICON_Y: u32 = 4;
pub const HISTORY_ICON_SIZE: u32 = 16;
pub const HISTORY_LABEL_X: u32 = 28;
pub const HISTORY_LABEL_Y: u32 = 3;

/// The icon `HistoryListBox::OnDrawItem` draws for one row: the
/// synthetic "Open Map" row uses the wx stock `wxART_FILE_OPEN`
/// bitmap (not in the repo, like the Standard toolbar's stock
/// art), action rows use their `artprovider` mini bitmap
/// (`wxART_LIST` branch of `getIconBitmap`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HistoryRowIcon {
    StockFileOpen,
    Art(&'static str),
}

/// One row of the actions-history list. `kind` is `None` only for
/// the synthetic first row, "Open Map" (the original draws the
/// file-open icon there instead of an action icon).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryEntry {
    pub index: usize,
    pub kind: Option<ActionKind>,
    pub label: String,
    pub applied: bool,
}

impl HistoryEntry {
    pub fn icon(&self) -> HistoryRowIcon {
        match self.kind {
            None => HistoryRowIcon::StockFileOpen,
            Some(kind) => HistoryRowIcon::Art(kind.art_id()),
        }
    }
}

fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs() as i64)
        .unwrap_or(0)
}

// ---------------------------------------------------------------------------
// Basic brushes: raw placement, erasing, flags and flood fill. The
// domain-heavy ground brush with autoborders lives in `ground`; walls,
// carpets, tables and doodads follow the same pattern in their modules.

pub fn paint_ground(map: &mut Map, positions: &[Position], item_id: u16) -> Action {
    let mut builder = ActionBuilder::new("Paint ground");
    for &position in positions {
        builder.tile_mut(map, position).ground = Some(Item::new(item_id));
    }
    builder.finish(map)
}

pub fn place_item(map: &mut Map, position: Position, item: Item) -> Action {
    let mut builder = ActionBuilder::new("Place item");
    builder.tile_mut(map, position).items.push(item);
    builder.finish(map)
}

/// Removes the topmost item, or the ground when no items remain. (Not
/// the eraser brush — that is `eraser_draw`/`eraser_undraw` below.)
pub fn erase_top(map: &mut Map, positions: &[Position]) -> Action {
    let mut builder = ActionBuilder::new("Erase").with_kind(ActionKind::Erase);
    for &position in positions {
        if !map.tiles.contains_key(&position) {
            continue;
        }
        let tile = builder.tile_mut(map, position);
        if tile.items.pop().is_none() {
            tile.ground = None;
        }
    }
    builder.finish(map)
}

/// The eraser settings the original reads from `g_settings` in
/// `EraserBrush::draw`/`undraw` (`eraser_brush.cpp`), plus the
/// automagic `Tile::cleanBorders` pass `Editor::drawInternal` runs
/// before either.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EraserOptions {
    /// `ERASER_LEAVE_UNIQUE` (default on): complex items survive,
    /// and in `draw` border items survive too.
    pub leave_unique: bool,
    /// `ERASER_KEEP_ZONES` (default off): `draw` keeps tile zones.
    pub keep_zones: bool,
    /// `ERASER_KEEP_MAP_FLAGS` (default off): `draw` keeps the
    /// tile's map flags (PZ/NoPvP/PvP/NoLogout and friends).
    pub keep_map_flags: bool,
    /// Automagic: strip leading border items before erasing (the
    /// caller re-borderizes the neighbourhood afterwards).
    pub clean_borders: bool,
}

impl Default for EraserOptions {
    fn default() -> Self {
        Self {
            leave_unique: true,
            keep_zones: false,
            keep_map_flags: false,
            clean_borders: false,
        }
    }
}

fn eraser_clean_borders(tile: &mut Tile, is_border: &dyn Fn(u16) -> bool) {
    let leading = tile
        .items
        .iter()
        .take_while(|item| is_border(item.id))
        .count();
    tile.items.drain(..leading);
}

/// `EraserBrush::draw`: removes every item except, when
/// `leave_unique`, complex and border items; clears zones and map
/// flags unless kept. The ground, house id, creatures and spawns
/// stay — that is what `eraser_undraw` is for. `is_border` resolves
/// `ItemType::isBorder` from the item database.
pub fn eraser_draw(
    map: &mut Map,
    positions: &[Position],
    options: EraserOptions,
    is_border: &dyn Fn(u16) -> bool,
) -> Action {
    let mut builder = ActionBuilder::new("Erase").with_kind(ActionKind::Erase);
    for &position in positions {
        if !map.tiles.contains_key(&position) {
            continue;
        }
        let tile = builder.tile_mut(map, position);
        if options.clean_borders {
            eraser_clean_borders(tile, is_border);
        }
        tile.items
            .retain(|item| options.leave_unique && (item.is_complex() || is_border(item.id)));
        if !tile.zones.is_empty() && !options.keep_zones {
            tile.zones.clear();
        }
        if !options.keep_map_flags {
            tile.flags = TileFlags::NONE;
        }
    }
    builder.finish(map)
}

/// `EraserBrush::undraw` ("Draw is undraw, undraw is super-undraw!"):
/// removes every item except complex ones when `leave_unique`
/// (border items are not spared), then the ground unless it is
/// complex and `leave_unique`. Zones and map flags stay.
pub fn eraser_undraw(
    map: &mut Map,
    positions: &[Position],
    options: EraserOptions,
    is_border: &dyn Fn(u16) -> bool,
) -> Action {
    let mut builder = ActionBuilder::new("Erase").with_kind(ActionKind::Erase);
    for &position in positions {
        if !map.tiles.contains_key(&position) {
            continue;
        }
        let tile = builder.tile_mut(map, position);
        if options.clean_borders {
            eraser_clean_borders(tile, is_border);
        }
        tile.items
            .retain(|item| options.leave_unique && item.is_complex());
        if let Some(ground) = &tile.ground {
            if !(options.leave_unique && ground.is_complex()) {
                tile.ground = None;
            }
        }
    }
    builder.finish(map)
}

pub fn clear_tiles(map: &mut Map, positions: &[Position]) -> Action {
    let mut builder = ActionBuilder::new("Clear tiles").with_kind(ActionKind::DeleteTiles);
    for &position in positions {
        builder.remove_tile(map, position);
    }
    builder.finish(map)
}

pub fn set_tile_flags(
    map: &mut Map,
    positions: &[Position],
    flags: TileFlags,
    enabled: bool,
) -> Action {
    let mut builder = ActionBuilder::new("Set tile flags");
    for &position in positions {
        let tile = builder.tile_mut(map, position);
        if enabled {
            tile.flags.insert(flags);
        } else {
            tile.flags.remove(flags);
        }
    }
    builder.finish(map)
}

/// Flood-fills contiguous tiles sharing the start tile's ground id.
/// `limit` bounds the work on huge maps; returns the applied action.
pub fn flood_fill_ground(map: &mut Map, start: Position, item_id: u16, limit: usize) -> Action {
    let target = map
        .tiles
        .get(&start)
        .and_then(|tile| tile.ground.as_ref().map(|ground| ground.id));
    if target == Some(item_id) {
        return Action::default();
    }

    let mut visited = BTreeSet::new();
    let mut queue = VecDeque::from([start]);
    let mut positions = Vec::new();
    while let Some(position) = queue.pop_front() {
        if positions.len() >= limit || !visited.insert(position) {
            continue;
        }
        let ground_id = map
            .tiles
            .get(&position)
            .and_then(|tile| tile.ground.as_ref().map(|ground| ground.id));
        if ground_id != target {
            continue;
        }
        positions.push(position);
        for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            queue.push_back(position.offset(dx, dy, 0));
        }
    }

    paint_ground(map, &positions, item_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map_with_ground() -> Map {
        let mut map = Map::default();
        for x in 100..103 {
            for y in 100..103 {
                map.tile_mut(Position::new(x, y, 7)).ground = Some(Item::new(4526));
            }
        }
        map
    }

    #[test]
    fn paint_undo_redo() {
        let mut map = map_with_ground();
        let mut history = History::new();
        let positions = [Position::new(100, 100, 7), Position::new(101, 100, 7)];
        history.push(paint_ground(&mut map, &positions, 103));
        assert_eq!(
            map.get_tile(positions[0])
                .unwrap()
                .ground
                .as_ref()
                .unwrap()
                .id,
            103
        );
        assert!(history.undo(&mut map).is_some());
        assert_eq!(
            map.get_tile(positions[0])
                .unwrap()
                .ground
                .as_ref()
                .unwrap()
                .id,
            4526
        );
        assert!(history.redo(&mut map).is_some());
        assert_eq!(
            map.get_tile(positions[0])
                .unwrap()
                .ground
                .as_ref()
                .unwrap()
                .id,
            103
        );
    }

    #[test]
    fn replace_queue_and_absorb_batch() {
        let mut map = map_with_ground();
        let a = Position::new(100, 100, 7);
        let b = Position::new(101, 100, 7);
        // One batch: draw + border sub-action absorb into one
        // undo step under the first kind/label.
        let mut batch = paint_ground(&mut map, &[a], 103);
        let mut sub = ActionBuilder::new("Borderize").with_kind(ActionKind::Borderize);
        sub.tile_mut(&mut map, b).ground = Some(Item::new(103));
        batch.absorb_batch(sub.finish(&map));
        assert_eq!(batch.kind, ActionKind::Draw);
        assert_eq!(batch.changes.len(), 2);
        let mut history = History::new();
        history.push(batch);
        assert_eq!(history.len(), 1);
        assert!(history.changed());
        // Queue replacement (live start/close) drops history
        // but keeps the changed flag.
        history.replace_queue();
        assert_eq!(history.len(), 0);
        assert!(!history.can_undo() && !history.can_redo());
        assert!(history.changed());
        assert_eq!(history.memory_size(), 0);
    }

    #[test]
    fn unchanged_tile_change_is_a_real_undo_step() {
        // Move to Tileset commits a deep copy of the selected tile
        // (`OnSelectMoveTo`): identical before/after, yet the batch
        // is not empty, enters the queue and undoes as a no-op.
        let mut map = map_with_ground();
        let position = Position::new(100, 100, 7);
        let mut builder = ActionBuilder::new(ActionKind::ChangeProperties.label())
            .with_kind(ActionKind::ChangeProperties);
        builder.record_unchanged_tile(&map, position);
        let action = builder.finish(&map);
        assert!(!action.is_empty());
        assert_eq!(action.changes.len(), 1);
        assert_eq!(action.changes[0].before, action.changes[0].after);
        let mut history = History::new();
        history.push(action);
        assert!(history.can_undo());
        assert_eq!(history.undo(&mut map), Some("Change Properties"));
        assert_eq!(
            map.get_tile(position).unwrap().ground.as_ref().unwrap().id,
            4526
        );
        assert!(history.can_redo());
    }

    #[test]
    fn history_entries_goto_and_kinds_match_original_window() {
        // Labels/icons from ActionQueue::createLabel and
        // HistoryListBox::getIconBitmap.
        assert_eq!(ActionKind::SwitchDoor.label(), "Switch Door");
        assert_eq!(
            ActionKind::ReplaceBuildingWalls.label(),
            "Replace Building Walls"
        );
        assert_eq!(ActionKind::Remote.label(), "");
        assert_eq!(ActionKind::LuaScript.icon(), "change");
        // Row geometry/icon source (OnMeasureItem/OnDrawItem):
        // 24 px rows, icon at (+4, +4), label at (+28, +3); the
        // "Open Map" row's icon is wx stock, not an action icon.
        assert_eq!(HISTORY_ROW_HEIGHT, 24);
        assert_eq!(
            (HISTORY_ICON_X, HISTORY_ICON_Y, HISTORY_ICON_SIZE),
            (4, 4, 16)
        );
        assert_eq!((HISTORY_LABEL_X, HISTORY_LABEL_Y), (28, 3));
        assert!(!ActionKind::Select.is_no_selection());
        assert!(ActionKind::Draw.is_no_selection());

        let mut map = map_with_ground();
        let start = map.clone();
        let mut history = History::new();
        // Empty queue: only the synthetic "Open Map" row, selected.
        assert_eq!(history.entries().len(), 1);
        assert_eq!(history.entries()[0].label, "Open Map");
        assert_eq!(history.entries()[0].icon(), HistoryRowIcon::StockFileOpen);
        assert_eq!(history.current_index(), 0);
        assert!(!history.has_changes());

        let a = Position::new(100, 100, 7);
        let b = Position::new(101, 100, 7);
        history.push(paint_ground(&mut map, &[a], 103));
        history.push(erase_top(&mut map, &[b]));
        let mut buffer = CopyBuffer::new();
        let mut one = Selection::new();
        one.insert(a);
        buffer.copy(&map, &one, 7, None);
        history.push(buffer.paste(&mut map, Position::new(500, 500, 7), false, None, None));
        assert_eq!(history.len(), 3);
        let end = map.clone();

        let entries = history.entries();
        assert_eq!(
            entries.iter().map(|e| e.label.as_str()).collect::<Vec<_>>(),
            ["Open Map", "Paint ground", "Erase", "Paste"]
        );
        assert_eq!(
            entries[1].icon(),
            HistoryRowIcon::Art(ActionKind::Draw.art_id())
        );
        assert_eq!(entries[1].kind, Some(ActionKind::Draw));
        assert_eq!(entries[2].kind, Some(ActionKind::Erase));
        assert_eq!(entries[3].kind, Some(ActionKind::PasteTiles));
        assert!(entries.iter().all(|e| e.applied));
        assert_eq!(history.current_index(), 3);
        assert!(history.has_changes());
        assert_eq!(history.undo_label(), Some("Paste"));
        assert_eq!(history.redo_label(), None);

        // Clicking "Open Map" undoes everything; rows past the
        // current index are the redo tail, in queue order.
        assert_eq!(history.goto(&mut map, 0), 3);
        assert_eq!(map, start);
        let entries = history.entries();
        assert!(entries[0].applied);
        assert!(entries[1..].iter().all(|e| !e.applied));
        assert_eq!(entries[3].label, "Paste");

        // Clicking a middle row redoes up to it only.
        assert_eq!(history.goto(&mut map, 1), 1);
        assert_eq!(map.get_tile(a).unwrap().ground.as_ref().unwrap().id, 103);
        assert!(map.get_tile(b).unwrap().ground.is_some());
        // Same row again: no movement. Past the end: clamped.
        assert_eq!(history.goto(&mut map, 1), 0);
        assert_eq!(history.goto(&mut map, 99), 2);
        assert_eq!(map, end);

        // A fresh action after undo drops the redo tail.
        assert_eq!(history.undo_steps(&mut map, 2), 2);
        history.push(paint_ground(&mut map, &[a], 4526));
        assert!(!history.can_redo());
        assert_eq!(history.len(), 2);

        history.clear();
        assert!(history.is_empty());
        assert_eq!(history.entries().len(), 1);
    }

    #[test]
    fn history_groups_same_kind_within_stacking_delay_and_trims() {
        let mut map = map_with_ground();
        let start = map.clone();
        let a = Position::new(100, 100, 7);
        let b = Position::new(101, 100, 7);
        let mut history = History::new();
        // Draw strokes pass stacking_delay=2: a second Draw batch a
        // second later merges, so one undo undoes both tiles.
        history.push_at(paint_ground(&mut map, &[a], 103), 2, 1000);
        history.push_at(paint_ground(&mut map, &[b], 103), 2, 1001);
        assert_eq!(history.len(), 1);
        // Repainting the same tile inside the group keeps the
        // earliest before-state.
        history.push_at(paint_ground(&mut map, &[a], 4526), 2, 1002);
        assert_eq!(history.len(), 1);
        assert!(history.undo(&mut map).is_some());
        assert_eq!(map, start);
        assert!(history.redo(&mut map).is_some());

        // Outside the window, or a different kind, no grouping.
        history.push_at(paint_ground(&mut map, &[a], 103), 2, 2000);
        assert_eq!(history.len(), 2);
        history.push_at(erase_top(&mut map, &[b]), 2, 2001);
        assert_eq!(history.len(), 3);
        // GROUP_ACTIONS off: never groups.
        let mut settings = Settings::new();
        settings.set_boolean(ConfigKey::GroupActions, false);
        history.configure(&settings);
        history.push_at(erase_top(&mut map, &[a]), 2, 2001);
        assert_eq!(history.len(), 4);

        // UNDO_SIZE trims the oldest batch (original: one trim when
        // the queue exceeds the limit before adding).
        let mut settings = Settings::new();
        settings.set_integer(ConfigKey::UndoSize, 2);
        settings.set_boolean(ConfigKey::GroupActions, false);
        let mut history = History::from_settings(&settings);
        for index in 0..5 {
            let position = Position::new(100 + index % 3, 100, 7);
            history.push_at(
                paint_ground(&mut map, &[position], 103 + index as u16),
                0,
                3000,
            );
        }
        assert_eq!(history.len(), 3);

        // UNDO_MEM_SIZE trims by approximate bytes.
        let mut settings = Settings::new();
        settings.set_integer(ConfigKey::UndoMemSize, 0);
        settings.set_boolean(ConfigKey::GroupActions, false);
        let mut history = History::from_settings(&settings);
        history.push_at(paint_ground(&mut map, &[a], 103), 0, 4000);
        assert_eq!(history.len(), 1);
        assert!(history.memory_size() > 0);
        history.push_at(paint_ground(&mut map, &[b], 103), 0, 4001);
        assert_eq!(history.len(), 1, "over the memory limit, oldest dropped");

        // `resetTimer` (mouse release) zeroes the last batch's
        // timestamp: the next same-kind batch a second later
        // does not group into it.
        let mut history = History::new();
        history.push_at(paint_ground(&mut map, &[a], 200), 2, 5000);
        history.reset_timer();
        history.push_at(paint_ground(&mut map, &[b], 201), 2, 5001);
        assert_eq!(history.len(), 2, "reset timer ends grouping");

        // Drawing and erasing the same tile inside one group
        // leaves a non-empty batch (both actions in the
        // original), so `hasChanges` still counts it.
        let mut map = map_with_ground();
        let mut history = History::new();
        history.push_at(paint_ground(&mut map, &[a], 103), 2, 6000);
        history.push_at(paint_ground(&mut map, &[a], 4526), 2, 6001);
        assert_eq!(history.len(), 1);
        assert!(history.has_changes());
        assert!(history.undo(&mut map).is_some());
        assert_eq!(
            map.tiles[&a].ground.as_ref().unwrap().id,
            4526,
            "merged revert undoes as a no-op"
        );
    }

    #[test]
    fn history_changed_flag_matches_map_has_changed() {
        let mut map = map_with_ground();
        let a = Position::new(100, 100, 7);
        let mut history = History::new();
        assert!(!history.changed());
        assert!(!history.editor_has_changes(0));

        // Selection batches never mark the map changed.
        let mut selection = Selection::new();
        let session = SelectionSession::start(&selection, ActionKind::Select);
        selection.insert(a);
        history.push(session.finish(&selection));
        assert!(!history.changed(), "select does not doChange");
        let session = SelectionSession::start(&selection, ActionKind::Unselect);
        selection.clear();
        history.push(session.finish(&selection));
        assert!(!history.changed(), "unselect does not doChange");

        // A draw batch does; saving clears; undoing back to the
        // saved state marks it again (`ActionQueue::undo`
        // doChanges), as does redo.
        history.push(paint_ground(&mut map, &[a], 103));
        assert!(history.changed());
        assert!(history.clear_changed());
        assert!(!history.changed());
        assert!(history.undo(&mut map).is_some());
        assert!(history.changed(), "undo doChanges");
        assert!(history.clear_changed());
        // Undo the unselect/select batches: still no doChange.
        assert!(history.undo_with(&mut map, &mut selection).is_some());
        assert!(history.undo_with(&mut map, &mut selection).is_some());
        assert!(!history.changed(), "selection undo does not doChange");
        assert!(history.goto_with(&mut map, 3, &mut selection) == 3);
        assert!(history.changed(), "redo of the draw doChanges");

        // A remote batch marks changed even though it never
        // enters the queue; an empty batch does not.
        let mut history = History::new();
        history.push(Action::default());
        assert!(!history.changed(), "empty batch dropped first");
        let mut remote = paint_ground(&mut map, &[a], 4526);
        remote.kind = ActionKind::Remote;
        history.push(remote);
        assert!(history.changed(), "remote addBatch doChanges");
        assert!(history.is_empty(), "remote batch not queued");
        // `Editor::hasChanges`: changed but no tiles and an
        // empty queue does not query saving.
        assert!(!history.editor_has_changes(0));
        assert!(history.editor_has_changes(1));

        // `clear` keeps both the changed flag and the memory
        // accounting (`ActionQueue::clear` resets neither).
        let mut history = History::new();
        history.push(paint_ground(&mut map, &[a], 103));
        let memory = history.memory_size();
        assert!(memory > 0);
        history.clear();
        assert!(history.is_empty());
        assert!(history.changed(), "clearActions keeps hasChanged");
        assert_eq!(history.memory_size(), memory, "stale memory_size");
        history.push(paint_ground(&mut map, &[a], 4526));
        assert!(history.memory_size() > memory);
    }

    #[test]
    fn sync_creature_selection_flags_mirrors_selection() {
        use rme_core::{SpawnArea, SpawnedCreature};
        let creature = |name: &str, x: i32| SpawnedCreature {
            name: name.to_owned(),
            x,
            z: 7,
            ..SpawnedCreature::default()
        };
        let mut map = Map::default();
        map.monster_spawns.push(SpawnArea {
            center: Position::new(100, 100, 7),
            radius: 2,
            creatures: vec![creature("Rat", 0), creature("Snake", 1)],
            ..Default::default()
        });
        map.npc_spawns.push(SpawnArea {
            center: Position::new(100, 100, 7),
            radius: 2,
            creatures: vec![creature("Cipfried", 0)],
            ..Default::default()
        });

        // Entity selection flags only the named creature.
        let mut selection = Selection::new();
        selection.add_entity(
            Position::new(101, 100, 7),
            SelectedEntity::Monster {
                area: 0,
                creature: 1,
            },
        );
        selection.sync_creature_selection_flags(&mut map);
        assert!(!map.monster_spawns[0].creatures[0].is_selected());
        assert!(map.monster_spawns[0].creatures[1].is_selected());
        assert!(!map.npc_spawns[0].creatures[0].is_selected());
        assert!(!map.monster_spawns[0].is_selected());
        assert!(!map.npc_spawns[0].is_selected());

        // Entity selection of a spawn centre flags only that
        // spawn (Selection::add(tile, spawnMonster)).
        let mut selection = Selection::new();
        selection.add_entity(Position::new(100, 100, 7), SelectedEntity::MonsterSpawn(0));
        selection.sync_creature_selection_flags(&mut map);
        assert!(map.monster_spawns[0].is_selected());
        assert!(!map.npc_spawns[0].is_selected());

        // Whole-tile selection (Tile::select) flags every creature
        // landing on the tile, monster and NPC alike, and both
        // spawn centres on it.
        let mut selection = Selection::new();
        selection.insert(Position::new(100, 100, 7));
        selection.sync_creature_selection_flags(&mut map);
        assert!(map.monster_spawns[0].creatures[0].is_selected());
        assert!(!map.monster_spawns[0].creatures[1].is_selected());
        assert!(map.npc_spawns[0].creatures[0].is_selected());
        assert!(map.monster_spawns[0].is_selected());
        assert!(map.npc_spawns[0].is_selected());
    }

    #[test]
    fn sync_item_selection_flags_mirrors_selection() {
        let mut map = Map::default();
        let position = Position::new(100, 100, 7);
        let tile = map.tile_mut(position);
        tile.ground = Some(Item::new(103));
        let mut bag = Item::new(1988);
        bag.children.push(Item::new(2160));
        tile.items = vec![bag, Item::new(2148)];

        // Entity selection flags only the named item; ground and
        // container contents stay unflagged (Tile::select does not
        // descend into containers either).
        let mut selection = Selection::new();
        selection.add_entity(position, SelectedEntity::Item(1));
        selection.sync_selection_flags(&mut map);
        let tile = &map.tiles[&position];
        assert!(!tile.ground.as_ref().unwrap().is_selected());
        assert!(!tile.items[0].is_selected());
        assert!(!tile.items[0].children[0].is_selected());
        assert!(tile.items[1].is_selected());

        // Whole-tile selection flags ground and every item, and
        // clearing the selection clears the flags again.
        let mut selection = Selection::new();
        selection.insert(position);
        selection.sync_selection_flags(&mut map);
        let tile = &map.tiles[&position];
        assert!(tile.ground.as_ref().unwrap().is_selected());
        assert!(tile.items.iter().all(|item| item.is_selected()));
        assert!(!tile.items[0].children[0].is_selected());
        Selection::new().sync_selection_flags(&mut map);
        let tile = &map.tiles[&position];
        assert!(!tile.ground.as_ref().unwrap().is_selected());
        assert!(tile.items.iter().all(|item| !item.is_selected()));
    }

    #[test]
    fn selection_sessions_are_undoable_batches() {
        let mut map = map_with_ground();
        let a = Position::new(100, 100, 7);
        let b = Position::new(101, 100, 7);
        let mut selection = Selection::new();
        let mut history = History::new();
        // Grouping off: each session is its own batch here.
        let mut settings = Settings::new();
        settings.set_boolean(ConfigKey::GroupActions, false);
        history.configure(&settings);

        // Plain click shape: clear, commit, add — one Select batch.
        selection.insert(a);
        let mut session = SelectionSession::start(&selection, ActionKind::Select);
        selection.clear();
        session.commit(&selection);
        selection.add_entity(b, SelectedEntity::Ground);
        session.finish_into(&selection, &mut history);
        assert_eq!(history.len(), 1);
        assert_eq!(history.entries()[1].label, "Select");
        assert_eq!(history.entries()[1].kind, Some(ActionKind::Select));
        // Selection-only batches never mark the map changed.
        assert!(!history.has_changes());
        assert!(history.modified_positions().is_empty());

        // Bare clear is an Unselect batch.
        let session = SelectionSession::start(&selection, ActionKind::Unselect);
        selection.clear();
        session.finish_into(&selection, &mut history);
        assert_eq!(history.len(), 2);
        assert_eq!(history.entries()[2].label, "Unselect");

        // Undo walks the selection back, redo forward; the map is
        // untouched throughout.
        let untouched = map.clone();
        assert_eq!(
            history.undo_with(&mut map, &mut selection),
            Some("Unselect")
        );
        assert!(selection.is_entity_selected(b, SelectedEntity::Ground));
        assert_eq!(history.undo_with(&mut map, &mut selection), Some("Select"));
        assert!(selection.is_whole_tile(a) && selection.len() == 1);
        assert_eq!(map, untouched);
        assert_eq!(history.goto_with(&mut map, 2, &mut selection), 2);
        assert!(selection.is_empty());

        // A session that changes nothing, and an internal session,
        // leave no batch.
        let session = SelectionSession::start(&selection, ActionKind::Select);
        session.finish_into(&selection, &mut history);
        let session = SelectionSession::start_internal();
        assert!(session.is_internal());
        selection.insert(a);
        session.finish_into(&selection, &mut history);
        assert_eq!(history.len(), 2);

        // Rapid same-kind sessions merge under GROUP_ACTIONS
        // (stacking delay 2), keeping the earliest before-state.
        let mut history = History::new();
        let mut selection = Selection::new();
        let session = SelectionSession::start(&selection, ActionKind::Select);
        selection.insert(a);
        history.push_at(session.finish(&selection), 2, 1000);
        let session = SelectionSession::start(&selection, ActionKind::Select);
        selection.insert(b);
        history.push_at(session.finish(&selection), 2, 1001);
        assert_eq!(history.len(), 1);
        assert!(history.undo_with(&mut map, &mut selection).is_some());
        assert!(selection.is_empty());
        assert!(history.redo_with(&mut map, &mut selection).is_some());
        assert_eq!(selection.len(), 2);

        // A builder batch that also moves the selection restores
        // both together.
        let mut builder = ActionBuilder::new("Move").with_kind(ActionKind::Move);
        builder.record_selection(&selection);
        builder.tile_mut(&mut map, a).ground = Some(Item::new(103));
        selection.clear();
        selection.insert(b);
        history.push(builder.finish_with_selection(&map, &selection));
        assert!(history.undo_with(&mut map, &mut selection).is_some());
        assert_eq!(selection.len(), 2);
        assert_eq!(map.tiles[&a].ground.as_ref().unwrap().id, 4526);
    }

    #[test]
    fn selection_border_ground_empty_tile_and_sentinel_bounds() {
        // Ground + two leading borders + a plain item on top:
        // ids 4661/4662 are borders, 2148 is not.
        let mut map = Map::default();
        let position = Position::new(100, 100, 7);
        let tile = map.tile_mut(position);
        tile.ground = Some(Item::new(103));
        tile.items = vec![Item::new(4661), Item::new(4662), Item::new(2148)];
        let is_border = |id: u16| matches!(id, 4661 | 4662);

        // Adding the top border under BORDER_IS_GROUND drags the
        // ground and the whole leading border run along.
        let mut selection = Selection::new();
        selection.add_entity_with_borders(
            &map,
            position,
            SelectedEntity::Item(1),
            true,
            &is_border,
        );
        for entity in [
            SelectedEntity::Ground,
            SelectedEntity::Item(0),
            SelectedEntity::Item(1),
        ] {
            assert!(selection.is_entity_selected(position, entity));
        }
        assert!(!selection.is_entity_selected(position, SelectedEntity::Item(2)));

        // Adding an already-selected border returns early: the
        // ground is not dragged in after the fact.
        let mut selection = Selection::new();
        selection.add_entity(position, SelectedEntity::Item(0));
        selection.add_entity_with_borders(
            &map,
            position,
            SelectedEntity::Item(0),
            true,
            &is_border,
        );
        assert!(!selection.is_entity_selected(position, SelectedEntity::Ground));

        // Without BORDER_IS_GROUND a border selects alone, and a
        // non-border item never drags the ground.
        let mut selection = Selection::new();
        selection.add_entity_with_borders(
            &map,
            position,
            SelectedEntity::Item(1),
            false,
            &is_border,
        );
        selection.add_entity_with_borders(
            &map,
            position,
            SelectedEntity::Item(2),
            true,
            &is_border,
        );
        assert!(!selection.is_entity_selected(position, SelectedEntity::Ground));

        // Removing a border deselects ground + leading run even
        // when the border itself was not selected; the plain item
        // stays. From a whole-tile selection the rest survives.
        let mut selection = Selection::new();
        selection.add_entity(position, SelectedEntity::Ground);
        selection.add_entity(position, SelectedEntity::Item(2));
        selection.remove_entity_with_borders(
            &map,
            position,
            SelectedEntity::Item(0),
            true,
            &is_border,
        );
        assert!(!selection.is_entity_selected(position, SelectedEntity::Ground));
        assert!(selection.is_entity_selected(position, SelectedEntity::Item(2)));
        let mut selection = Selection::new();
        selection.insert(position);
        assert!(!selection.toggle_entity_with_borders(
            &map,
            position,
            SelectedEntity::Item(1),
            true,
            &is_border,
        ));
        assert!(!selection.is_entity_selected(position, SelectedEntity::Ground));
        assert!(!selection.is_entity_selected(position, SelectedEntity::Item(0)));
        assert!(selection.is_entity_selected(position, SelectedEntity::Item(2)));

        // An existing but empty tile has nothing Tile::select
        // would take; a spawn centre or a creature landing there
        // counts (Tile::size).
        let empty = Position::new(200, 200, 7);
        map.tile_mut(empty);
        assert!(!Selection::has_selectable_entities(&map, empty));
        assert!(Selection::has_selectable_entities(&map, position));
        map.monster_spawns.push(rme_core::SpawnArea {
            center: Position::new(300, 300, 7),
            radius: 1,
            creatures: vec![rme_core::SpawnedCreature {
                name: "Rat".to_owned(),
                x: 1,
                z: 7,
                ..rme_core::SpawnedCreature::default()
            }],
            ..rme_core::SpawnArea::default()
        });
        assert!(Selection::has_selectable_entities(
            &map,
            Position::new(300, 300, 7)
        ));
        assert!(Selection::has_selectable_entities(
            &map,
            Position::new(301, 300, 7)
        ));

        // Sentinel clamping: beyond (0x10000, 0x10000, 0x10) the
        // min sticks, below (0, 0, 0) the max sticks.
        let mut selection = Selection::new();
        selection.insert(Position::new(70_000, -5, 20));
        assert_eq!(
            selection.min_position(),
            Some(Position::new(0x10000, -5, 0x10))
        );
        assert_eq!(selection.max_position(), Some(Position::new(70_000, 0, 20)));
        assert_eq!(Selection::new().min_position(), None);
        assert_eq!(Selection::new().max_position(), None);
    }

    #[test]
    fn clear_modified_state_keeps_history_and_remodifies_on_touch() {
        let mut map = map_with_ground();
        let a = Position::new(100, 100, 7);
        let b = Position::new(101, 100, 7);
        let mut history = History::new();
        history.push(paint_ground(&mut map, &[a], 103));
        assert_eq!(history.modified_positions(), BTreeSet::from([a]));
        // Clear Modified State: flag cleared, undo queue intact.
        // Clearing twice must not resurrect the tile.
        history.clear_modified_state();
        history.clear_modified_state();
        assert!(history.modified_positions().is_empty());
        assert!(history.can_undo());
        // A new action marks only its own tiles.
        history.push(erase_top(&mut map, &[b]));
        assert_eq!(history.modified_positions(), BTreeSet::from([b]));
        // Undoing the pre-clear action re-marks its tile.
        assert!(history.undo(&mut map).is_some());
        assert!(history.undo(&mut map).is_some());
        assert_eq!(history.modified_positions(), BTreeSet::from([a, b]));
        history.clear();
        assert!(history.modified_positions().is_empty());
    }

    #[test]
    fn flood_fill_stays_inside_region() {
        let mut map = map_with_ground();
        let action = flood_fill_ground(&mut map, Position::new(101, 101, 7), 103, 1000);
        assert_eq!(action.changes.len(), 9);
        assert!(map
            .tiles
            .values()
            .all(|tile| tile.ground.as_ref().unwrap().id == 103));
    }

    #[test]
    fn erase_top_then_ground_and_copybuffer() {
        let mut map = map_with_ground();
        let position = Position::new(100, 100, 7);
        place_item(&mut map, position, Item::new(1988));

        let mut selection = Selection::new();
        selection.select_rectangle(position, Position::new(101, 101, 7));
        assert_eq!(selection.len(), 4);
        let mut buffer = CopyBuffer::new();
        buffer.copy(&map, &selection, 7, None);
        buffer.paste(&mut map, Position::new(200, 200, 7), false, None, None);
        assert_eq!(
            map.get_tile(Position::new(200, 200, 7))
                .unwrap()
                .items
                .len(),
            1
        );

        erase_top(&mut map, &[position]);
        assert!(map.get_tile(position).unwrap().items.is_empty());
        assert!(map.get_tile(position).unwrap().ground.is_some());
        erase_top(&mut map, &[position]);
        assert!(map.get_tile(position).unwrap().ground.is_none());
    }
    #[test]
    fn eraser_draw_and_undraw_match_original() {
        // `EraserBrush::draw`/`undraw` (eraser_brush.cpp): draw
        // clears items/zones/map flags but spares complex + border
        // items under ERASER_LEAVE_UNIQUE and never touches the
        // ground; undraw also takes border items and the ground,
        // sparing only complex ones, and leaves zones/flags.
        use rme_core::ItemAttribute;
        let position = Position::new(100, 100, 7);
        let is_border = |id: u16| id == 6299;
        let build = || {
            let mut map = Map::default();
            let mut unique = Item::new(1988);
            unique.attributes.push(ItemAttribute::UniqueId(7));
            let tile = map.tiles.entry(position).or_default();
            tile.ground = Some(Item::new(103));
            tile.items = vec![Item::new(6299), Item::new(2000), unique];
            tile.flags = TileFlags::PROTECTION_ZONE;
            tile.zones.insert(3);
            map
        };
        let ids = |map: &Map| {
            map.get_tile(position)
                .unwrap()
                .items
                .iter()
                .map(|item| item.id)
                .collect::<Vec<_>>()
        };

        // Draw, defaults: border + unique survive, zones/flags go.
        let mut map = build();
        eraser_draw(&mut map, &[position], EraserOptions::default(), &is_border);
        assert_eq!(ids(&map), [6299, 1988]);
        let tile = map.get_tile(position).unwrap();
        assert!(tile.ground.is_some() && tile.zones.is_empty());
        assert_eq!(tile.flags, TileFlags::NONE);

        // Draw keeping zones/flags, not leaving unique: all items go.
        let mut map = build();
        eraser_draw(
            &mut map,
            &[position],
            EraserOptions {
                leave_unique: false,
                keep_zones: true,
                keep_map_flags: true,
                clean_borders: false,
            },
            &is_border,
        );
        assert!(ids(&map).is_empty());
        let tile = map.get_tile(position).unwrap();
        assert_eq!(tile.zones.len(), 1);
        assert_eq!(tile.flags, TileFlags::PROTECTION_ZONE);

        // Automagic cleanBorders strips the leading border first,
        // even though leave_unique would have spared it.
        let mut map = build();
        eraser_draw(
            &mut map,
            &[position],
            EraserOptions {
                clean_borders: true,
                ..EraserOptions::default()
            },
            &is_border,
        );
        assert_eq!(ids(&map), [1988]);

        // Undraw: border goes, unique stays, ground goes,
        // zones/flags stay.
        let mut map = build();
        eraser_undraw(&mut map, &[position], EraserOptions::default(), &is_border);
        assert_eq!(ids(&map), [1988]);
        let tile = map.get_tile(position).unwrap();
        assert!(tile.ground.is_none());
        assert_eq!(tile.zones.len(), 1);
        assert_eq!(tile.flags, TileFlags::PROTECTION_ZONE);

        // Undraw spares a complex ground under leave_unique, and
        // takes it (and the unique item) without.
        let mut map = build();
        map.tiles
            .get_mut(&position)
            .unwrap()
            .ground
            .as_mut()
            .unwrap()
            .attributes
            .push(ItemAttribute::ActionId(1));
        eraser_undraw(&mut map, &[position], EraserOptions::default(), &is_border);
        assert!(map.get_tile(position).unwrap().ground.is_some());
        eraser_undraw(
            &mut map,
            &[position],
            EraserOptions {
                leave_unique: false,
                ..EraserOptions::default()
            },
            &is_border,
        );
        assert!(ids(&map).is_empty());
        assert!(map.get_tile(position).unwrap().ground.is_none());

        // Missing tiles are skipped, not created.
        let mut map = Map::default();
        let action = eraser_draw(&mut map, &[position], EraserOptions::default(), &is_border);
        assert!(action.is_empty() && map.tiles.is_empty());
    }

    #[test]
    fn dirty_list_tracks_push_undo_redo_and_remote_owner() {
        // `NetworkedBatchAction`: commit/undo/redo fill a
        // DirtyList, ACTION_SELECT stays silent, ACTION_UNSELECT
        // does not (original quirk), remote batches broadcast
        // with their owner but never enter the queue.
        let mut map = map_with_ground();
        let mut history = History::new();
        let a = Position::new(100, 100, 7);
        let b = Position::new(101, 100, 7);

        history.push(paint_ground(&mut map, &[a], 103));
        let dirty = history.take_dirty().pop().unwrap();
        assert_eq!(dirty.owner, 0);
        assert_eq!(dirty.positions, BTreeSet::from([a]));
        assert_eq!(dirty.tiles.len(), 1);
        assert_eq!(
            dirty.tiles[0]
                .1
                .as_ref()
                .unwrap()
                .ground
                .as_ref()
                .unwrap()
                .id,
            103
        );
        assert!(history.take_dirty().is_empty());

        // Selection session: silent. Unselect session: reported
        // (no tile changes, so the list itself stays empty, but a
        // following draw batch still merges into the same drain).
        let mut selection = Selection::new();
        let session = SelectionSession::start(&selection, ActionKind::Select);
        selection.insert(a);
        session.finish_into(&selection, &mut history);
        assert!(history.take_dirty().is_empty());

        // Remote batch: applied by the caller, owner recorded,
        // queue untouched.
        let mut remote = paint_ground(&mut map, &[b], 103);
        remote.kind = ActionKind::Remote;
        remote.owner = 4;
        let queued = history.len();
        history.push(remote);
        assert_eq!(history.len(), queued);
        let dirty = history.take_dirty().pop().unwrap();
        assert_eq!(dirty.owner, 4);
        assert_eq!(dirty.positions, BTreeSet::from([b]));
        assert!(dirty.tiles.is_empty());

        // Undo broadcasts the before-state with owner 0; redo the
        // after-state. (The selection batch undoes first, silent.)
        history.undo(&mut map);
        assert!(history.take_dirty().is_empty());
        history.undo(&mut map);
        let dirty = history.take_dirty().pop().unwrap();
        assert_eq!(dirty.owner, 0);
        assert_eq!(dirty.positions, BTreeSet::from([a]));
        assert_eq!(
            dirty.tiles[0]
                .1
                .as_ref()
                .unwrap()
                .ground
                .as_ref()
                .unwrap()
                .id,
            4526
        );
        history.redo(&mut map);
        let dirty = history.take_dirty().pop().unwrap();
        assert_eq!(dirty.positions, BTreeSet::from([a]));
        assert_eq!(
            dirty.tiles[0]
                .1
                .as_ref()
                .unwrap()
                .ground
                .as_ref()
                .unwrap()
                .id,
            103
        );

        // Two pushes before a drain stay two broadcasts, in
        // order, each with its own owner: merging them would
        // lose the first remote sender's owner exclusion.
        history.push(paint_ground(&mut map, &[a, b], 4526));
        let mut remote = paint_ground(&mut map, &[a], 103);
        remote.kind = ActionKind::Remote;
        remote.owner = 8;
        history.push(remote);
        let dirty = history.take_dirty();
        assert_eq!(dirty.len(), 2);
        assert_eq!(dirty[0].owner, 0);
        assert_eq!(dirty[0].positions, BTreeSet::from([a, b]));
        assert_eq!(dirty[1].owner, 8);
        assert_eq!(dirty[1].positions, BTreeSet::from([a]));
        // ACTION_REMOTE fills the server position list but not
        // the client change list.
        assert!(dirty[1].tiles.is_empty());

        // A change whose before/after tiles are identical is
        // still reported: AddPosition/AddChange are
        // unconditional in Action::commit.
        let tile = map.get_tile(a).cloned();
        history.push(Action {
            kind: ActionKind::ChangeProperties,
            changes: vec![TileChange {
                position: a,
                before: tile.clone(),
                after: tile,
            }],
            ..Action::default()
        });
        let dirty = history.take_dirty();
        assert_eq!(dirty.len(), 1);
        assert_eq!(dirty[0].positions, BTreeSet::from([a]));
        assert_eq!(dirty[0].tiles.len(), 1);
    }
}
