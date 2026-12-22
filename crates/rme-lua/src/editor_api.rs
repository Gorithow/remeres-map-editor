//! Editor-bound Lua APIs: ports of `lua_api_item.cpp`,
//! `lua_api_creature.cpp`, `lua_api_tile.cpp`, `lua_api_map.cpp`,
//! `lua_api_selection.cpp` and the headless core of
//! `lua_api_app.cpp` (transaction, storage, editor history).
//!
//! The C++ original reaches the current editor through globals
//! (`g_gui`, `g_items`, `g_monsters`, `g_brushes`). Here the same
//! state is an explicit [`LuaEditorContext`] shared with the caller:
//! Lua handles (`Item`, `Tile`, `Creature`, `Spawn`, `Map`,
//! `Selection`, `Editor`) are lightweight references into it — an
//! item by tile position + slot, a creature/spawn by position — so
//! mutations land on the live map exactly as pointer mutation did,
//! and a handle whose target vanished reads as the original's null
//! pointer did (empty/false/0, `"(invalid)"` tostring where the
//! original had one). `Item:clone()` is the one detached handle.
//!
//! GUI-only `app` surface (alert dialog, clipboard, camera, brush
//! selection, context menus, events, overlays, copy/cut/paste) is
//! recorded on the context for the GUI to drive: with a host
//! installed (`alert_host`) `app.alert` suspends the script
//! thread modally and `app.yield` suspends it for a frame;
//! headless defaults mirror a dismissed dialog (`alert` returns 1).
//! `Brush`/`Brushes` (`lua_api_brush.cpp`) resolve against a catalog
//! rebuilt from the context (built-in tools, materials, raw,
//! monster/NPC brushes); `Image` (`lua_api_image.cpp`) resolves
//! files/sprites through the context, `http` is standalone, and
//! `Dialog` (`lua_dialog.cpp`) registers its dialogs here for the
//! GUI to render. `tile:applyBrush` resolves ground/doodad/wall/door
//! brushes through the editor engines when they are supplied.
//!
//! Model deviations, forced by the Rust map model: creatures and
//! spawns share `SpawnArea` (a spawn removed via Lua takes its
//! creatures with it; `setCreature` on uncovered ground creates a
//! radius-1 spawn like the monster brush), and item/creature/spawn
//! selection is tracked on the context instead of on the objects.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Instant;

use mlua::{
    AnyUserData, Function, Lua, MetaMethod, MultiValue, Result, Table, UserData, UserDataFields,
    UserDataMethods, Value,
};
use rme_core::{Item, ItemAttribute, Map, NamedAttribute, Position, SpawnArea, SpawnedCreature};
use rme_data::sprites::SpriteStore;
use rme_data::{
    Appearances, CreatureDatabase, CreatureKind, DoorKind, ItemDatabase, MaterialsDatabase,
};
use rme_editor::{
    add_item_to_tile, create_item, Action, ActionKind, CarpetBrushes, DoodadBrushes,
    DoodadPaintOptions, GroundBrushes, History, MapLists, PaintMode, SelectedEntity, Selection,
    SelectionSession, TableBrushes, TileChange, WallBrushes,
};

use crate::api::LuaPosition;
use crate::table_helpers::sol_int;

/// `__RME_VERSION__` from `definitions.h` (4.0.0, no BETA/SNAPSHOT
/// define in this fork's build).
pub const RME_VERSION: &str = "4.0.0";

/// One registered `app.mapView` overlay
/// (`LuaOverlayManager::MapOverlay`): draw/hover callbacks run by
/// [`crate::overlay::collect_overlay_commands`] /
/// [`crate::overlay::update_overlay_hover`], sorted by
/// `(order, id)` for drawing.
#[derive(Clone, Default)]
pub struct LuaOverlay {
    pub enabled: bool,
    pub order: i32,
    /// Registration sequence: the original keeps overlays in a
    /// vector (erase + push-back on re-add) and hover runs in
    /// that order; drawing sorts by `(order, id)` instead.
    pub seq: u64,
    /// Stored as raw values: the original keeps any valid
    /// `ondraw`/`onhover` and errors when calling a non-function.
    pub ondraw: Option<Value>,
    pub onhover: Option<Value>,
}

/// One View-menu toggle for an overlay
/// (`LuaOverlayManager::MapOverlayShowItem`), registered with
/// `app.mapView.registerShow`; kept separate from the overlay
/// itself, as in the original, so removing and re-adding an
/// overlay inherits the toggle state.
#[derive(Clone)]
pub struct LuaOverlayShow {
    pub label: String,
    pub overlay_id: String,
    pub enabled: bool,
    pub ontoggle: Option<Value>,
}

struct Transaction {
    /// Tiles snapshotted by `markTileForUndo` at their first
    /// marked modification, in mark order. Only these tiles
    /// enter the commit's action / the rollback swap-back;
    /// every other mutation inside the transaction (item
    /// property setters, map metadata, selection) stays
    /// outside undo, as in the original.
    marked: Vec<(Position, rme_core::Tile)>,
    /// Map lists / selection at `begin`: our model keeps
    /// spawns and houses outside the tile, where the original
    /// swaps them with it (`updateTileMetadata`), so the
    /// commit carries their before/after like a tile change.
    lists_before: MapLists,
    selection_before: Selection,
}

/// One `app.alert` (`parseAlertOptions` + `getDialogStyle` /
/// `mapDialogResult`): the wx dialog's buttons are the fixed
/// OK/Cancel/Yes/No labels the style picks, never the custom
/// strings, and the result maps by wx id, not by position.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LuaAlert {
    pub title: String,
    pub message: String,
    pub buttons: Vec<String>,
}

impl LuaAlert {
    /// `(label, result)` per wx button, in dialog order.
    pub fn dialog_buttons(&self) -> Vec<(&'static str, i32)> {
        let lower: Vec<String> = self
            .buttons
            .iter()
            .map(|button| button.to_ascii_lowercase())
            .collect();
        match self.buttons.len() {
            1 => vec![("OK", 1)],
            2 if lower == ["yes", "no"] || lower == ["no", "yes"] => {
                vec![("Yes", 1), ("No", 2)]
            }
            2 => vec![("OK", 1), ("Cancel", 2)],
            _ => vec![("Yes", 1), ("No", 2), ("Cancel", 3)],
        }
    }

    /// Closing the dialog without a button (`wxID_CANCEL`,
    /// except the single-OK dialog, which closes as OK).
    pub fn close_result(&self) -> i32 {
        match self.buttons.len() {
            1 => 1,
            2 => 2,
            _ => 3,
        }
    }
}

/// `app.copy` / `app.cut` / `app.paste`, queued in call order
/// for the GUI to run as `GUI::DoCopy`/`DoCut`/`DoPaste`
/// after the script (the original runs them inline; the
/// selection-mode and editor guards live in those handlers).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LuaAppAction {
    Copy,
    Cut,
    Paste,
}

/// The editor state the Lua APIs operate on: the original's
/// `g_gui.GetCurrentEditor()` + `g_items`/`g_monsters`/`g_brushes`
/// globals, made explicit. Fill the databases/engines the caller
/// has; absent ones read as empty, as before client data loads.
pub struct LuaEditorContext {
    pub map: Option<Map>,
    pub map_name: String,
    pub filename: String,
    pub has_changed: bool,
    pub selection: Selection,
    pub history: History,
    pub items: ItemDatabase,
    pub monsters: CreatureDatabase,
    pub npcs: CreatureDatabase,
    pub materials: Option<MaterialsDatabase>,
    pub ground_brushes: Option<GroundBrushes>,
    pub wall_brushes: Option<WallBrushes>,
    pub doodad_brushes: Option<DoodadBrushes>,
    pub carpet_brushes: Option<CarpetBrushes>,
    pub table_brushes: Option<TableBrushes>,
    /// `DEFAULT_SPAWN_MONSTER_TIME` / `MONSTER_DEFAULT_WEIGHT`.
    /// `BORDER_IS_GROUND` (default on): selecting a border item
    /// through `Selection::add(tile, item)` also selects the
    /// ground, removing it deselects the ground.
    pub border_is_ground: bool,
    pub default_spawn_time: i32,
    pub monster_weight: u8,
    pub brush_name: Option<String>,
    /// `GUI::brush_size`, the radius-like size (0 = one tile).
    pub brush_size: i32,
    pub brush_shape_circle: bool,
    /// The current brush is a spawn brush: `GetBrushShape`
    /// then reads square whatever the stored shape is.
    pub spawn_brush_current: bool,
    pub brush_variation: i32,
    pub camera: Position,
    pub camera_dirty: bool,
    pub clipboard: String,
    pub clipboard_dirty: bool,
    /// `wxGetKeyState` for Ctrl/Shift/Alt, refreshed by the
    /// GUI each frame (`app.keyboard`).
    pub keyboard: (bool, bool, bool),
    /// A GUI host renders `app.alert` modally: the script
    /// suspends on it like a modal `Dialog:show`. Headless
    /// hosts leave this off and the alert returns 1.
    pub alert_host: bool,
    pub app_actions: Vec<LuaAppAction>,
    pub data_directory: String,
    /// `LuaScriptManager::getScriptsDirectory`, for `Image`'s
    /// absolute-path allowlist.
    pub scripts_directory: String,
    /// Client sprite store for `Image.fromSprite`/
    /// `fromItemSprite`; None until the GUI installs one.
    pub sprite_store: Option<SpriteStore>,
    /// Client appearances resolving the look (client) id
    /// `Image.fromSprite`/`fromItemSprite` receive to a sheet
    /// sprite id, like `GraphicManager::getSprite`'s
    /// `sprite_space` lookup; installed with the sprite store.
    /// Without it the id is taken as a sheet sprite id directly
    /// (headless store-only installs).
    pub appearances: Option<Appearances>,
    /// `ICON_BACKGROUND` grey replacing magenta in sprite
    /// images (`getWxImageBySpriteId`); default 0.
    pub icon_background: u8,
    /// `(title, message, buttons)` of every headless `app.alert`.
    pub alerts: Vec<(String, String, Vec<String>)>,
    /// Every `Dialog` scripts created (`lua_dialog`); the GUI
    /// renders the showing ones and prunes the rest.
    pub dialogs: Vec<crate::dialog::SharedDialog>,
    pub refresh_count: usize,
    pub copy_count: usize,
    pub cut_count: usize,
    pub paste_count: usize,
    pub context_menus: Vec<(String, Function)>,
    /// Event listeners by id (`LuaScriptManager::eventListeners`;
    /// ids increase, so iteration is registration order).
    pub events: BTreeMap<i32, (String, Function)>,
    pub overlays: BTreeMap<String, LuaOverlay>,
    pub overlay_shows: Vec<LuaOverlayShow>,
    pub next_overlay_seq: u64,
    /// `Brush::id_counter` + the id each catalog brush was
    /// constructed with, keyed as in the brush catalog. The
    /// counter never resets (`Brushes::clear` deletes the brushes,
    /// not the counter); see `clear_brush_ids`.
    brush_ids: BTreeMap<String, u32>,
    brush_id_counter: u32,
    next_event_id: i32,
    selection_session: Option<SelectionSession>,
    transaction: Option<Transaction>,
    started: Instant,
    roll_state: u32,
}

pub type SharedLuaEditorContext = Rc<RefCell<LuaEditorContext>>;

impl Default for LuaEditorContext {
    fn default() -> Self {
        Self::empty()
    }
}

impl LuaEditorContext {
    /// No map open: `app.hasMap()` is false, `app.map` is nil.
    pub fn empty() -> Self {
        Self {
            map: None,
            map_name: String::new(),
            filename: String::new(),
            has_changed: false,
            selection: Selection::new(),
            history: History::new(),
            items: ItemDatabase::new(),
            monsters: CreatureDatabase::new(CreatureKind::Monster),
            npcs: CreatureDatabase::new(CreatureKind::Npc),
            materials: None,
            ground_brushes: None,
            wall_brushes: None,
            doodad_brushes: None,
            carpet_brushes: None,
            table_brushes: None,
            border_is_ground: true,
            default_spawn_time: 60,
            monster_weight: 100,
            brush_name: None,
            brush_size: 0,
            brush_shape_circle: false,
            spawn_brush_current: false,
            brush_variation: 0,
            camera: Position::default(),
            camera_dirty: false,
            clipboard: String::new(),
            clipboard_dirty: false,
            keyboard: (false, false, false),
            alert_host: false,
            app_actions: Vec::new(),
            data_directory: String::new(),
            scripts_directory: String::new(),
            sprite_store: None,
            appearances: None,
            icon_background: 0,
            alerts: Vec::new(),
            dialogs: Vec::new(),
            refresh_count: 0,
            copy_count: 0,
            cut_count: 0,
            paste_count: 0,
            context_menus: Vec::new(),
            events: BTreeMap::new(),
            overlays: BTreeMap::new(),
            overlay_shows: Vec::new(),
            next_overlay_seq: 0,
            brush_ids: BTreeMap::new(),
            brush_id_counter: 0,
            next_event_id: 1,
            selection_session: None,
            transaction: None,
            started: Instant::now(),
            roll_state: 0x9E37_79B9,
        }
    }

    pub fn new(map: Map) -> Self {
        Self {
            map: Some(map),
            ..Self::empty()
        }
    }

    pub fn shared(self) -> SharedLuaEditorContext {
        Rc::new(RefCell::new(self))
    }

    /// `LuaScriptManager::clearAllCallbacks`: context-menu items,
    /// event listeners (ids restart at 1) and map overlays, run on
    /// every (re)discovery so autorun scripts re-register cleanly.
    pub fn clear_callbacks(&mut self) {
        self.context_menus.clear();
        self.events.clear();
        self.next_event_id = 1;
        self.overlays.clear();
        self.overlay_shows.clear();
    }

    /// `Brushes::clear` (data unload/reload): every brush is
    /// deleted and reconstructed on the next load, so the next
    /// catalog access assigns fresh ids — continuing the
    /// construction counter, which the original never resets.
    pub fn clear_brush_ids(&mut self) {
        self.brush_ids.clear();
    }

    fn mark_changed(&mut self) {
        self.has_changed = true;
    }

    /// `markTileForUndo`: snapshot the tile the first time a
    /// marked mutation touches it inside a transaction. A
    /// tile created inside the transaction snapshots as the
    /// empty tile it then is, so undo/rollback leave an empty
    /// tile behind instead of removing it.
    fn mark_tile_for_undo(&mut self, position: Position) {
        let Some(transaction) = &mut self.transaction else {
            return;
        };
        if transaction
            .marked
            .iter()
            .any(|(marked, _)| *marked == position)
        {
            return;
        }
        let snapshot = self
            .map
            .as_ref()
            .and_then(|map| map.tiles.get(&position).cloned())
            .unwrap_or_default();
        transaction.marked.push((position, snapshot));
    }

    /// Select one entity (`Item::select` / `Monster::select` /
    /// `SpawnMonster::select`): the original only sets the
    /// entity's flag, but here `Selection` is the source of truth
    /// the GUI mirrors into those flags every frame
    /// (`sync_selection_flags`), so the entity goes into the
    /// selection proper — a script-selected item/creature/spawn
    /// is then visible to copy/cut/delete and survives the
    /// sync back to the GUI. A whole-tile selection already
    /// covers it (`Selection::add_entity` no-ops there).
    fn select_entity(&mut self, position: Position, entity: SelectedEntity) {
        self.selection.add_entity(position, entity);
        self.sync_selection_flags();
    }

    /// Mirror the selection into the model `selected` flags, as
    /// the GUI does once per frame — scripts reading flags (or
    /// deep-copying tiles) mid-run see the current selection.
    fn sync_selection_flags(&mut self) {
        if let Some(map) = &mut self.map {
            self.selection.sync_selection_flags(map);
        }
    }

    /// Deselect one entity: a whole-tile selection first expands
    /// into its entity set (as Ctrl-click does), so the rest of
    /// the tile stays selected instead of the tile dropping out.
    fn deselect_entity(&mut self, position: Position, entity: SelectedEntity) {
        if self.selection.is_whole_tile(position) {
            match &self.map {
                Some(map) => self.selection.expand_whole_tile(map, position),
                None => self.selection.remove(position),
            }
        }
        self.selection.remove_entity(position, entity);
        self.sync_selection_flags();
    }
}

// ---------------------------------------------------------------------
// Item attribute helpers (the original's attribute map, typed here)

/// The typed/map subtype when present, else `fallback` — the
/// creation-stamped field (`ItemType::subtype_of`/`count_of`:
/// loaded 0, fresh type default), which no attribute carries.
fn item_subtype(item: &Item, fallback: u16) -> u16 {
    for attr in &item.attributes {
        match attr {
            ItemAttribute::Count(v) | ItemAttribute::RuneCharges(v) => return u16::from(*v),
            ItemAttribute::Charges(v) => return *v,
            ItemAttribute::AttributeMap(entries) => {
                for entry in entries {
                    if entry.key == b"subtype" {
                        if let rme_core::AttributeValue::Integer(v) = entry.value {
                            return v as u16;
                        }
                    }
                }
            }
            _ => {}
        }
    }
    item.legacy_subtype.map_or(fallback, u16::from)
}

fn set_item_subtype(item: &mut Item, subtype: u16) {
    item.legacy_subtype = None;
    item.attributes.retain(|attr| {
        !matches!(
            attr,
            ItemAttribute::Count(_) | ItemAttribute::RuneCharges(_) | ItemAttribute::Charges(_)
        )
    });
    if subtype <= 0xFF {
        item.attributes.push(ItemAttribute::Count(subtype as u8));
    } else {
        // `setAttribute("subtype", ...)` past the OTBM count byte.
        item.attributes
            .push(ItemAttribute::AttributeMap(vec![NamedAttribute {
                key: b"subtype".to_vec(),
                value: rme_core::AttributeValue::Integer(i32::from(subtype)),
            }]));
    }
}

fn set_u16_attr(
    item: &mut Item,
    value: u16,
    make: fn(u16) -> ItemAttribute,
    is: fn(&ItemAttribute) -> bool,
) {
    item.attributes.retain(|attr| !is(attr));
    if value != 0 {
        item.attributes.push(make(value));
    }
}

fn item_text(item: &Item, description: bool) -> String {
    item.attributes
        .iter()
        .find_map(|attr| match (attr, description) {
            (ItemAttribute::Text(bytes), false) | (ItemAttribute::Description(bytes), true) => {
                Some(String::from_utf8_lossy(bytes).into_owned())
            }
            _ => None,
        })
        .unwrap_or_default()
}

fn set_item_text(item: &mut Item, text: &str, description: bool) {
    item.attributes.retain(|attr| {
        !matches!(
            (attr, description),
            (ItemAttribute::Text(_), false) | (ItemAttribute::Description(_), true)
        )
    });
    if !text.is_empty() {
        item.attributes.push(if description {
            ItemAttribute::Description(text.as_bytes().to_vec())
        } else {
            ItemAttribute::Text(text.as_bytes().to_vec())
        });
    }
}

/// Where an item handle points inside its tile.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum ItemLoc {
    Ground,
    Index(usize),
}

fn tile_item(tile: &rme_core::Tile, loc: ItemLoc) -> Option<&Item> {
    match loc {
        ItemLoc::Ground => tile.ground.as_ref(),
        ItemLoc::Index(index) => tile.items.get(index),
    }
}

fn tile_item_mut(tile: &mut rme_core::Tile, loc: ItemLoc) -> Option<&mut Item> {
    match loc {
        ItemLoc::Ground => tile.ground.as_mut(),
        ItemLoc::Index(index) => tile.items.get_mut(index),
    }
}

fn creature_position(area: &SpawnArea, creature: &SpawnedCreature) -> Position {
    Position::new(
        area.center.x + creature.x,
        area.center.y + creature.y,
        creature.z,
    )
}

fn find_creature(map: &Map, position: Position) -> Option<&SpawnedCreature> {
    map.monster_spawns.iter().rev().find_map(|area| {
        area.creatures
            .iter()
            .rev()
            .find(|creature| creature_position(area, creature) == position)
    })
}

fn find_creature_mut(map: &mut Map, position: Position) -> Option<&mut SpawnedCreature> {
    for area in map.monster_spawns.iter_mut().rev() {
        let center = area.center;
        if let Some(creature) = area.creatures.iter_mut().rev().find(|creature| {
            creature_position(
                &SpawnArea {
                    center,
                    radius: 0,
                    creatures: Vec::new(),
                    ..Default::default()
                },
                creature,
            ) == position
        }) {
            return Some(creature);
        }
    }
    None
}

/// The `SelectedEntity` a Lua item handle names.
fn item_entity(loc: ItemLoc) -> SelectedEntity {
    match loc {
        ItemLoc::Ground => SelectedEntity::Ground,
        ItemLoc::Index(index) => SelectedEntity::Item(index),
    }
}

/// Indices of the creature `find_creature` resolves to (last
/// matching entry), as a selection entity.
fn creature_entity(map: &Map, position: Position) -> Option<SelectedEntity> {
    map.monster_spawns
        .iter()
        .enumerate()
        .rev()
        .find_map(|(area, spawn)| {
            spawn
                .creatures
                .iter()
                .enumerate()
                .rev()
                .find(|(_, creature)| creature_position(spawn, creature) == position)
                .map(|(creature, _)| SelectedEntity::Monster { area, creature })
        })
}

/// Index of the spawn centre `LuaSpawn` resolves to (first
/// matching area), as a selection entity.
fn spawn_entity(map: &Map, position: Position) -> Option<SelectedEntity> {
    map.monster_spawns
        .iter()
        .position(|area| area.center == position)
        .map(SelectedEntity::MonsterSpawn)
}

fn remove_creatures_at(map: &mut Map, position: Position) -> bool {
    let mut removed = false;
    for area in &mut map.monster_spawns {
        let center = area.center;
        let before = area.creatures.len();
        area.creatures.retain(|creature| {
            Position::new(center.x + creature.x, center.y + creature.y, creature.z) != position
        });
        removed |= area.creatures.len() != before;
    }
    removed
}

fn lua_error(message: impl Into<String>) -> mlua::Error {
    mlua::Error::RuntimeError(message.into())
}

/// A required sol2 `int` argument: a non-number matches no
/// overload and sol2 raises before the callee runs.
fn sol_int_arg(value: &Value) -> Result<i32> {
    sol_int(value).ok_or_else(|| {
        lua_error(
            "sol: no matching function call takes this number of arguments and the specified types",
        )
    })
}

/// A required sol2 `std::string` argument: numbers convert
/// through `lua_tolstring` (`lua_isstring` accepts them), other
/// types match no overload.
fn sol_string_arg(value: &Value) -> Result<String> {
    match value {
        Value::String(s) => Ok(s.to_str()?.to_owned()),
        Value::Integer(v) => Ok(v.to_string()),
        Value::Number(v) => Ok(if v.fract() == 0.0 && v.is_finite() {
            format!("{v:.1}")
        } else {
            v.to_string()
        }),
        _ => Err(lua_error(
            "sol: no matching function call takes this number of arguments and the specified types",
        )),
    }
}

fn require_u16(value: &Value, field: &str) -> Result<u16> {
    let value = sol_int_arg(value)?;
    if !(0..=65535).contains(&value) {
        return Err(lua_error(format!("{field} must be between 0 and 65535")));
    }
    Ok(value as u16)
}

// ---------------------------------------------------------------------
// Item handle (`lua_api_item.cpp`)

#[derive(Clone)]
pub(crate) struct LuaItem {
    ctx: SharedLuaEditorContext,
    position: Option<Position>,
    loc: ItemLoc,
    detached: Option<Rc<RefCell<Item>>>,
}

impl LuaItem {
    pub(crate) fn at(ctx: &SharedLuaEditorContext, position: Position, loc: ItemLoc) -> Self {
        Self {
            ctx: Rc::clone(ctx),
            position: Some(position),
            loc,
            detached: None,
        }
    }

    fn with<R>(&self, f: impl FnOnce(&LuaEditorContext, Option<&Item>) -> R) -> R {
        if let Some(detached) = &self.detached {
            let item = detached.borrow();
            return f(&self.ctx.borrow(), Some(&item));
        }
        let ctx = self.ctx.borrow();
        let item = self.position.and_then(|position| {
            ctx.map
                .as_ref()
                .and_then(|map| map.tiles.get(&position))
                .and_then(|tile| tile_item(tile, self.loc))
        });
        f(&ctx, item)
    }

    /// Every call site is a setter/mutation, so the map is marked
    /// changed (the original's `modify()`).
    fn with_mut<R>(&self, f: impl FnOnce(&ItemDatabase, Option<&mut Item>) -> R) -> R {
        if let Some(detached) = &self.detached {
            let mut item = detached.borrow_mut();
            let ctx = self.ctx.borrow();
            return f(&ctx.items, Some(&mut item));
        }
        let mut ctx = self.ctx.borrow_mut();
        let LuaEditorContext { map, items, .. } = &mut *ctx;
        let item = self.position.and_then(|position| {
            map.as_mut()
                .and_then(|map| map.tiles.get_mut(&position))
                .and_then(|tile| tile_item_mut(tile, self.loc))
        });
        let result = f(items, item);
        ctx.mark_changed();
        result
    }
}

macro_rules! item_type_bool {
    ($name:literal, $field:ident) => {
        (
            $name,
            (|item: &LuaItem| {
                item.with(|ctx, item| {
                    item.and_then(|item| ctx.items.get(item.id))
                        .is_some_and(|t| t.$field)
                })
            }) as fn(&LuaItem) -> bool,
        )
    };
}

impl UserData for LuaItem {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        fields.add_field_method_get("id", |_, this| {
            Ok(this.with(|_, item| item.map_or(0, |i| i.id)))
        });
        fields.add_field_method_get("clientId", |_, this| {
            Ok(this.with(|ctx, item| {
                item.and_then(|i| ctx.items.get(i.id))
                    .map_or(0, |t| t.client_id)
            }))
        });
        fields.add_field_method_get("name", |_, this| {
            Ok(this.with(|ctx, item| {
                item.and_then(|i| ctx.items.get(i.id))
                    .map_or_else(String::new, |t| t.name.clone())
            }))
        });
        fields.add_field_method_get("fullName", |_, this| {
            Ok(this.with(|ctx, item| {
                item.and_then(|i| ctx.items.get(i.id))
                    .map_or_else(String::new, |t| format!("{}{}", t.name, t.editor_suffix))
            }))
        });
        fields.add_field_method_get("count", |_, this| {
            Ok(this.with(|ctx, item| {
                item.map_or(1, |i| {
                    let t = ctx.items.get(i.id);
                    if t.is_some_and(|t| {
                        t.stackable || t.is_client_charged() || t.is_extra_charged()
                    }) {
                        i32::from(item_subtype(i, t.map_or(0, |t| t.subtype_of(i))))
                    } else {
                        1
                    }
                })
            }))
        });
        fields.add_field_method_set("count", |_, this, value: Value| {
            let value = require_u16(&value, "count")?;
            this.with_mut(|_, item| {
                if let Some(item) = item {
                    set_item_subtype(item, value);
                }
            });
            Ok(())
        });
        fields.add_field_method_get("subtype", |_, this| {
            Ok(this.with(|ctx, item| {
                item.map_or(0, |i| {
                    let item_type = ctx.items.get(i.id);
                    if item_type.is_some_and(|t| t.has_subtype()) {
                        i32::from(item_subtype(i, item_type.map_or(0, |t| t.subtype_of(i))))
                    } else {
                        0
                    }
                })
            }))
        });
        fields.add_field_method_set("subtype", |_, this, value: Value| {
            let value = require_u16(&value, "subtype")?;
            this.with_mut(|_, item| {
                if let Some(item) = item {
                    set_item_subtype(item, value);
                }
            });
            Ok(())
        });
        fields.add_field_method_get("actionId", |_, this| {
            Ok(this.with(|_, item| item.and_then(|i| i.action_id()).unwrap_or(0)))
        });
        fields.add_field_method_set("actionId", |_, this, value: Value| {
            let value = require_u16(&value, "actionId")?;
            this.with_mut(|_, item| {
                if let Some(item) = item {
                    set_u16_attr(item, value, ItemAttribute::ActionId, |a| {
                        matches!(a, ItemAttribute::ActionId(_))
                    });
                }
            });
            Ok(())
        });
        fields.add_field_method_get("uniqueId", |_, this| {
            Ok(this.with(|_, item| item.and_then(|i| i.unique_id()).unwrap_or(0)))
        });
        fields.add_field_method_set("uniqueId", |_, this, value: Value| {
            let value = require_u16(&value, "uniqueId")?;
            this.with_mut(|_, item| {
                if let Some(item) = item {
                    set_u16_attr(item, value, ItemAttribute::UniqueId, |a| {
                        matches!(a, ItemAttribute::UniqueId(_))
                    });
                }
            });
            Ok(())
        });
        fields.add_field_method_get("text", |_, this| {
            Ok(this.with(|_, item| item.map_or_else(String::new, |i| item_text(i, false))))
        });
        fields.add_field_method_set("text", |_, this, value: Value| {
            let value = sol_string_arg(&value)?;
            this.with_mut(|_, item| {
                if let Some(item) = item {
                    set_item_text(item, &value, false);
                }
            });
            Ok(())
        });
        fields.add_field_method_get("description", |_, this| {
            Ok(this.with(|_, item| item.map_or_else(String::new, |i| item_text(i, true))))
        });
        fields.add_field_method_set("description", |_, this, value: Value| {
            let value = sol_string_arg(&value)?;
            this.with_mut(|_, item| {
                if let Some(item) = item {
                    set_item_text(item, &value, true);
                }
            });
            Ok(())
        });
        fields.add_field_method_get("isSelected", |_, this| {
            // Attached: the selection (whole tile or this entity).
            // Detached (a clone): its own flag, as the original's.
            Ok(match this.position {
                Some(position) => this
                    .ctx
                    .borrow()
                    .selection
                    .is_entity_selected(position, item_entity(this.loc)),
                None => this.with(|_, item| item.is_some_and(|i| i.selected)),
            })
        });
        // Type checks. `isWall`/`isTable`/`isCarpet` come from the
        // brush engines (the original's `type.brush` classification);
        // `isBlocking` is `unpassable` (`hasProperty(BLOCKSOLID)`).
        for (name, get) in [
            item_type_bool!("isStackable", stackable),
            item_type_bool!("isMoveable", moveable),
            item_type_bool!("isPickupable", pickupable),
            item_type_bool!("isBlocking", unpassable),
            item_type_bool!("isBorder", is_border),
            item_type_bool!("isHangable", hangable),
            item_type_bool!("hasElevation", has_elevation),
        ] {
            fields.add_field_method_get(name, move |_, this| Ok(get(this)));
        }
        fields.add_field_method_get("isGroundTile", |_, this| {
            Ok(this.with(|ctx, item| {
                item.and_then(|i| ctx.items.get(i.id))
                    .is_some_and(|t| t.is_ground_tile())
            }))
        });
        fields.add_field_method_get("isWall", |_, this| {
            Ok(this.with(|ctx, item| {
                item.is_some_and(|i| {
                    ctx.items.get(i.id).is_some_and(|t| t.is_wall)
                        || ctx
                            .wall_brushes
                            .as_ref()
                            .is_some_and(|w| w.is_wall_item(i.id))
                })
            }))
        });
        fields.add_field_method_get("isDoor", |_, this| {
            Ok(this.with(|ctx, item| {
                item.and_then(|i| ctx.items.get(i.id))
                    .is_some_and(|t| t.is_door())
            }))
        });
        fields.add_field_method_get("isTable", |_, this| {
            Ok(this.with(|ctx, item| {
                item.is_some_and(|i| {
                    ctx.items.get(i.id).is_some_and(|t| t.is_table)
                        || ctx
                            .table_brushes
                            .as_ref()
                            .is_some_and(|t| t.is_table_item(i.id))
                })
            }))
        });
        fields.add_field_method_get("isCarpet", |_, this| {
            Ok(this.with(|ctx, item| {
                item.is_some_and(|i| {
                    ctx.items.get(i.id).is_some_and(|t| t.is_carpet)
                        || ctx
                            .carpet_brushes
                            .as_ref()
                            .is_some_and(|c| c.is_carpet_item(i.id))
                })
            }))
        });
        fields.add_field_method_get("isRoteable", |_, this| {
            Ok(this.with(|ctx, item| {
                item.and_then(|i| ctx.items.get(i.id))
                    .is_some_and(|t| t.rotate_to != 0)
            }))
        });
        fields.add_field_method_get("isFluidContainer", |_, this| {
            Ok(this.with(|ctx, item| {
                item.and_then(|i| ctx.items.get(i.id))
                    .is_some_and(|t| t.is_fluid_container())
            }))
        });
        fields.add_field_method_get("isSplash", |_, this| {
            Ok(this.with(|ctx, item| {
                item.and_then(|i| ctx.items.get(i.id))
                    .is_some_and(|t| t.is_splash())
            }))
        });
        fields.add_field_method_get("hasCharges", |_, this| {
            Ok(this.with(|ctx, item| {
                item.and_then(|i| ctx.items.get(i.id))
                    .is_some_and(|t| t.charges != 0)
            }))
        });
        fields.add_field_method_get("zOrder", |_, this| {
            Ok(this.with(|ctx, item| {
                item.and_then(|i| ctx.items.get(i.id))
                    .map_or(0, |t| t.always_on_top_order)
            }))
        });
    }

    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("select", |_, this, ()| {
            match this.position {
                Some(position) => this
                    .ctx
                    .borrow_mut()
                    .select_entity(position, item_entity(this.loc)),
                None => {
                    if let Some(detached) = &this.detached {
                        detached.borrow_mut().select();
                    }
                }
            }
            Ok(())
        });
        methods.add_method("deselect", |_, this, ()| {
            match this.position {
                Some(position) => this
                    .ctx
                    .borrow_mut()
                    .deselect_entity(position, item_entity(this.loc)),
                None => {
                    if let Some(detached) = &this.detached {
                        detached.borrow_mut().deselect();
                    }
                }
            }
            Ok(())
        });
        methods.add_method("clone", |lua, this, ()| {
            // `deepCopy` goes through `Item::Create(id, subtype)`:
            // id 0 and a known spriteless non-metaitem type yield
            // nullptr, which sol2 surfaces as nil. An unknown id
            // still copies.
            let item = this.with(|ctx, item| {
                let item = item?;
                if item.id == 0
                    || ctx
                        .items
                        .get(item.id)
                        .is_some_and(|t| t.id != 0 && !t.can_create())
                {
                    return None;
                }
                Some(item.clone())
            });
            match item {
                Some(item) => Ok(Value::UserData(lua.create_userdata(LuaItem {
                    ctx: Rc::clone(&this.ctx),
                    position: None,
                    loc: ItemLoc::Ground,
                    detached: Some(Rc::new(RefCell::new(item))),
                })?)),
                None => Ok(Value::Nil),
            }
        });
        methods.add_method("rotate", |_, this, ()| {
            this.with_mut(|items, item| {
                if let Some(item) = item {
                    if let Some(rotate_to) = items
                        .get(item.id)
                        .map(|t| t.rotate_to)
                        .filter(|id| *id != 0)
                    {
                        item.id = rotate_to;
                    }
                }
            });
            Ok(())
        });
        // The original registers these as usertype functions taking
        // an id (`item:getName(123)`); the self argument is ignored.
        // `g_items[int]` truncates to uint16_t.
        methods.add_method("getName", |_, this, id: Value| {
            Ok(this
                .ctx
                .borrow()
                .items
                .get(sol_int_arg(&id)? as u16)
                .map_or_else(String::new, |t| {
                    if t.id != 0 {
                        t.name.clone()
                    } else {
                        String::new()
                    }
                }))
        });
        methods.add_method("getDescription", |_, this, id: Value| {
            Ok(this
                .ctx
                .borrow()
                .items
                .get(sol_int_arg(&id)? as u16)
                .map_or_else(String::new, |t| {
                    if t.id != 0 {
                        t.description.clone()
                    } else {
                        String::new()
                    }
                }))
        });
        methods.add_meta_method(MetaMethod::ToString, |_, this, ()| {
            Ok(this.with(|ctx, item| {
                let (id, name) = item.map_or((0, String::new()), |i| {
                    (
                        i.id,
                        ctx.items
                            .get(i.id)
                            .map_or_else(String::new, |t| t.name.clone()),
                    )
                });
                format!("Item(id={id}, name=\"{name}\")")
            }))
        });
    }
}

/// `registerItem`'s `Items` namespace over the context database.
pub(crate) fn register_items(lua: &Lua, ctx: &SharedLuaEditorContext) -> Result<()> {
    let items = lua.create_table()?;
    let c = Rc::clone(ctx);
    items.set(
        "get",
        lua.create_function(move |lua, id: Value| {
            let ctx = c.borrow();
            match ctx.items.get(sol_int_arg(&id)? as u16) {
                Some(t) if t.id != 0 => {
                    let info = lua.create_table()?;
                    info.set("id", t.id)?;
                    info.set("clientId", t.client_id)?;
                    info.set("name", t.name.clone())?;
                    info.set("description", t.description.clone())?;
                    Ok(Value::Table(info))
                }
                _ => Ok(Value::Nil),
            }
        })?,
    )?;
    let c = Rc::clone(ctx);
    items.set(
        "getInfo",
        lua.create_function(move |lua, id: Value| {
            let ctx = c.borrow();
            match ctx.items.get(sol_int_arg(&id)? as u16) {
                Some(t) if t.id != 0 => {
                    let info = lua.create_table()?;
                    info.set("id", t.id)?;
                    info.set("clientId", t.client_id)?;
                    info.set("name", t.name.clone())?;
                    info.set("description", t.description.clone())?;
                    info.set("isStackable", t.stackable)?;
                    info.set("isMoveable", t.moveable)?;
                    info.set("isPickupable", t.pickupable)?;
                    info.set("isGroundTile", t.is_ground_tile())?;
                    info.set("isBorder", t.is_border)?;
                    info.set(
                        "isWall",
                        t.is_wall
                            || ctx
                                .wall_brushes
                                .as_ref()
                                .is_some_and(|w| w.is_wall_item(t.id)),
                    )?;
                    info.set("isDoor", t.is_door())?;
                    info.set(
                        "isTable",
                        t.is_table
                            || ctx
                                .table_brushes
                                .as_ref()
                                .is_some_and(|tb| tb.is_table_item(t.id)),
                    )?;
                    info.set(
                        "isCarpet",
                        t.is_carpet
                            || ctx
                                .carpet_brushes
                                .as_ref()
                                .is_some_and(|cb| cb.is_carpet_item(t.id)),
                    )?;
                    info.set("hasElevation", t.has_elevation)?;
                    Ok(Value::Table(info))
                }
                _ => Ok(Value::Nil),
            }
        })?,
    )?;
    let c = Rc::clone(ctx);
    items.set(
        "exists",
        lua.create_function(move |_, id: Value| {
            Ok(c.borrow()
                .items
                .get(sol_int_arg(&id)? as u16)
                .is_some_and(|t| t.id != 0))
        })?,
    )?;
    let c = Rc::clone(ctx);
    items.set(
        "getMaxId",
        lua.create_function(move |_, ()| Ok(i32::from(c.borrow().items.max_id())))?,
    )?;
    let c = Rc::clone(ctx);
    items.set(
        "findByName",
        lua.create_function(move |lua, args: MultiValue| {
            let mut args = args.into_iter();
            let search = sol_string_arg(&args.next().unwrap_or(Value::Nil))?;
            let limit = match args.next() {
                None | Some(Value::Nil) => 50,
                Some(value) => i64::from(sol_int_arg(&value)?),
            };
            let results = lua.create_table()?;
            let ctx = c.borrow();
            let needle = search.to_ascii_lowercase();
            let mut count = 0i64;
            for t in ctx.items.iter() {
                if count >= limit {
                    break;
                }
                if t.id == 0 || t.name.is_empty() {
                    continue;
                }
                if t.name.to_ascii_lowercase().contains(&needle) {
                    count += 1;
                    let entry = lua.create_table()?;
                    entry.set("id", t.id)?;
                    entry.set("name", t.name.clone())?;
                    results.set(count, entry)?;
                }
            }
            Ok(results)
        })?,
    )?;
    let c = Rc::clone(ctx);
    items.set(
        "findIdByName",
        lua.create_function(move |_, search: Value| {
            let search = sol_string_arg(&search)?;
            let ctx = c.borrow();
            let needle = search.to_ascii_lowercase();
            let mut contains = None;
            for t in ctx.items.iter() {
                if t.id == 0 || t.name.is_empty() {
                    continue;
                }
                let name = t.name.to_ascii_lowercase();
                if name == needle {
                    return Ok(Some(i32::from(t.id)));
                }
                if contains.is_none() && name.contains(&needle) {
                    contains = Some(i32::from(t.id));
                }
            }
            Ok(contains)
        })?,
    )?;
    let c = Rc::clone(ctx);
    items.set(
        "getName",
        lua.create_function(move |_, id: Value| {
            Ok(c.borrow()
                .items
                .get(sol_int_arg(&id)? as u16)
                .filter(|t| t.id != 0)
                .map_or_else(String::new, |t| t.name.clone()))
        })?,
    )?;
    lua.globals().set("Items", items)
}

// ---------------------------------------------------------------------
// Creature / Spawn handles (`lua_api_creature.cpp`)

#[derive(Clone)]
struct LuaCreature {
    ctx: SharedLuaEditorContext,
    position: Position,
}

impl UserData for LuaCreature {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        fields.add_field_method_get("name", |_, this| {
            let ctx = this.ctx.borrow();
            Ok(ctx
                .map
                .as_ref()
                .and_then(|map| find_creature(map, this.position))
                .map_or_else(String::new, |c| c.name.clone()))
        });
        // The original hardcodes false (monsters only).
        fields.add_field_method_get("isNpc", |_, _| Ok(false));
        fields.add_field_method_get("spawnTime", |_, this| {
            let ctx = this.ctx.borrow();
            Ok(ctx
                .map
                .as_ref()
                .and_then(|map| find_creature(map, this.position))
                .map_or(0, |c| c.spawn_time))
        });
        fields.add_field_method_set("spawnTime", |_, this, value: i32| {
            let mut ctx = this.ctx.borrow_mut();
            if let Some(creature) = ctx
                .map
                .as_mut()
                .and_then(|map| find_creature_mut(map, this.position))
            {
                creature.spawn_time = value;
                ctx.mark_changed();
            }
            Ok(())
        });
        fields.add_field_method_get("direction", |_, this| {
            let ctx = this.ctx.borrow();
            Ok(ctx
                .map
                .as_ref()
                .and_then(|map| find_creature(map, this.position))
                .and_then(|c| c.direction)
                .unwrap_or(0))
        });
        fields.add_field_method_set("direction", |_, this, value: i32| {
            if (0..=3).contains(&value) {
                let mut ctx = this.ctx.borrow_mut();
                if let Some(creature) = ctx
                    .map
                    .as_mut()
                    .and_then(|map| find_creature_mut(map, this.position))
                {
                    creature.direction = Some(value);
                    ctx.mark_changed();
                }
            }
            Ok(())
        });
        fields.add_field_method_get("isSelected", |_, this| {
            let ctx = this.ctx.borrow();
            Ok(ctx.map.as_ref().is_some_and(|map| {
                creature_entity(map, this.position)
                    .is_some_and(|entity| ctx.selection.is_entity_selected(this.position, entity))
            }))
        });
    }

    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("select", |_, this, ()| {
            let mut ctx = this.ctx.borrow_mut();
            if let Some(entity) = ctx
                .map
                .as_ref()
                .and_then(|map| creature_entity(map, this.position))
            {
                ctx.select_entity(this.position, entity);
            }
            Ok(())
        });
        methods.add_method("deselect", |_, this, ()| {
            let mut ctx = this.ctx.borrow_mut();
            if let Some(entity) = ctx
                .map
                .as_ref()
                .and_then(|map| creature_entity(map, this.position))
            {
                ctx.deselect_entity(this.position, entity);
            }
            Ok(())
        });
        methods.add_meta_method(MetaMethod::ToString, |_, this, ()| {
            let ctx = this.ctx.borrow();
            Ok(
                match ctx
                    .map
                    .as_ref()
                    .and_then(|map| find_creature(map, this.position))
                {
                    None => "Creature(invalid)".to_owned(),
                    Some(c) => {
                        let dir = match c.direction.unwrap_or(0) {
                            0 => "N",
                            1 => "E",
                            2 => "S",
                            3 => "W",
                            _ => "?",
                        };
                        format!(
                            "Creature(\"{}\", dir={dir}, spawn={}s)",
                            c.name, c.spawn_time
                        )
                    }
                },
            )
        });
    }
}

#[derive(Clone)]
struct LuaSpawn {
    ctx: SharedLuaEditorContext,
    position: Position,
}

impl LuaSpawn {
    fn size(&self) -> i32 {
        let ctx = self.ctx.borrow();
        ctx.map
            .as_ref()
            .and_then(|map| {
                map.monster_spawns
                    .iter()
                    .find(|area| area.center == self.position)
            })
            .map_or(0, |area| area.radius)
    }

    fn set_size(&self, size: i32) {
        if size > 0 && size < 100 {
            let mut ctx = self.ctx.borrow_mut();
            if let Some(area) = ctx.map.as_mut().and_then(|map| {
                map.monster_spawns
                    .iter_mut()
                    .find(|area| area.center == self.position)
            }) {
                area.radius = size;
                ctx.mark_changed();
            }
        }
    }
}

impl UserData for LuaSpawn {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        fields.add_field_method_get("size", |_, this| Ok(this.size()));
        fields.add_field_method_set("size", |_, this, value: i32| {
            this.set_size(value);
            Ok(())
        });
        fields.add_field_method_get("radius", |_, this| Ok(this.size()));
        fields.add_field_method_set("radius", |_, this, value: i32| {
            this.set_size(value);
            Ok(())
        });
        fields.add_field_method_get("isSelected", |_, this| {
            let ctx = this.ctx.borrow();
            Ok(ctx.map.as_ref().is_some_and(|map| {
                spawn_entity(map, this.position)
                    .is_some_and(|entity| ctx.selection.is_entity_selected(this.position, entity))
            }))
        });
    }

    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("select", |_, this, ()| {
            let mut ctx = this.ctx.borrow_mut();
            if let Some(entity) = ctx
                .map
                .as_ref()
                .and_then(|map| spawn_entity(map, this.position))
            {
                ctx.select_entity(this.position, entity);
            }
            Ok(())
        });
        methods.add_method("deselect", |_, this, ()| {
            let mut ctx = this.ctx.borrow_mut();
            if let Some(entity) = ctx
                .map
                .as_ref()
                .and_then(|map| spawn_entity(map, this.position))
            {
                ctx.deselect_entity(this.position, entity);
            }
            Ok(())
        });
        methods.add_meta_method(MetaMethod::ToString, |_, this, ()| {
            let size = this.size();
            Ok(if size == 0 && !this.exists() {
                "Spawn(invalid)".to_owned()
            } else {
                format!("Spawn(radius={size})")
            })
        });
    }
}

impl LuaSpawn {
    fn exists(&self) -> bool {
        let ctx = self.ctx.borrow();
        ctx.map.as_ref().is_some_and(|map| {
            map.monster_spawns
                .iter()
                .any(|area| area.center == self.position)
        })
    }
}

pub(crate) fn register_creature(lua: &Lua, ctx: &SharedLuaEditorContext) -> Result<()> {
    let direction = lua.create_table()?;
    direction.set("NORTH", 0)?;
    direction.set("EAST", 1)?;
    direction.set("SOUTH", 2)?;
    direction.set("WEST", 3)?;
    lua.globals().set("Direction", direction)?;
    let c = Rc::clone(ctx);
    lua.globals().set(
        "creatureExists",
        lua.create_function(move |_, name: String| Ok(c.borrow().monsters.get(&name).is_some()))?,
    )?;
    lua.globals().set(
        "isNpcType",
        lua.create_function(|_, _name: String| Ok(false))?,
    )
}

// ---------------------------------------------------------------------
// Tile handle (`lua_api_tile.cpp`)

#[derive(Clone)]
pub(crate) struct LuaTile {
    pub(crate) ctx: SharedLuaEditorContext,
    pub(crate) position: Position,
}

impl LuaTile {
    fn exists(&self) -> bool {
        let ctx = self.ctx.borrow();
        ctx.map
            .as_ref()
            .is_some_and(|map| map.tiles.contains_key(&self.position))
    }

    fn with<R>(&self, f: impl FnOnce(&LuaEditorContext, Option<&rme_core::Tile>) -> R) -> R {
        let ctx = self.ctx.borrow();
        let tile = ctx
            .map
            .as_ref()
            .and_then(|map| map.tiles.get(&self.position));
        f(&ctx, tile)
    }
}

fn tile_item_count(ctx: &LuaEditorContext, position: Position, tile: &rme_core::Tile) -> i64 {
    // `Tile::size`: ground + items + monsters + spawn + npc +
    // spawnNpc + house exits (waypoints/spawn counts at the
    // location are not in this model).
    let mut size = i64::from(tile.ground.is_some()) + tile.items.len() as i64;
    if let Some(map) = &ctx.map {
        size += map
            .monster_spawns
            .iter()
            .flat_map(|area| {
                area.creatures
                    .iter()
                    .map(move |c| creature_position(area, c))
            })
            .filter(|pos| *pos == position)
            .count() as i64;
        size += i64::from(
            map.monster_spawns
                .iter()
                .any(|area| area.center == position),
        );
        size += map
            .npc_spawns
            .iter()
            .flat_map(|area| {
                area.creatures
                    .iter()
                    .map(move |c| creature_position(area, c))
            })
            .filter(|pos| *pos == position)
            .count() as i64;
        size += i64::from(map.npc_spawns.iter().any(|area| area.center == position));
        size += map
            .houses
            .iter()
            .filter(|house| house.exit == position)
            .count() as i64;
    }
    size
}

impl UserData for LuaTile {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        fields.add_field_method_get("position", |_, this| Ok(LuaPosition(this.position)));
        fields.add_field_method_get("x", |_, this| Ok(this.position.x));
        fields.add_field_method_get("y", |_, this| Ok(this.position.y));
        fields.add_field_method_get("z", |_, this| Ok(this.position.z));
        fields.add_field_method_get("ground", |lua, this| {
            if this.with(|_, tile| tile.is_some_and(|t| t.ground.is_some())) {
                Ok(Value::UserData(lua.create_userdata(LuaItem::at(
                    &this.ctx,
                    this.position,
                    ItemLoc::Ground,
                ))?))
            } else {
                Ok(Value::Nil)
            }
        });
        fields.add_field_method_set("ground", |_, this, value: Value| {
            set_tile_ground(this, value)
        });
        fields.add_field_method_get("hasGround", |_, this| {
            Ok(this.with(|_, tile| tile.is_some_and(|t| t.ground.is_some())))
        });
        fields.add_field_method_get("items", |lua, this| {
            let table = lua.create_table()?;
            let count = this.with(|_, tile| tile.map_or(0, |t| t.items.len()));
            for index in 0..count {
                table.set(
                    index + 1,
                    LuaItem::at(&this.ctx, this.position, ItemLoc::Index(index)),
                )?;
            }
            Ok(table)
        });
        fields.add_field_method_get("itemCount", |_, this| {
            Ok(this.with(|ctx, tile| tile.map_or(0, |t| tile_item_count(ctx, this.position, t))))
        });
        fields.add_field_method_get("houseId", |_, this| {
            Ok(this.with(|_, tile| tile.and_then(|t| t.house_id).unwrap_or(0)))
        });
        fields.add_field_method_set("houseId", |_, this, value: u32| {
            let mut ctx = this.ctx.borrow_mut();
            ctx.mark_tile_for_undo(this.position);
            if let Some(tile) = ctx
                .map
                .as_mut()
                .and_then(|map| map.tiles.get_mut(&this.position))
            {
                tile.house_id = (value != 0).then_some(value);
                ctx.mark_changed();
            }
            Ok(())
        });
        fields.add_field_method_get("isHouseTile", |_, this| {
            Ok(this.with(|_, tile| tile.is_some_and(|t| t.house_id.is_some_and(|id| id != 0))))
        });
        fields.add_field_method_get("isHouseExit", |_, this| {
            let ctx = this.ctx.borrow();
            Ok(ctx
                .map
                .as_ref()
                .is_some_and(|map| map.houses.iter().any(|house| house.exit == this.position)))
        });
        fields.add_field_method_get("isPZ", |_, this| {
            Ok(this.with(|_, tile| {
                tile.is_some_and(|t| t.flags.contains(rme_core::TileFlags::PROTECTION_ZONE))
            }))
        });
        fields.add_field_method_get("isBlocking", |_, this| {
            // `TILESTATE_BLOCKING` is derived from unpassable items.
            Ok(this.with(|ctx, tile| {
                tile.is_some_and(|t| {
                    t.ground
                        .iter()
                        .chain(t.items.iter())
                        .any(|i| ctx.items.get(i.id).is_some_and(|ty| ty.unpassable))
                })
            }))
        });
        fields.add_field_method_get("hasBorders", |_, this| {
            Ok(this.with(|ctx, tile| {
                tile.and_then(|t| t.items.first())
                    .is_some_and(|i| ctx.items.get(i.id).is_some_and(|ty| ty.is_border))
            }))
        });
        fields.add_field_method_get("hasWall", |_, this| {
            Ok(this.with(|ctx, tile| {
                tile.is_some_and(|t| {
                    t.items.iter().any(|i| {
                        ctx.wall_brushes
                            .as_ref()
                            .is_some_and(|w| w.is_wall_item(i.id))
                    })
                })
            }))
        });
        fields.add_field_method_get("hasTable", |_, this| {
            Ok(this.with(|ctx, tile| {
                tile.is_some_and(|t| {
                    t.items.iter().any(|i| {
                        ctx.table_brushes
                            .as_ref()
                            .is_some_and(|tb| tb.is_table_item(i.id))
                    })
                })
            }))
        });
        fields.add_field_method_get("hasCarpet", |_, this| {
            Ok(this.with(|ctx, tile| {
                tile.is_some_and(|t| {
                    t.items.iter().any(|i| {
                        ctx.carpet_brushes
                            .as_ref()
                            .is_some_and(|cb| cb.is_carpet_item(i.id))
                    })
                })
            }))
        });
        fields.add_field_method_get("groundZOrder", |_, this| {
            Ok(this.with(|ctx, tile| {
                let Some(name) = tile.and_then(|t| {
                    ctx.ground_brushes
                        .as_ref()
                        .and_then(|g| g.ground_brush_of_tile(t))
                        .map(str::to_owned)
                }) else {
                    return 0;
                };
                ctx.materials
                    .as_ref()
                    .and_then(|m| m.brush(&name))
                    .and_then(|b| b.z_order)
                    .unwrap_or(0)
            }))
        });
        fields.add_field_method_get("isNoPvp", |_, this| {
            Ok(this.with(|_, tile| {
                tile.is_some_and(|t| t.flags.contains(rme_core::TileFlags::NO_PVP))
            }))
        });
        fields.add_field_method_get("isNoLogout", |_, this| {
            Ok(this.with(|_, tile| {
                tile.is_some_and(|t| t.flags.contains(rme_core::TileFlags::NO_LOGOUT))
            }))
        });
        fields.add_field_method_get("isPvpZone", |_, this| {
            Ok(this.with(|_, tile| {
                tile.is_some_and(|t| t.flags.contains(rme_core::TileFlags::PVP_ZONE))
            }))
        });
        fields.add_field_method_get("mapFlags", |_, this| {
            Ok(this.with(|_, tile| tile.map_or(0, |t| t.flags.0 as u16)))
        });
        fields.add_field_method_set("mapFlags", |_, this, value: u16| {
            let mut ctx = this.ctx.borrow_mut();
            ctx.mark_tile_for_undo(this.position);
            if let Some(tile) = ctx
                .map
                .as_mut()
                .and_then(|map| map.tiles.get_mut(&this.position))
            {
                // Original `setMapFlags` ORs into the existing flags.
                tile.flags.0 |= u32::from(value);
                ctx.mark_changed();
            }
            Ok(())
        });
        fields.add_field_method_get("isSelected", |_, this| {
            Ok(this.ctx.borrow().selection.contains(this.position))
        });
        fields.add_field_method_get("creature", |lua, this| {
            let ctx = this.ctx.borrow();
            if ctx
                .map
                .as_ref()
                .and_then(|map| find_creature(map, this.position))
                .is_some()
            {
                drop(ctx);
                Ok(Value::UserData(lua.create_userdata(LuaCreature {
                    ctx: Rc::clone(&this.ctx),
                    position: this.position,
                })?))
            } else {
                Ok(Value::Nil)
            }
        });
        fields.add_field_method_get("spawn", |lua, this| {
            let ctx = this.ctx.borrow();
            if ctx.map.as_ref().is_some_and(|map| {
                map.monster_spawns
                    .iter()
                    .any(|area| area.center == this.position)
            }) {
                drop(ctx);
                Ok(Value::UserData(lua.create_userdata(LuaSpawn {
                    ctx: Rc::clone(&this.ctx),
                    position: this.position,
                })?))
            } else {
                Ok(Value::Nil)
            }
        });
        fields.add_field_method_get("hasCreature", |_, this| {
            let ctx = this.ctx.borrow();
            Ok(ctx
                .map
                .as_ref()
                .and_then(|map| find_creature(map, this.position))
                .is_some())
        });
        fields.add_field_method_get("hasSpawn", |_, this| {
            let ctx = this.ctx.borrow();
            Ok(ctx.map.as_ref().is_some_and(|map| {
                map.monster_spawns
                    .iter()
                    .any(|area| area.center == this.position)
            }))
        });
    }

    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("select", |_, this, ()| {
            let mut ctx = this.ctx.borrow_mut();
            ctx.selection.insert(this.position);
            ctx.sync_selection_flags();
            Ok(())
        });
        methods.add_method("deselect", |_, this, ()| {
            let mut ctx = this.ctx.borrow_mut();
            ctx.selection.remove(this.position);
            ctx.sync_selection_flags();
            Ok(())
        });
        methods.add_method("setCreature", |lua, this, args: MultiValue| {
            let mut args = args.into_iter();
            let name = match args.next() {
                Some(Value::String(s)) => s.to_str()?.to_owned(),
                _ => return Err(lua_error("setCreature expects a creature name")),
            };
            let spawn_time = match args.next() {
                Some(Value::Integer(v)) => Some(v as i32),
                Some(Value::Number(v)) => Some(v as i32),
                _ => None,
            };
            let direction = match args.next() {
                Some(Value::Integer(v)) => Some(v as i32),
                Some(Value::Number(v)) => Some(v as i32),
                _ => None,
            };
            set_tile_creature(this, &name, spawn_time, direction)?;
            lua.create_userdata(LuaCreature {
                ctx: Rc::clone(&this.ctx),
                position: this.position,
            })
        });
        methods.add_method("removeCreature", |_, this, ()| {
            let mut ctx = this.ctx.borrow_mut();
            if ctx
                .map
                .as_ref()
                .is_some_and(|map| find_creature(map, this.position).is_some())
            {
                ctx.mark_tile_for_undo(this.position);
            }
            let removed = ctx
                .map
                .as_mut()
                .is_some_and(|map| remove_creatures_at(map, this.position));
            if removed {
                ctx.mark_changed();
            }
            Ok(removed)
        });
        methods.add_method("setSpawn", |lua, this, size: Option<i32>| {
            set_tile_spawn(this, size)?;
            lua.create_userdata(LuaSpawn {
                ctx: Rc::clone(&this.ctx),
                position: this.position,
            })
        });
        methods.add_method("removeSpawn", |_, this, ()| {
            let mut ctx = this.ctx.borrow_mut();
            let Some(map) = ctx.map.as_mut() else {
                return Err(lua_error("No active editor"));
            };
            if map
                .monster_spawns
                .iter()
                .any(|area| area.center == this.position)
            {
                ctx.mark_tile_for_undo(this.position);
            }
            let map = ctx.map.as_mut().expect("checked above");
            let before = map.monster_spawns.len();
            map.monster_spawns
                .retain(|area| area.center != this.position);
            let removed = map.monster_spawns.len() != before;
            if removed {
                ctx.mark_changed();
            }
            Ok(removed)
        });
        methods.add_method("addItem", |lua, this, args: MultiValue| {
            // `sol::overload` of (int) and (int, int): any other
            // arity or a non-number matches neither.
            let args: Vec<Value> = args.into_iter().collect();
            let (item_id, count) = match &args[..] {
                [id] => (sol_int_arg(id)?, None),
                [id, count] => (sol_int_arg(id)?, Some(sol_int_arg(count)?)),
                _ => {
                    return Err(lua_error(
                        "sol: no matching function call takes this number of arguments and the specified types",
                    ))
                }
            };
            let loc = add_item_to_tile_lua(this, item_id, count)?;
            lua.create_userdata(LuaItem::at(&this.ctx, this.position, loc))
        });
        methods.add_method("removeItem", |_, this, item: AnyUserData| {
            let item = item.borrow::<LuaItem>()?;
            Ok(remove_item_from_tile(this, &item))
        });
        methods.add_method(
            "applyBrush",
            |_, this, (name, auto_border): (String, Option<bool>)| {
                Ok(apply_brush_to_tile(this, &name, auto_border))
            },
        );
        methods.add_method("borderize", |_, this, ()| {
            let mut ctx = this.ctx.borrow_mut();
            ctx.mark_tile_for_undo(this.position);
            let LuaEditorContext {
                map,
                ground_brushes,
                has_changed,
                ..
            } = &mut *ctx;
            if let (Some(map), Some(ground)) = (map.as_mut(), ground_brushes.as_ref()) {
                ground.borderize(map, &[this.position]);
                *has_changed = true;
            }
            Ok(())
        });
        methods.add_method("wallize", |_, this, ()| {
            let mut ctx = this.ctx.borrow_mut();
            ctx.mark_tile_for_undo(this.position);
            let mut roll = {
                let state = ctx.roll_state;
                move || state
            };
            let LuaEditorContext {
                map,
                wall_brushes,
                has_changed,
                ..
            } = &mut *ctx;
            if let (Some(map), Some(walls)) = (map.as_mut(), wall_brushes.as_ref()) {
                walls.wallize(map, &[this.position], &mut roll);
                *has_changed = true;
            }
            Ok(())
        });
        methods.add_method("moveItem", |_, this, args: MultiValue| {
            move_item(this, args)?;
            Ok(())
        });
        methods.add_method("getPosition", |lua, this, ()| {
            let table = lua.create_table()?;
            if this.exists() {
                table.set("x", this.position.x)?;
                table.set("y", this.position.y)?;
                table.set("z", this.position.z)?;
            }
            Ok(table)
        });
        methods.add_method("getItemAt", |lua, this, index: i64| {
            // 1-based; ground is index 1 when present (`getItemAt`).
            let loc = this.with(|_, tile| {
                let tile = tile?;
                let mut index = index - 1;
                if index < 0 {
                    return None;
                }
                if tile.ground.is_some() {
                    if index == 0 {
                        return Some(ItemLoc::Ground);
                    }
                    index -= 1;
                }
                (index >= 0 && (index as usize) < tile.items.len())
                    .then_some(ItemLoc::Index(index as usize))
            });
            match loc {
                Some(loc) => Ok(Value::UserData(lua.create_userdata(LuaItem::at(
                    &this.ctx,
                    this.position,
                    loc,
                ))?)),
                None => Ok(Value::Nil),
            }
        });
        methods.add_method("getTopItem", |lua, this, ()| {
            let loc = this.with(|ctx, tile| {
                let tile = tile?;
                for (index, item) in tile.items.iter().enumerate().rev() {
                    if !ctx.items.get(item.id).is_some_and(|t| t.is_metaitem) {
                        return Some(ItemLoc::Index(index));
                    }
                }
                tile.ground
                    .as_ref()
                    .filter(|g| !ctx.items.get(g.id).is_some_and(|t| t.is_metaitem))
                    .map(|_| ItemLoc::Ground)
            });
            match loc {
                Some(loc) => Ok(Value::UserData(lua.create_userdata(LuaItem::at(
                    &this.ctx,
                    this.position,
                    loc,
                ))?)),
                None => Ok(Value::Nil),
            }
        });
        for (name, kind) in [("getWall", 0), ("getTable", 1), ("getCarpet", 2)] {
            methods.add_method(name, move |lua, this, ()| {
                let loc = this.with(|ctx, tile| {
                    tile.and_then(|t| {
                        t.items.iter().position(|i| match kind {
                            0 => ctx
                                .wall_brushes
                                .as_ref()
                                .is_some_and(|w| w.is_wall_item(i.id)),
                            1 => ctx
                                .table_brushes
                                .as_ref()
                                .is_some_and(|tb| tb.is_table_item(i.id)),
                            _ => ctx
                                .carpet_brushes
                                .as_ref()
                                .is_some_and(|cb| cb.is_carpet_item(i.id)),
                        })
                    })
                    .map(ItemLoc::Index)
                });
                match loc {
                    Some(loc) => Ok(Value::UserData(lua.create_userdata(LuaItem::at(
                        &this.ctx,
                        this.position,
                        loc,
                    ))?)),
                    None => Ok(Value::Nil),
                }
            });
        }
        methods.add_meta_method(MetaMethod::ToString, |_, this, ()| {
            Ok(format!(
                "Tile({}, {}, {})",
                this.position.x, this.position.y, this.position.z
            ))
        });
    }
}

fn set_tile_ground(tile: &LuaTile, value: Value) -> Result<()> {
    // `setTileGround`: the tile check comes first, then an int
    // (numeric strings included) creates through
    // `Item::Create(uint16_t)` — truncation and all — an `Item*`
    // deep-copies (a spriteless copy is nullptr, i.e. removal),
    // nil removes, and id <= 0 removes.
    if !tile
        .ctx
        .borrow()
        .map
        .as_ref()
        .is_some_and(|map| map.tiles.contains_key(&tile.position))
    {
        return Err(lua_error("Invalid tile"));
    }
    let new_ground = match &value {
        Value::Nil => None,
        Value::UserData(data) => {
            let item = data.borrow::<LuaItem>()?;
            item.with(|ctx, item| {
                let item = item?;
                if item.id == 0
                    || ctx
                        .items
                        .get(item.id)
                        .is_some_and(|t| t.id != 0 && !t.can_create())
                {
                    return None;
                }
                Some(item.clone())
            })
        }
        _ => match sol_int(&value) {
            Some(id) if id > 0 => Some(
                create_lua_item(&tile.ctx.borrow(), id as u16, None).ok_or_else(|| {
                    lua_error(format!("Failed to create ground item with id {id}"))
                })?,
            ),
            Some(_) => None,
            None => {
                return Err(lua_error(
                    "Invalid argument: expected item id (int), Item*, or nil",
                ))
            }
        },
    };
    let mut ctx = tile.ctx.borrow_mut();
    ctx.mark_tile_for_undo(tile.position);
    let Some(map_tile) = ctx
        .map
        .as_mut()
        .and_then(|map| map.tiles.get_mut(&tile.position))
    else {
        return Err(lua_error("Invalid tile"));
    };
    map_tile.ground = new_ground;
    ctx.mark_changed();
    Ok(())
}

/// `Item::Create(id)` + optional subtype. `None` is the
/// original's nullptr: id 0, or a known spriteless non-metaitem
/// type. Unknown types still create.
fn create_lua_item(ctx: &LuaEditorContext, id: u16, count: Option<u16>) -> Option<Item> {
    if id == 0 {
        return None;
    }
    let mut item = match ctx.items.get(id) {
        Some(item_type) if item_type.id != 0 => {
            if !item_type.can_create() {
                return None;
            }
            create_item(item_type)
        }
        _ => Item::new(id),
    };
    if let Some(count) = count {
        set_item_subtype(&mut item, count);
    }
    Some(item)
}

fn add_item_to_tile_lua(tile: &LuaTile, item_id: i32, count: Option<i32>) -> Result<ItemLoc> {
    let mut ctx = tile.ctx.borrow_mut();
    if !ctx
        .map
        .as_ref()
        .is_some_and(|map| map.tiles.contains_key(&tile.position))
    {
        return Err(lua_error("Invalid tile"));
    }
    if item_id <= 0 || item_id > 0xFFFF {
        return Err(lua_error(format!("Invalid item id: {item_id}")));
    }
    if let Some(count) = count {
        if !(0..=0xFFFF).contains(&count) {
            return Err(lua_error(format!("Invalid item count: {count}")));
        }
    }
    ctx.mark_tile_for_undo(tile.position);
    let item = create_lua_item(&ctx, item_id as u16, count.map(|c| c as u16))
        .ok_or_else(|| lua_error(format!("Failed to create item with id {item_id}")))?;
    let LuaEditorContext { map, items, .. } = &mut *ctx;
    let map = map.as_mut().expect("checked above");
    let map_tile = map.tiles.get_mut(&tile.position).expect("checked above");
    let loc = match items.get(item.id) {
        Some(item_type) => {
            let is_ground = item_type.is_ground_tile();
            let item_type = item_type.clone();
            add_item_to_tile(map_tile, item, &item_type, items);
            if is_ground {
                ItemLoc::Ground
            } else {
                // The inserted slot: last matching id from the end is
                // where `addItem` put it in the common cases.
                ItemLoc::Index(map_tile.items.len().saturating_sub(1))
            }
        }
        None => {
            map_tile.items.push(item);
            ItemLoc::Index(map_tile.items.len() - 1)
        }
    };
    ctx.mark_changed();
    Ok(loc)
}

fn remove_item_from_tile(tile: &LuaTile, item: &LuaItem) -> bool {
    if item.position != Some(tile.position) || item.detached.is_some() {
        return false;
    }
    let mut ctx = tile.ctx.borrow_mut();
    ctx.mark_tile_for_undo(tile.position);
    let Some(map_tile) = ctx
        .map
        .as_mut()
        .and_then(|map| map.tiles.get_mut(&tile.position))
    else {
        return false;
    };
    let removed = match item.loc {
        ItemLoc::Ground => map_tile.ground.take().is_some(),
        ItemLoc::Index(index) => {
            if index < map_tile.items.len() {
                map_tile.items.remove(index);
                true
            } else {
                false
            }
        }
    };
    if removed {
        ctx.mark_changed();
    }
    removed
}

fn set_tile_creature(
    tile: &LuaTile,
    name: &str,
    spawn_time: Option<i32>,
    direction: Option<i32>,
) -> Result<()> {
    let mut ctx = tile.ctx.borrow_mut();
    if !ctx
        .map
        .as_ref()
        .is_some_and(|map| map.tiles.contains_key(&tile.position))
    {
        return Err(lua_error("Invalid tile"));
    }
    if ctx.monsters.get(name).is_none() {
        ctx.monsters.add_missing(name);
    }
    ctx.mark_tile_for_undo(tile.position);
    let spawn_time = spawn_time.unwrap_or(ctx.default_spawn_time);
    let weight = ctx.monster_weight;
    let map = ctx.map.as_mut().expect("checked above");
    remove_creatures_at(map, tile.position);
    let index = match map.monster_spawns.iter().position(|area| {
        area.center.z == tile.position.z
            && (tile.position.x - area.center.x).abs() <= area.radius
            && (tile.position.y - area.center.y).abs() <= area.radius
    }) {
        Some(index) => index,
        None => {
            map.monster_spawns.push(SpawnArea {
                center: tile.position,
                radius: 1,
                creatures: Vec::new(),
                ..Default::default()
            });
            map.monster_spawns.len() - 1
        }
    };
    let area = &mut map.monster_spawns[index];
    area.creatures.push(SpawnedCreature {
        name: name.to_owned(),
        x: tile.position.x - area.center.x,
        y: tile.position.y - area.center.y,
        z: tile.position.z,
        spawn_time,
        direction: direction.filter(|d| (0..=3).contains(d)),
        weight: Some(weight),
        ..SpawnedCreature::default()
    });
    ctx.mark_changed();
    Ok(())
}

fn set_tile_spawn(tile: &LuaTile, size: Option<i32>) -> Result<()> {
    let mut ctx = tile.ctx.borrow_mut();
    if !ctx
        .map
        .as_ref()
        .is_some_and(|map| map.tiles.contains_key(&tile.position))
    {
        return Err(lua_error("Invalid tile"));
    }
    ctx.mark_tile_for_undo(tile.position);
    let size = size.unwrap_or(3).clamp(1, 50);
    let map = ctx.map.as_mut().expect("checked above");
    match map
        .monster_spawns
        .iter_mut()
        .find(|area| area.center == tile.position)
    {
        Some(area) => area.radius = size,
        None => map.monster_spawns.push(SpawnArea {
            center: tile.position,
            radius: size,
            creatures: Vec::new(),
            ..Default::default()
        }),
    }
    ctx.mark_changed();
    Ok(())
}

/// Built-in `DoorBrush` names (`DoorBrush::getName`), registered in
/// `Brushes::init` before any materials brush, so `getBrush` finds
/// them first even if materials reuse the name.
fn door_brush_kind(name: &str) -> Option<DoorKind> {
    Some(match name {
        "Normal door brush" => DoorKind::Normal,
        "Locked door brush" => DoorKind::Locked,
        "Magic door brush" => DoorKind::Magic,
        "Quest door brush" => DoorKind::Quest,
        "Window brush" => DoorKind::Window,
        "Hatch window brush" => DoorKind::HatchWindow,
        _ => return None,
    })
}

fn apply_brush_to_tile(tile: &LuaTile, brush_name: &str, auto_border: Option<bool>) -> bool {
    let mut ctx = tile.ctx.borrow_mut();
    let door_kind = door_brush_kind(brush_name);
    let def = ctx
        .materials
        .as_ref()
        .and_then(|m| m.brush(brush_name))
        .cloned();
    if door_kind.is_none() && def.is_none() {
        return false;
    }
    if !ctx
        .map
        .as_ref()
        .is_some_and(|map| map.tiles.contains_key(&tile.position))
    {
        return false;
    }
    let position = tile.position;
    ctx.mark_tile_for_undo(position);
    let mut roll_state = ctx.roll_state;
    let mut roll = move || {
        roll_state ^= roll_state << 13;
        roll_state ^= roll_state >> 17;
        roll_state ^= roll_state << 5;
        roll_state
    };
    let LuaEditorContext {
        map,
        ground_brushes,
        wall_brushes,
        doodad_brushes,
        has_changed,
        items,
        ..
    } = &mut *ctx;
    let Some(map) = map.as_mut() else {
        return false;
    };
    let is_ground = door_kind.is_none() && def.as_ref().is_some_and(|def| def.is_ground());
    let success = if let Some(kind) = door_kind {
        // `DoorBrush::draw` with a null parameter: closed preferred,
        // an existing door keeps its open state. The original reports
        // success whenever the brush exists, even if no wall matched.
        wall_brushes.as_ref().is_some_and(|walls| {
            walls.paint_door(map, &[position], kind, false, true, &|id| {
                items.get(id).is_some_and(|item| item.is_door())
            });
            true
        })
    } else if let Some(def) = def.as_ref().filter(|def| def.is_ground()) {
        ground_brushes.as_ref().is_some_and(|ground| {
            ground
                .paint(
                    map,
                    &[position],
                    &def.name,
                    &PaintMode::Normal,
                    false,
                    &mut roll,
                )
                .is_some()
        })
    } else if let Some(def) = def.as_ref().filter(|def| def.is_doodad()) {
        doodad_brushes.as_ref().is_some_and(|doodad| {
            doodad.paint(
                map,
                position,
                &def.name,
                &DoodadPaintOptions::default(),
                &mut roll,
            );
            true
        })
    } else if let Some(def) = def.as_ref().filter(|def| def.is_wall()) {
        wall_brushes.as_ref().is_some_and(|walls| {
            walls
                .paint(map, &[position], &def.name, false, &mut roll)
                .is_some()
        })
    } else {
        false
    };
    if success {
        let do_border = auto_border.unwrap_or(is_ground);
        if do_border {
            if let Some(ground) = ground_brushes.as_ref() {
                ground.borderize(map, &[position]);
            }
        }
        *has_changed = true;
    }
    success
}

fn move_item(tile: &LuaTile, args: MultiValue) -> Result<()> {
    let args: Vec<Value> = args.into_iter().collect();
    let as_int = |value: &Value| match value {
        Value::Integer(v) => Some(*v),
        Value::Number(v) => Some(*v as i64),
        _ => None,
    };
    let mut ctx = tile.ctx.borrow_mut();
    if ctx.map.is_none() {
        return Ok(());
    }
    match args.as_slice() {
        // moveItem(fromIdx, toIdx) within the tile (1-based items).
        [from, to] if as_int(from).is_some() && as_int(to).is_some() => {
            let from = as_int(from).unwrap() - 1;
            let to = as_int(to).unwrap() - 1;
            ctx.mark_tile_for_undo(tile.position);
            let Some(map) = ctx.map.as_mut() else {
                return Ok(());
            };
            if let Some(map_tile) = map.tiles.get_mut(&tile.position) {
                let size = map_tile.items.len() as i64;
                if from >= 0 && from < size && to >= 0 && to < size && from != to {
                    let item = map_tile.items.remove(from as usize);
                    let insert = (to as usize).min(map_tile.items.len());
                    map_tile.items.insert(insert, item);
                    ctx.mark_changed();
                }
            }
        }
        // moveItem(item, toIdx) within the tile.
        [Value::UserData(data), to] if as_int(to).is_some() => {
            let item = data.borrow::<LuaItem>()?;
            if item.position == Some(tile.position) {
                ctx.mark_tile_for_undo(tile.position);
                let Some(map) = ctx.map.as_mut() else {
                    return Ok(());
                };
                if let ItemLoc::Index(from) = item.loc {
                    if let Some(map_tile) = map.tiles.get_mut(&tile.position) {
                        if from < map_tile.items.len() {
                            let to =
                                (as_int(to).unwrap() - 1).clamp(0, map_tile.items.len() as i64 - 1);
                            if from as i64 != to {
                                let moved = map_tile.items.remove(from);
                                let insert = (to as usize).min(map_tile.items.len());
                                map_tile.items.insert(insert, moved);
                                ctx.mark_changed();
                            }
                        }
                    }
                }
            }
        }
        // moveItem(item, destTile[, toIdx]).
        [Value::UserData(data), Value::UserData(dest), rest @ ..] => {
            let item = data.borrow::<LuaItem>()?;
            let dest = dest.borrow::<LuaTile>()?;
            if item.position == Some(tile.position) {
                ctx.mark_tile_for_undo(tile.position);
                ctx.mark_tile_for_undo(dest.position);
                let Some(map) = ctx.map.as_mut() else {
                    return Ok(());
                };
                if let ItemLoc::Index(from) = item.loc {
                    let moved = map.tiles.get_mut(&tile.position).and_then(|map_tile| {
                        (from < map_tile.items.len()).then(|| map_tile.items.remove(from))
                    });
                    if let Some(moved) = moved {
                        let dest_tile = map.tiles.entry(dest.position).or_default();
                        let to = rest
                            .first()
                            .and_then(as_int)
                            .map_or(dest_tile.items.len(), |to| {
                                (to - 1).clamp(0, dest_tile.items.len() as i64) as usize
                            });
                        dest_tile.items.insert(to, moved);
                        ctx.mark_changed();
                    }
                }
            }
        }
        _ => {}
    }
    Ok(())
}

// ---------------------------------------------------------------------
// Map handle (`lua_api_map.cpp`)

#[derive(Clone)]
struct LuaMap {
    ctx: SharedLuaEditorContext,
}

fn position_from_args(args: &[Value]) -> Option<Position> {
    match args {
        [Value::UserData(data)] => data.borrow::<LuaPosition>().ok().map(|pos| pos.0),
        [x, y, z] => Some(Position::new(sol_int(x)?, sol_int(y)?, sol_int(z)?)),
        _ => None,
    }
}

/// `MapIterator` order (`basemap.cpp`): a depth-first walk of the
/// hex tree — child index `((x bits) | (y bits << 2))` per level
/// from the top pair of bits down to the 4x4 leaf, then floor
/// 0..15, then the leaf slot `(x & 3) * 4 + (y & 3)`. Coordinates
/// pass through `uint32_t`, as in `QTreeNode::getLeaf`.
fn map_iterator_key(position: Position) -> ([(u32, u32); 7], i32, u32, u32) {
    let x = position.x as u32;
    let y = position.y as u32;
    let mut levels = [(0, 0); 7];
    for (level, shift) in [14, 12, 10, 8, 6, 4, 2].into_iter().enumerate() {
        levels[level] = ((y >> shift) & 3, (x >> shift) & 3);
    }
    (levels, position.z, x & 3, y & 3)
}

impl UserData for LuaMap {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        fields.add_field_method_get("name", |_, this| Ok(this.ctx.borrow().map_name.clone()));
        fields.add_field_method_get("filename", |_, this| Ok(this.ctx.borrow().filename.clone()));
        fields.add_field_method_get("description", |_, this| {
            // `Map::getMapDescription`: one string, overwritten by
            // every OTBM description tag, so the last tag wins.
            let ctx = this.ctx.borrow();
            Ok(ctx.map.as_ref().map_or_else(String::new, |map| {
                map.descriptions
                    .last()
                    .map(|d| String::from_utf8_lossy(d).into_owned())
                    .unwrap_or_default()
            }))
        });
        fields.add_field_method_get("width", |_, this| {
            Ok(this
                .ctx
                .borrow()
                .map
                .as_ref()
                .map_or(0, |map| i32::from(map.width)))
        });
        fields.add_field_method_get("height", |_, this| {
            Ok(this
                .ctx
                .borrow()
                .map
                .as_ref()
                .map_or(0, |map| i32::from(map.height)))
        });
        fields.add_field_method_get("houseFilename", |_, this| {
            let ctx = this.ctx.borrow();
            Ok(ctx.map.as_ref().map_or_else(String::new, |map| {
                map.house_file
                    .as_ref()
                    .map_or_else(String::new, |f| String::from_utf8_lossy(f).into_owned())
            }))
        });
        fields.add_field_method_get("spawnFilename", |_, this| {
            let ctx = this.ctx.borrow();
            Ok(ctx.map.as_ref().map_or_else(String::new, |map| {
                map.spawn_monster_file
                    .as_ref()
                    .map_or_else(String::new, |f| String::from_utf8_lossy(f).into_owned())
            }))
        });
        fields.add_field_method_get("hasFile", |_, this| {
            Ok(!this.ctx.borrow().filename.is_empty())
        });
        fields.add_field_method_get("hasChanged", |_, this| Ok(this.ctx.borrow().has_changed));
        fields.add_field_method_get("tileCount", |_, this| {
            Ok(this
                .ctx
                .borrow()
                .map
                .as_ref()
                .map_or(0, |map| map.tiles.len() as i64))
        });
        fields.add_field_method_get("tiles", |lua, this| {
            // Iterator function: `for tile in map.tiles do ... end`
            // (the original yields the tile twice, as key and
            // value). `LuaMapTileIterator` walks the live map in
            // `MapIterator` hex-tree order, so each call resumes
            // after the last position yielded: tiles created
            // ahead of the walk still appear, deleted ones drop
            // out. (The original iterator holds raw node pointers;
            // mutating the tree mid-walk is undefined there.)
            let ctx = Rc::clone(&this.ctx);
            let last = Rc::new(RefCell::new(None::<Position>));
            lua.create_function(move |lua, ()| {
                let next = {
                    let borrowed = ctx.borrow();
                    let last_key = last.borrow().map(map_iterator_key);
                    borrowed.map.as_ref().and_then(|map| {
                        map.tiles
                            .keys()
                            .copied()
                            .filter(|position| {
                                last_key
                                    .as_ref()
                                    .map_or(true, |key| map_iterator_key(*position) > *key)
                            })
                            .min_by_key(|position| map_iterator_key(*position))
                    })
                };
                match next {
                    Some(position) => {
                        *last.borrow_mut() = Some(position);
                        let tile = lua.create_userdata(LuaTile {
                            ctx: Rc::clone(&ctx),
                            position,
                        })?;
                        Ok((Value::UserData(tile.clone()), Value::UserData(tile)))
                    }
                    None => Ok((Value::Nil, Value::Nil)),
                }
            })
        });
        fields.add_field_method_get("spawns", |lua, this| {
            // `LuaMapSpawnIterator` over `spawnsMonster`, a
            // `std::set<Position>` (z, then y, then x; duplicates
            // impossible): each call returns `getTile(center)`,
            // which is nil — ending a for-loop, though a manual
            // call resumes — when no tile sits at the centre.
            let ctx = Rc::clone(&this.ctx);
            let last = Rc::new(RefCell::new(None::<Position>));
            lua.create_function(move |lua, ()| {
                let next = {
                    let borrowed = ctx.borrow();
                    let last = *last.borrow();
                    borrowed.map.as_ref().and_then(|map| {
                        map.monster_spawns
                            .iter()
                            .map(|area| area.center)
                            .filter(|center| last.map_or(true, |last| *center > last))
                            .min()
                            .map(|center| (center, map.tiles.contains_key(&center)))
                    })
                };
                match next {
                    Some((position, true)) => {
                        *last.borrow_mut() = Some(position);
                        Ok(Value::UserData(lua.create_userdata(LuaTile {
                            ctx: Rc::clone(&ctx),
                            position,
                        })?))
                    }
                    Some((position, false)) => {
                        *last.borrow_mut() = Some(position);
                        Ok(Value::Nil)
                    }
                    None => Ok(Value::Nil),
                }
            })
        });
    }

    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("getTile", |lua, this, args: MultiValue| {
            // `sol::overload` of (int, int, int) and (Position):
            // anything else matches neither and sol2 raises.
            let args: Vec<Value> = args.into_iter().collect();
            let Some(position) = position_from_args(&args) else {
                return Err(lua_error(
                    "sol: no matching function call takes this number of arguments and the specified types",
                ));
            };
            let exists = this
                .ctx
                .borrow()
                .map
                .as_ref()
                .is_some_and(|map| map.tiles.contains_key(&position));
            if exists {
                Ok(Value::UserData(lua.create_userdata(LuaTile {
                    ctx: Rc::clone(&this.ctx),
                    position,
                })?))
            } else {
                Ok(Value::Nil)
            }
        });
        methods.add_method("getOrCreateTile", |lua, this, args: MultiValue| {
            // Variadic in the original: one Position, or three
            // values read with `as<int>` (a non-number converts
            // to 0 through `lua_tointeger`); any other arity
            // throws its own message.
            let args: Vec<Value> = args.into_iter().collect();
            let position = match &args[..] {
                [Value::UserData(data)] if data.is::<LuaPosition>() => {
                    data.borrow::<LuaPosition>().map(|pos| pos.0).ok()
                }
                [x, y, z] => Some(Position::new(
                    sol_int(x).unwrap_or(0),
                    sol_int(y).unwrap_or(0),
                    sol_int(z).unwrap_or(0),
                )),
                _ => None,
            };
            let Some(position) = position else {
                return Err(lua_error("getOrCreateTile expects (x, y, z) or (Position)"));
            };
            let mut ctx = this.ctx.borrow_mut();
            let Some(map) = ctx.map.as_mut() else {
                return Ok(Value::Nil);
            };
            map.tiles.entry(position).or_default();
            drop(ctx);
            Ok(Value::UserData(lua.create_userdata(LuaTile {
                ctx: Rc::clone(&this.ctx),
                position,
            })?))
        });
        methods.add_meta_method(MetaMethod::ToString, |_, this, ()| {
            let ctx = this.ctx.borrow();
            Ok(match &ctx.map {
                None => "Map(invalid)".to_owned(),
                Some(map) => format!("Map(\"{}\", {}x{})", ctx.map_name, map.width, map.height),
            })
        });
    }
}

// ---------------------------------------------------------------------
// Selection handle (`lua_api_selection.cpp`)

#[derive(Clone)]
struct LuaSelection {
    ctx: SharedLuaEditorContext,
}

impl LuaSelection {
    fn bounds(&self) -> (Position, Position) {
        let ctx = self.ctx.borrow();
        // Original sentinels: min starts at (0x10000, 0x10000, 0x10),
        // max at (0, 0, 0); an empty selection keeps them.
        let mut min = Position::new(0x10000, 0x10000, 0x10);
        let mut max = Position::new(0, 0, 0);
        for pos in ctx.selection.iter() {
            min.x = min.x.min(pos.x);
            min.y = min.y.min(pos.y);
            min.z = min.z.min(pos.z);
            max.x = max.x.max(pos.x);
            max.y = max.y.max(pos.y);
            max.z = max.z.max(pos.z);
        }
        (min, max)
    }
}

impl UserData for LuaSelection {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        fields.add_field_method_get("isEmpty", |_, this| {
            Ok(this.ctx.borrow().selection.is_empty())
        });
        fields.add_field_method_get("size", |_, this| Ok(this.ctx.borrow().selection.len()));
        fields.add_field_method_get("isBusy", |_, this| {
            Ok(this.ctx.borrow().selection_session.is_some())
        });
        fields.add_field_method_get("tiles", |lua, this| {
            let table = lua.create_table()?;
            let positions: Vec<Position> = this.ctx.borrow().selection.iter().collect();
            for (index, position) in positions.into_iter().enumerate() {
                table.set(
                    index + 1,
                    LuaTile {
                        ctx: Rc::clone(&this.ctx),
                        position,
                    },
                )?;
            }
            Ok(table)
        });
        fields.add_field_method_get("bounds", |lua, this| {
            let table = lua.create_table()?;
            if !this.ctx.borrow().selection.is_empty() {
                let (min, max) = this.bounds();
                table.set("min", LuaPosition(min))?;
                table.set("max", LuaPosition(max))?;
            }
            Ok(table)
        });
        fields.add_field_method_get("minPosition", |_, this| Ok(LuaPosition(this.bounds().0)));
        fields.add_field_method_get("maxPosition", |_, this| Ok(LuaPosition(this.bounds().1)));
    }

    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        // `Selection::start`/`finish`: a real session, so the
        // changes between them land on the history as one
        // ACTION_SELECT batch. Starting twice keeps the first
        // session (the original would leak/overwrite its batch).
        methods.add_method("start", |_, this, ()| {
            let mut ctx = this.ctx.borrow_mut();
            if ctx.selection_session.is_none() {
                ctx.selection_session =
                    Some(SelectionSession::start(&ctx.selection, ActionKind::Select));
            }
            Ok(())
        });
        methods.add_method("finish", |_, this, ()| {
            let mut ctx = this.ctx.borrow_mut();
            if let Some(session) = ctx.selection_session.take() {
                let LuaEditorContext {
                    selection, history, ..
                } = &mut *ctx;
                session.finish_into(selection, history);
            }
            Ok(())
        });
        methods.add_method("clear", |_, this, ()| {
            let mut ctx = this.ctx.borrow_mut();
            ctx.selection.clear();
            ctx.sync_selection_flags();
            Ok(())
        });
        methods.add_method("add", |_, this, args: MultiValue| {
            selection_add_remove(this, args, true);
            Ok(())
        });
        methods.add_method("remove", |_, this, args: MultiValue| {
            selection_add_remove(this, args, false);
            Ok(())
        });
        methods.add_meta_method(MetaMethod::ToString, |_, this, ()| {
            Ok(format!(
                "Selection(size={})",
                this.ctx.borrow().selection.len()
            ))
        });
    }
}

fn selection_add_remove(selection: &LuaSelection, args: MultiValue, add: bool) {
    let args: Vec<Value> = args.into_iter().collect();
    let mut ctx = selection.ctx.borrow_mut();
    match args.as_slice() {
        [Value::UserData(tile)] => {
            if let Ok(tile) = tile.borrow::<LuaTile>() {
                if add {
                    // `Tile::select` takes nothing from an empty
                    // tile, so it never enters the selection.
                    if ctx
                        .map
                        .as_ref()
                        .is_some_and(|map| Selection::has_selectable_entities(map, tile.position))
                    {
                        ctx.selection.insert(tile.position);
                    }
                } else {
                    ctx.selection.remove(tile.position);
                }
                ctx.sync_selection_flags();
            }
        }
        [Value::UserData(tile), Value::UserData(item)] => {
            if let (Ok(tile), Ok(item)) = (tile.borrow::<LuaTile>(), item.borrow::<LuaItem>()) {
                // `Selection::add(tile, item)` selects only the
                // item, not the whole tile — except a border item
                // under `BORDER_IS_GROUND`, which also selects
                // (and on remove deselects) the ground and the
                // leading border run (`Tile::selectGround`).
                {
                    let LuaEditorContext {
                        selection,
                        map,
                        items,
                        border_is_ground,
                        ..
                    } = &mut *ctx;
                    let is_border = |id: u16| items.get(id).is_some_and(|item| item.is_border);
                    if let Some(map) = map.as_ref() {
                        if add {
                            selection.add_entity_with_borders(
                                map,
                                tile.position,
                                item_entity(item.loc),
                                *border_is_ground,
                                &is_border,
                            );
                        } else {
                            selection.remove_entity_with_borders(
                                map,
                                tile.position,
                                item_entity(item.loc),
                                *border_is_ground,
                                &is_border,
                            );
                        }
                    }
                }
                ctx.sync_selection_flags();
            }
        }
        _ => {}
    }
}

// ---------------------------------------------------------------------
// Editor handle + app table (`lua_api_app.cpp`)

#[derive(Clone)]
struct LuaEditor {
    ctx: SharedLuaEditorContext,
}

impl UserData for LuaEditor {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        fields.add_field_method_get("historyIndex", |_, this| {
            Ok(this.ctx.borrow().history.current_index())
        });
        fields.add_field_method_get("historySize", |_, this| Ok(this.ctx.borrow().history.len()));
    }

    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("undo", |_, this, ()| {
            let mut ctx = this.ctx.borrow_mut();
            let LuaEditorContext {
                map,
                history,
                selection,
                has_changed,
                refresh_count,
                ..
            } = &mut *ctx;
            if let Some(map) = map.as_mut() {
                if history.can_undo() {
                    history.undo_with(map, selection);
                    *has_changed = true;
                    *refresh_count += 1;
                }
            }
            ctx.sync_selection_flags();
            Ok(())
        });
        methods.add_method("redo", |_, this, ()| {
            let mut ctx = this.ctx.borrow_mut();
            let LuaEditorContext {
                map,
                history,
                selection,
                has_changed,
                refresh_count,
                ..
            } = &mut *ctx;
            if let Some(map) = map.as_mut() {
                if history.can_redo() {
                    history.redo_with(map, selection);
                    *has_changed = true;
                    *refresh_count += 1;
                }
            }
            ctx.sync_selection_flags();
            Ok(())
        });
        methods.add_method("canUndo", |_, this, ()| {
            Ok(this.ctx.borrow().history.can_undo())
        });
        methods.add_method("canRedo", |_, this, ()| {
            Ok(this.ctx.borrow().history.can_redo())
        });
        methods.add_method("getHistory", |lua, this, ()| {
            let table = lua.create_table()?;
            let ctx = this.ctx.borrow();
            // Original lists batches only (no synthetic Open Map row),
            // index 1-based over the queue.
            for (index, entry) in ctx.history.entries().into_iter().skip(1).enumerate() {
                let row = lua.create_table()?;
                row.set("index", index + 1)?;
                row.set("name", entry.label)?;
                table.set(index + 1, row)?;
            }
            Ok(table)
        });
        methods.add_method("goToHistory", |_, this, target: i64| {
            let mut ctx = this.ctx.borrow_mut();
            let LuaEditorContext {
                map,
                history,
                selection,
                has_changed,
                refresh_count,
                ..
            } = &mut *ctx;
            if let Some(map) = map.as_mut() {
                let target = target.clamp(0, history.len() as i64) as usize;
                // Undo/redo steps mark the map changed; landing
                // on the current index only refreshes.
                if target != history.current_index() {
                    *has_changed = true;
                }
                history.goto_with(map, target, selection);
                *refresh_count += 1;
            }
            ctx.sync_selection_flags();
            Ok(())
        });
    }
}

fn transaction_begin(ctx: &SharedLuaEditorContext) -> Result<()> {
    let mut ctx = ctx.borrow_mut();
    if ctx.transaction.is_some() {
        return Err(lua_error("Transaction already in progress"));
    }
    let Some(map) = &ctx.map else {
        return Err(lua_error("No editor or action queue available"));
    };
    let lists_before = MapLists::capture(map);
    let selection_before = ctx.selection.clone();
    ctx.transaction = Some(Transaction {
        marked: Vec::new(),
        lists_before,
        selection_before,
    });
    Ok(())
}

fn transaction_commit(ctx: &SharedLuaEditorContext) {
    let mut ctx = ctx.borrow_mut();
    let Some(transaction) = ctx.transaction.take() else {
        return;
    };
    let Some(map) = &ctx.map else {
        return;
    };
    // Only marked tiles enter the action, and only while they
    // still exist: a marked tile deleted inside the
    // transaction is skipped, so undo does not restore it.
    // A marked tile whose net change is nil still counts —
    // the original adds a Change per marked tile, so the
    // batch lands in history and marks the map changed.
    let changes: Vec<TileChange> = transaction
        .marked
        .into_iter()
        .filter_map(|(position, before)| {
            map.tiles.get(&position).map(|after| TileChange {
                position,
                before: Some(before),
                after: Some(after.clone()),
            })
        })
        .collect();
    let map_after = MapLists::capture(map);
    let (selection_before, selection_after) = if transaction.selection_before != ctx.selection {
        (
            Some(transaction.selection_before),
            Some(ctx.selection.clone()),
        )
    } else {
        (None, None)
    };
    // The transaction name is never read in the original:
    // the batch label is the ACTION_LUA_SCRIPT label.
    let action = Action {
        kind: ActionKind::LuaScript,
        label: "Lua Script".to_owned(),
        owner: 0,
        changes,
        map_before: Some(transaction.lists_before),
        map_after: Some(map_after),
        selection_before,
        selection_after,
    };
    if !action.is_empty() {
        ctx.history.push(action);
        ctx.mark_changed();
        ctx.refresh_count += 1;
    }
}

fn transaction_rollback(ctx: &SharedLuaEditorContext) {
    let mut ctx = ctx.borrow_mut();
    let Some(transaction) = ctx.transaction.take() else {
        return;
    };
    // Swap the marked snapshots back; unmarked mutations
    // (and tiles created but never marked) stay, as in the
    // original. A marked tile deleted inside the transaction
    // comes back. Selection entries on swapped-out tiles
    // drop (`updateTileMetadata`).
    let deselect: Vec<Position> = transaction
        .marked
        .iter()
        .map(|(position, _)| *position)
        .filter(|position| ctx.selection.contains(*position))
        .collect();
    if let Some(map) = &mut ctx.map {
        for (position, snapshot) in transaction.marked {
            map.tiles.insert(position, snapshot);
        }
        transaction.lists_before.apply(map);
    }
    for position in deselect {
        ctx.selection.remove(position);
    }
    ctx.sync_selection_flags();
}

/// `parseAlertOptions`: a string (numbers count, `is<string>`)
/// is the message; a table reads title/text/buttons with
/// sol2 `get<string>` conversions (numbers convert, other
/// types throw); anything else goes through `tostring`.
fn parse_alert(lua: &Lua, arg: &Value) -> Result<LuaAlert> {
    let mut alert = LuaAlert {
        title: "Script".to_owned(),
        message: String::new(),
        buttons: Vec::new(),
    };
    match arg {
        Value::String(_) | Value::Integer(_) | Value::Number(_) => {
            alert.message = sol_string_arg(arg)?;
            alert.buttons.push("OK".to_owned());
        }
        Value::Table(table) => {
            let title = table.get::<Value>("title")?;
            if !matches!(title, Value::Nil) {
                alert.title = sol_string_arg(&title)?;
            }
            let text = table.get::<Value>("text")?;
            if !matches!(text, Value::Nil) {
                alert.message = sol_string_arg(&text)?;
            }
            let buttons = table.get::<Value>("buttons")?;
            if !matches!(buttons, Value::Nil) {
                let Value::Table(btns) = buttons else {
                    return Err(lua_error(
                        "sol: no matching function call takes this number of arguments and the specified types",
                    ));
                };
                // `btns.size()` is the Lua length; nil holes in
                // range are skipped (`valid()`), numbers convert.
                for index in 1..=btns.len()? {
                    let value = btns.get::<Value>(index)?;
                    if !matches!(value, Value::Nil) {
                        alert.buttons.push(sol_string_arg(&value)?);
                    }
                }
            }
            if alert.buttons.is_empty() {
                alert.buttons.push("OK".to_owned());
            }
        }
        other => {
            if let Ok(tostring) = lua.globals().get::<Function>("tostring") {
                alert.message = tostring.call(other.clone()).unwrap_or_default();
            }
            alert.buttons.push("OK".to_owned());
        }
    }
    Ok(alert)
}

/// Whether a suspended script yielded at `app.yield`.
pub fn is_yield_marker(yielded: &Value) -> bool {
    matches!(yielded, Value::Table(table)
        if table.get::<bool>("__rme_yield").ok() == Some(true))
}

/// The alert a suspended script yielded, if the yielded
/// value is the alert wrapper's marker table.
pub fn alert_for_yield(yielded: &Value) -> Option<LuaAlert> {
    let Value::Table(table) = yielded else {
        return None;
    };
    if table.get::<bool>("__rme_alert").ok() != Some(true) {
        return None;
    }
    let buttons = table
        .get::<Table>("buttons")
        .map(|btns| {
            btns.sequence_values::<String>()
                .flatten()
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    Some(LuaAlert {
        title: table.get("title").unwrap_or_default(),
        message: table.get("message").unwrap_or_default(),
        buttons,
    })
}

fn storage_table(lua: &Lua, ctx: &SharedLuaEditorContext, name: &str) -> Result<Table> {
    let table = lua.create_table()?;
    // `SCRIPT_DIR` reads through sol2 string conversion when
    // present (numbers convert, other types throw).
    let script_dir = match lua.globals().get::<Value>("SCRIPT_DIR")? {
        Value::Nil => ".".to_owned(),
        value => sol_string_arg(&value)?,
    };
    // `std::filesystem::path::is_absolute` on the original's
    // Windows builds also catches drive/UNC paths.
    let windows_absolute = name.starts_with("\\\\")
        || (name.len() >= 3
            && name.as_bytes()[0].is_ascii_alphabetic()
            && name.as_bytes()[1] == b':'
            && matches!(name.as_bytes()[2], b'/' | b'\\'));
    if name.contains("..") || PathBuf::from(name).is_absolute() || windows_absolute {
        // Original prints a security line and returns an empty table.
        eprintln!("[Lua Security] Blocked unsafe path in app.storage: {name}");
        return Ok(table);
    }
    let filename = if name.contains('.') {
        name.to_owned()
    } else {
        format!("{name}.json")
    };
    let path = format!("{script_dir}/{filename}");
    table.set("path", path.clone())?;
    let load_path = path.clone();
    table.set(
        "load",
        lua.create_function(move |lua, _args: MultiValue| {
            let Ok(content) = std::fs::read_to_string(&load_path) else {
                return Ok(Value::Nil);
            };
            if content.is_empty() {
                return Ok(Value::Nil);
            }
            let Ok(json) = lua.globals().get::<Table>("json") else {
                return Ok(Value::Nil);
            };
            let Ok(decode) = json.get::<Function>("decode") else {
                return Ok(Value::Nil);
            };
            Ok(decode.call::<Value>(content).unwrap_or(Value::Nil))
        })?,
    )?;
    let save_path = path.clone();
    table.set(
        "save",
        lua.create_function(move |lua, args: MultiValue| {
            let args: Vec<Value> = args.into_iter().collect();
            // Original: `second` wins when present and non-nil
            // (method-call shape `storage:save(data)`).
            let data = match args.as_slice() {
                [_, second, ..] if !matches!(second, Value::Nil) => second.clone(),
                [first, ..] => first.clone(),
                [] => return Ok(false),
            };
            if matches!(data, Value::Nil) {
                return Ok(false);
            }
            let content = match &data {
                Value::String(_) | Value::Integer(_) | Value::Number(_) => sol_string_arg(&data)?,
                _ => {
                    let Ok(json) = lua.globals().get::<Table>("json") else {
                        return Ok(false);
                    };
                    let Ok(encode) = json.get::<Function>("encode_pretty") else {
                        return Ok(false);
                    };
                    // `result.get<std::string>()`: a numeric
                    // encode result converts, other types fail
                    // the save.
                    match encode.call::<Value>(data) {
                        Ok(value) => match sol_string_arg(&value) {
                            Ok(content) => content,
                            Err(_) => return Ok(false),
                        },
                        Err(_) => return Ok(false),
                    }
                }
            };
            // `std::ofstream` truncates on open and the write
            // itself is unchecked: only an unopenable path
            // fails the save.
            use std::io::Write;
            match std::fs::File::create(&save_path) {
                Ok(mut file) => {
                    let _ = file.write_all(content.as_bytes());
                    Ok(true)
                }
                Err(_) => Ok(false),
            }
        })?,
    )?;
    table.set(
        "clear",
        lua.create_function(move |_, _args: MultiValue| Ok(std::fs::remove_file(&path).is_ok()))?,
    )?;
    let _ = ctx;
    Ok(table)
}

// ---------------------------------------------------------------------
// Brush handle + Brushes namespace (`lua_api_brush.cpp`)
//
// The original's `g_brushes` is a `std::multimap<std::string, Brush*>`
// filled in construction order, and `Brush.id` is the construction
// counter (`Brush::Brush` assigns `++id_counter`, never reset by
// `Brushes::clear`). Here the catalog is rebuilt from the context
// on every access in that same order — materials/tileset brushes
// as recorded during the materials load (`BrushConstruction`),
// then the `Brushes::init` built-in tools, then the remaining raw
// brushes (`populateRawBrushes`: every non-metaitem type), monster
// brushes (`createOtherTileset`) and NPC brushes
// (`createNpcTileset`), the last two in lower-cased name order —
// and ids are assigned from the context's persistent counter the
// first time a brush appears, so a brush added later (an imported
// or newly-missing creature type) takes the next id without
// renumbering the rest, exactly as a later construction would.
// A `Brush` handle is a key into the catalog; a brush that vanished
// (materials reloaded) reads as the original's null pointer.
// Deviations: a creature type added after the load gets its brush
// on the next catalog access instead of the next
// `createOtherTileset`, and the OT monster/NPC import's duplicate
// brush (constructed without being stored on the type, so
// `createOtherTileset` constructs a second) is not reproduced.

#[derive(Clone, Default)]
struct BrushInfo {
    key: String,
    id: u32,
    name: String,
    type_name: &'static str,
    look_id: i32,
    can_drag: bool,
    can_smear: bool,
    needs_borders: bool,
    one_size: bool,
    max_variation: i32,
    visible: bool,
    is_raw: bool,
    is_doodad: bool,
    is_terrain: bool,
    is_ground: bool,
    is_wall: bool,
    is_table: bool,
    is_carpet: bool,
    is_door: bool,
    is_creature: bool,
    is_spawn: bool,
    is_house: bool,
    is_eraser: bool,
}

impl BrushInfo {
    fn new(key: &str, name: &str, type_name: &'static str) -> Self {
        Self {
            key: key.to_owned(),
            name: name.to_owned(),
            type_name,
            // `Brush::canSmear` defaults to true.
            can_smear: true,
            ..Self::default()
        }
    }
}

/// The `Brushes::init` tools, in registration order, with the
/// `EDITOR_SPRITE_*` look ids (`sprites.h`, from -1000) and the
/// per-class capability overrides.
fn builtin_brushes() -> Vec<BrushInfo> {
    let mut brushes = Vec::new();
    let mut add = |brush: BrushInfo| brushes.push(brush);
    let base = |key: &str, name: &str, type_name: &'static str, look_id: i32| {
        let mut brush = BrushInfo::new(key, name, type_name);
        brush.look_id = look_id;
        brush
    };
    // OptionalBorderBrush: canDrag.
    let mut b = base(
        "builtin:optional_border",
        "Optional Border Tool",
        "optional_border",
        -985,
    );
    b.can_drag = true;
    add(b);
    // EraserBrush: needBorders + canDrag.
    let mut b = base("builtin:eraser", "Eraser", "eraser", -984);
    b.can_drag = true;
    b.needs_borders = true;
    b.is_eraser = true;
    add(b);
    // SpawnMonsterBrush: canDrag, no smear, one size. `isSpawn` is
    // the only Lua type flag it sets.
    let mut b = base("builtin:spawn_monster", "SpawnMonster Brush", "spawn", 0);
    b.can_drag = true;
    b.can_smear = false;
    b.one_size = true;
    b.is_spawn = true;
    add(b);
    // SpawnNpcBrush: same capabilities, but `getBrushTypeName` has
    // no `isSpawnNpc` branch, so its type reads "unknown".
    let mut b = base("builtin:spawn_npc", "Spawn Npc Brush", "unknown", 0);
    b.can_drag = true;
    b.can_smear = false;
    b.one_size = true;
    add(b);
    // DoorBrush kinds: one size, no drag.
    for (key, name, look_id) in [
        ("builtin:door_normal", "Normal door brush", -979),
        ("builtin:door_locked", "Locked door brush", -978),
        ("builtin:door_magic", "Magic door brush", -977),
        ("builtin:door_quest", "Quest door brush", -976),
        ("builtin:door_hatch", "Hatch window brush", -974),
        ("builtin:door_window", "Window brush", -975),
    ] {
        let mut b = base(key, name, "door", look_id);
        b.one_size = true;
        b.is_door = true;
        add(b);
    }
    // HouseBrush: canDrag.
    let mut b = base("builtin:house", "House Brush", "house", 0);
    b.can_drag = true;
    b.is_house = true;
    add(b);
    // HouseExitBrush: no drag/smear, one size; no Lua type flag.
    let mut b = base("builtin:house_exit", "House Exit Brush", "house_exit", 0);
    b.can_smear = false;
    b.one_size = true;
    add(b);
    // WaypointBrush: no drag/smear, one size.
    let mut b = base("builtin:waypoint", "Waypoint Brush", "waypoint", 0);
    b.can_smear = false;
    b.one_size = true;
    add(b);
    // FlagBrush kinds: canDrag.
    for (key, name, look_id) in [
        ("builtin:pz", "PZ brush (0x01)", -983),
        ("builtin:nopvp", "No combat zone brush (0x04)", -980),
        ("builtin:nolog", "No logout zone brush (0x08)", -981),
        ("builtin:pvpz", "PVP Zone brush (0x10)", -982),
    ] {
        let mut b = base(key, name, "flag", look_id);
        b.can_drag = true;
        add(b);
    }
    // ZoneBrush extends FlagBrush (canDrag, type "flag").
    let mut b = base("builtin:zone", "Zone Brush", "flag", 0);
    b.can_drag = true;
    add(b);
    brushes
}

/// A materials brush of the given construction `kind` (the exact
/// `type` string that constructed it; a manually built database
/// passes the definition's own kind).
fn materials_brush(
    ctx: &LuaEditorContext,
    def: &rme_data::BrushDef,
    kind: &str,
) -> Option<BrushInfo> {
    let mut brush = BrushInfo::new(&format!("materials:{}", def.name), &def.name, "unknown");
    brush.look_id = ctx.items.brush_look_id(def).unwrap_or(0) as i32;
    match kind.to_ascii_lowercase().as_str() {
        // GroundBrush : TerrainBrush (needBorders + canDrag).
        "ground" | "border" => {
            brush.type_name = "ground";
            brush.is_ground = true;
            brush.is_terrain = true;
            brush.can_drag = true;
            brush.needs_borders = true;
        }
        // WallBrush : TerrainBrush, canSmear false. A wall
        // decoration is also `isWall`, which `getBrushTypeName`
        // checks before `isWallDecoration`, so its type reads
        // "wall" too.
        "wall" | "wall decoration" => {
            brush.type_name = "wall";
            brush.is_wall = true;
            brush.is_terrain = true;
            brush.can_drag = true;
            brush.can_smear = false;
            brush.needs_borders = true;
        }
        "carpet" => {
            brush.type_name = "carpet";
            brush.is_carpet = true;
            brush.can_drag = true;
            brush.needs_borders = true;
        }
        // TableBrush: needBorders, canDrag stays false.
        "table" => {
            brush.type_name = "table";
            brush.is_table = true;
            brush.needs_borders = true;
        }
        // DoodadBrush: canSmear is `draggable`.
        "doodad" => {
            brush.type_name = "doodad";
            brush.is_doodad = true;
            brush.can_smear = def.draggable;
            brush.one_size = def.one_size;
            brush.max_variation = def.doodad_alternatives.len() as i32;
        }
        // Unknown kind: the original loader warns and creates no
        // brush at all.
        _ => return None,
    }
    Some(brush)
}

fn raw_brush(item: &rme_data::ItemType) -> BrushInfo {
    let mut brush = BrushInfo::new(&format!("raw:{}", item.id), &item.raw_brush_name(), "raw");
    brush.look_id = i32::from(item.id);
    brush.can_drag = true;
    // Tileset-created and `populateRawBrushes` raw brushes are
    // both flagged visible.
    brush.visible = true;
    brush.is_raw = true;
    brush
}

/// MonsterBrush: no drag, smear, one size, look 0.
fn monster_brush(monster: &rme_data::CreatureType) -> BrushInfo {
    let mut brush = BrushInfo::new(
        &format!("monster:{}", monster.name.to_ascii_lowercase()),
        &monster.name,
        "creature",
    );
    brush.one_size = true;
    brush.visible = true;
    brush.is_creature = true;
    brush
}

/// NpcBrush: same capabilities; `getBrushTypeName` has no `isNpc`
/// branch and Lua exposes no isNpc flag, so "unknown".
fn npc_brush(npc: &rme_data::CreatureType) -> BrushInfo {
    let mut brush = BrushInfo::new(
        &format!("npc:{}", npc.name.to_ascii_lowercase()),
        &npc.name,
        "unknown",
    );
    brush.one_size = true;
    brush.visible = true;
    brush
}

/// The full `g_brushes` catalog for this context, construction
/// order, with ids from the context's construction counter.
fn brush_catalog(ctx: &mut LuaEditorContext) -> Vec<BrushInfo> {
    let mut brushes: Vec<BrushInfo> = Vec::new();
    let push = |brushes: &mut Vec<BrushInfo>, brush: BrushInfo| {
        if !brushes.iter().any(|existing| existing.key == brush.key) {
            brushes.push(brush);
        }
    };
    if let Some(materials) = &ctx.materials {
        if materials.brush_construction.is_empty() {
            // Manually built database (no recorded load): the
            // definitions in order, tileset-listed ones visible.
            let visible: BTreeSet<&str> = materials
                .tilesets
                .iter()
                .flat_map(|tileset| {
                    tileset
                        .terrain_entries
                        .iter()
                        .chain(&tileset.doodad_entries)
                        .chain(&tileset.item_entries)
                        .chain(&tileset.raw_entries)
                        .chain(tileset.other_entries.iter().map(|(_, entry)| entry))
                        .filter_map(|entry| match entry {
                            rme_data::TilesetEntry::Brush(name) => Some(name.as_str()),
                            rme_data::TilesetEntry::Item(_) => None,
                        })
                })
                .collect();
            for def in &materials.brushes {
                if let Some(mut brush) = materials_brush(ctx, def, &def.kind.clone()) {
                    brush.visible = visible.contains(def.name.as_str());
                    push(&mut brushes, brush);
                }
            }
        } else {
            for event in &materials.brush_construction {
                match event {
                    rme_data::BrushConstruction::Brush { name, kind } => {
                        if let Some(def) = materials.brushes.iter().find(|def| def.name == *name) {
                            if let Some(brush) = materials_brush(ctx, def, kind) {
                                push(&mut brushes, brush);
                            }
                        }
                    }
                    rme_data::BrushConstruction::RawRange { from, to } => {
                        // `TilesetCategory::loadBrush`: a raw brush
                        // per existing type, metaitems included.
                        for id in *from..=(*to).min(u32::from(u16::MAX)) {
                            if let Some(item) = ctx.items.get(id as u16) {
                                if item.id != 0 {
                                    push(&mut brushes, raw_brush(item));
                                }
                            }
                        }
                    }
                    rme_data::BrushConstruction::Monster(name) => {
                        if let Some(monster) = ctx.monsters.get(name) {
                            push(&mut brushes, monster_brush(monster));
                        }
                    }
                    rme_data::BrushConstruction::Npc(name) => {
                        if let Some(npc) = ctx.npcs.get(name) {
                            push(&mut brushes, npc_brush(npc));
                        }
                    }
                    rme_data::BrushConstruction::TilesetBrush(name) => {
                        // `getBrush` + `flagAsVisible`: only a
                        // brush that already exists is flagged.
                        if let Some(brush) = brushes.iter_mut().find(|brush| brush.name == *name) {
                            brush.visible = true;
                        }
                    }
                }
            }
        }
    }
    for brush in builtin_brushes() {
        push(&mut brushes, brush);
    }
    // `populateRawBrushes`: every remaining non-metaitem type, in
    // id order (`ItemDatabase::iter` is id-ordered).
    for item in ctx.items.iter() {
        if item.id != 0 && !item.is_metaitem {
            push(&mut brushes, raw_brush(item));
        }
    }
    // `createOtherTileset` / `createNpcTileset`: the remaining
    // types in lower-cased name order (the database map order).
    for monster in ctx.monsters.iter() {
        push(&mut brushes, monster_brush(monster));
    }
    for npc in ctx.npcs.iter() {
        push(&mut brushes, npc_brush(npc));
    }
    // Construction ids: stable per brush, assigned in catalog
    // order to brushes seen for the first time; vanished brushes
    // are forgotten, so a later reappearance is a new
    // construction with a fresh id.
    ctx.brush_ids
        .retain(|key, _| brushes.iter().any(|brush| &brush.key == key));
    for brush in &mut brushes {
        brush.id = *ctx.brush_ids.entry(brush.key.clone()).or_insert_with(|| {
            ctx.brush_id_counter = ctx.brush_id_counter.wrapping_add(1);
            ctx.brush_id_counter
        });
    }
    brushes
}

/// `Brushes::getBrush`: exact name, first constructed among equals
/// (`std::multimap::find`).
fn find_brush(ctx: &mut LuaEditorContext, name: &str) -> Option<BrushInfo> {
    brush_catalog(ctx)
        .into_iter()
        .find(|brush| brush.name == name)
}

/// The current brush (`g_gui.GetCurrentBrush`) from `brush_name`:
/// a brush name, or the `raw:<id>` marker `app.selectRaw` stores.
fn current_brush(ctx: &mut LuaEditorContext) -> Option<BrushInfo> {
    let name = ctx.brush_name.clone()?;
    if let Some(id) = name.strip_prefix("raw:") {
        let key = format!("raw:{id}");
        return brush_catalog(ctx).into_iter().find(|b| b.key == key);
    }
    find_brush(ctx, &name)
}

#[derive(Clone)]
struct LuaBrush {
    ctx: SharedLuaEditorContext,
    key: String,
}

impl LuaBrush {
    fn info(&self) -> Option<BrushInfo> {
        brush_catalog(&mut self.ctx.borrow_mut())
            .into_iter()
            .find(|brush| brush.key == self.key)
    }
}

impl UserData for LuaBrush {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        // Read-only properties; a vanished brush reads as the
        // original's null pointer (0/""/false, type "unknown").
        fields.add_field_method_get("id", |_, this| Ok(this.info().map_or(0, |b| b.id)));
        fields.add_field_method_get("name", |_, this| {
            Ok(this.info().map_or_else(String::new, |b| b.name))
        });
        fields.add_field_method_get("lookId", |_, this| Ok(this.info().map_or(0, |b| b.look_id)));
        fields.add_field_method_get("type", |_, this| {
            Ok(this.info().map_or("unknown", |b| b.type_name))
        });
        fields.add_field_method_get("canDrag", |_, this| {
            Ok(this.info().is_some_and(|b| b.can_drag))
        });
        fields.add_field_method_get("canSmear", |_, this| {
            Ok(this.info().is_some_and(|b| b.can_smear))
        });
        fields.add_field_method_get("needsBorders", |_, this| {
            Ok(this.info().is_some_and(|b| b.needs_borders))
        });
        fields.add_field_method_get("oneSizeFitsAll", |_, this| {
            Ok(this.info().is_some_and(|b| b.one_size))
        });
        fields.add_field_method_get("maxVariation", |_, this| {
            Ok(this.info().map_or(0, |b| b.max_variation))
        });
        fields.add_field_method_get("visibleInPalette", |_, this| {
            Ok(this.info().is_some_and(|b| b.visible))
        });
        fields.add_field_method_get("isRaw", |_, this| Ok(this.info().is_some_and(|b| b.is_raw)));
        fields.add_field_method_get("isDoodad", |_, this| {
            Ok(this.info().is_some_and(|b| b.is_doodad))
        });
        fields.add_field_method_get("isTerrain", |_, this| {
            Ok(this.info().is_some_and(|b| b.is_terrain))
        });
        fields.add_field_method_get("isGround", |_, this| {
            Ok(this.info().is_some_and(|b| b.is_ground))
        });
        fields.add_field_method_get("isWall", |_, this| {
            Ok(this.info().is_some_and(|b| b.is_wall))
        });
        fields.add_field_method_get("isTable", |_, this| {
            Ok(this.info().is_some_and(|b| b.is_table))
        });
        fields.add_field_method_get("isCarpet", |_, this| {
            Ok(this.info().is_some_and(|b| b.is_carpet))
        });
        fields.add_field_method_get("isDoor", |_, this| {
            Ok(this.info().is_some_and(|b| b.is_door))
        });
        fields.add_field_method_get("isCreature", |_, this| {
            Ok(this.info().is_some_and(|b| b.is_creature))
        });
        fields.add_field_method_get("isSpawn", |_, this| {
            Ok(this.info().is_some_and(|b| b.is_spawn))
        });
        fields.add_field_method_get("isHouse", |_, this| {
            Ok(this.info().is_some_and(|b| b.is_house))
        });
        fields.add_field_method_get("isEraser", |_, this| {
            Ok(this.info().is_some_and(|b| b.is_eraser))
        });
    }

    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_meta_method(MetaMethod::ToString, |_, this, ()| {
            Ok(match this.info() {
                None => "Brush(invalid)".to_owned(),
                Some(b) => format!("Brush(\"{}\", type={})", b.name, b.type_name),
            })
        });
    }
}

fn brush_value(lua: &Lua, ctx: &SharedLuaEditorContext, info: Option<BrushInfo>) -> Result<Value> {
    match info {
        None => Ok(Value::Nil),
        Some(info) => Ok(Value::UserData(lua.create_userdata(LuaBrush {
            ctx: Rc::clone(ctx),
            key: info.key,
        })?)),
    }
}

/// `registerBrush`: the `Brushes` namespace, `app.getBrush`/
/// `app.setBrush` (extending the `app` table `registerApp` made)
/// and the `BrushShape` enum (`gui_ids.h`: CIRCLE=0, SQUARE=1).
pub(crate) fn register_brush(lua: &Lua, ctx: &SharedLuaEditorContext) -> Result<()> {
    let brushes = lua.create_table()?;
    let c = Rc::clone(ctx);
    brushes.set(
        "get",
        lua.create_function(move |lua, name: Value| {
            // sol2 `const std::string&`: numbers convert.
            let name = sol_string_arg(&name)?;
            let info = find_brush(&mut c.borrow_mut(), &name);
            brush_value(lua, &c, info)
        })?,
    )?;
    let c = Rc::clone(ctx);
    brushes.set(
        "getNames",
        lua.create_function(move |lua, ()| {
            // `BrushMap` iteration: byte-wise by name, construction
            // order among equal names (stable sort).
            let mut catalog = brush_catalog(&mut c.borrow_mut());
            catalog.sort_by(|a, b| a.name.cmp(&b.name));
            let names = lua.create_table()?;
            for (index, brush) in catalog.iter().enumerate() {
                names.set(index + 1, brush.name.clone())?;
            }
            Ok(names)
        })?,
    )?;
    lua.globals().set("Brushes", brushes)?;

    let shape = lua.create_table()?;
    shape.set("CIRCLE", 0)?;
    shape.set("SQUARE", 1)?;
    lua.globals().set("BrushShape", shape)?;

    if let Ok(app) = lua.globals().get::<Table>("app") {
        // sol2's `set_function` raw-sets, bypassing the app property
        // setter (`__newindex` would swallow these keys).
        let metatable = app.metatable();
        app.set_metatable(None);
        let c = Rc::clone(ctx);
        app.set(
            "getBrush",
            lua.create_function(move |lua, ()| {
                let info = current_brush(&mut c.borrow_mut());
                brush_value(lua, &c, info)
            })?,
        )?;
        let c = Rc::clone(ctx);
        app.set(
            "setBrush",
            lua.create_function(move |_, name: Value| {
                let name = sol_string_arg(&name)?;
                let mut ctx = c.borrow_mut();
                match find_brush(&mut ctx, &name) {
                    Some(info) => {
                        // Raw brushes keep the `raw:<id>` marker so
                        // a same-named materials brush cannot shadow
                        // the selection.
                        ctx.brush_name = Some(if info.is_raw {
                            info.key.clone()
                        } else {
                            info.name.clone()
                        });
                        Ok(true)
                    }
                    None => Ok(false),
                }
            })?,
        )?;
        app.set_metatable(metatable);
    }
    Ok(())
}

pub(crate) fn register_app(lua: &Lua, ctx: &SharedLuaEditorContext) -> Result<()> {
    let app = lua.create_table()?;
    app.set("version", RME_VERSION)?;
    app.set("apiVersion", 1)?;

    // `app.alert`: the begin half parses/records and reports
    // whether a GUI host should show it modally; the Lua
    // wrapper yields the marker table so the script thread
    // suspends until the host answers (like Dialog:show).
    // Without a host — or off a yieldable thread, e.g. inside
    // a dialog/overlay callback — it returns 1 at once, as
    // if OK/Yes was pressed, and the host surfaces the
    // recorded alert after the callback.
    let c = Rc::clone(ctx);
    let alert_begin = lua.create_function(move |lua, arg: Value| {
        let alert = parse_alert(lua, &arg)?;
        let mut ctx = c.borrow_mut();
        ctx.alerts.push((
            alert.title.clone(),
            alert.message.clone(),
            alert.buttons.clone(),
        ));
        let table = lua.create_table()?;
        table.set("suspend", ctx.alert_host)?;
        table.set("title", alert.title)?;
        table.set("message", alert.message)?;
        let buttons = lua.create_table()?;
        for (index, button) in alert.buttons.iter().enumerate() {
            buttons.set(index + 1, button.clone())?;
        }
        table.set("buttons", buttons)?;
        Ok(table)
    })?;
    let alert_factory: Function = lua
        .load(
            r#"
            return function(begin)
                return function(arg)
                    local a = begin(arg)
                    if a.suspend and coroutine.isyieldable() then
                        return coroutine.yield({
                            __rme_alert = true,
                            title = a.title,
                            message = a.message,
                            buttons = a.buttons,
                        })
                    end
                    return 1
                end
            end
            "#,
        )
        .call(())?;
    let alert_fn: Function = alert_factory.call(alert_begin)?;
    app.set("alert", alert_fn)?;
    let c = Rc::clone(ctx);
    app.set(
        "hasMap",
        lua.create_function(move |_, ()| Ok(c.borrow().map.is_some()))?,
    )?;
    let c = Rc::clone(ctx);
    app.set(
        "refresh",
        lua.create_function(move |_, ()| {
            c.borrow_mut().refresh_count += 1;
            Ok(())
        })?,
    )?;
    let c = Rc::clone(ctx);
    app.set(
        "transaction",
        lua.create_function(move |_, (name, func): (Value, Value)| {
            // sol2 (string, function): numbers convert as the
            // name (which the original then ignores).
            let _name = sol_string_arg(&name)?;
            let Value::Function(func) = func else {
                return Err(lua_error(
                    "sol: no matching function call takes this number of arguments and the specified types",
                ));
            };
            if c.borrow().map.is_none() {
                return Err(lua_error("No map open"));
            }
            transaction_begin(&c)?;
            match func.call::<()>(()) {
                Ok(()) => {
                    transaction_commit(&c);
                    c.borrow_mut().refresh_count += 1;
                    Ok(())
                }
                Err(error) => {
                    transaction_rollback(&c);
                    Err(error)
                }
            }
        })?,
    )?;
    let c = Rc::clone(ctx);
    app.set(
        "setClipboard",
        lua.create_function(move |_, text: Value| {
            let text = sol_string_arg(&text)?;
            let mut ctx = c.borrow_mut();
            ctx.clipboard = text;
            ctx.clipboard_dirty = true;
            Ok(())
        })?,
    )?;
    let c = Rc::clone(ctx);
    app.set(
        "getDataDirectory",
        lua.create_function(move |_, ()| Ok(c.borrow().data_directory.clone()))?,
    )?;
    let c = Rc::clone(ctx);
    app.set(
        "addContextMenu",
        lua.create_function(move |_, (label, callback): (Value, Value)| {
            let label = sol_string_arg(&label)?;
            let Value::Function(callback) = callback else {
                return Err(lua_error(
                    "sol: no matching function call takes this number of arguments and the specified types",
                ));
            };
            c.borrow_mut().context_menus.push((label, callback));
            Ok(())
        })?,
    )?;
    let c = Rc::clone(ctx);
    app.set(
        "selectRaw",
        lua.create_function(move |_, item_id: Value| {
            // sol2 `int`, then `g_items[uint16_t]` truncation.
            let item_id = sol_int_arg(&item_id)? as u16;
            let mut ctx = c.borrow_mut();
            // The original selects only when a raw brush exists:
            // every non-metaitem type has one after
            // `populateRawBrushes`, a metaitem only when a tileset
            // created it (`has_raw`).
            if ctx
                .items
                .get(item_id)
                .is_some_and(|item| item.id != 0 && (!item.is_metaitem || item.has_raw))
            {
                ctx.brush_name = Some(format!("raw:{item_id}"));
            }
            Ok(())
        })?,
    )?;
    let c = Rc::clone(ctx);
    app.set(
        "setCameraPosition",
        lua.create_function(move |_, (x, y, z): (Value, Value, Value)| {
            let position = Position::new(sol_int_arg(&x)?, sol_int_arg(&y)?, sol_int_arg(&z)?);
            let mut ctx = c.borrow_mut();
            ctx.camera = position;
            ctx.camera_dirty = true;
            Ok(())
        })?,
    )?;
    let c = Rc::clone(ctx);
    app.set(
        "storage",
        lua.create_function(move |lua, name: Value| {
            storage_table(lua, &c, &sol_string_arg(&name)?)
        })?,
    )?;
    // `app.yield` (`wxTheApp->Yield(true)`): with a GUI host
    // the script suspends and the host resumes it next frame,
    // so the interface stays responsive; headless it is a
    // no-op, as with no wx app.
    let c = Rc::clone(ctx);
    let yield_begin = lua.create_function(move |_, ()| Ok(c.borrow().alert_host))?;
    let yield_factory: Function = lua
        .load(
            r#"
            return function(begin)
                return function()
                    if begin() and coroutine.isyieldable() then
                        coroutine.yield({__rme_yield = true})
                    end
                end
            end
            "#,
        )
        .call(())?;
    let yield_fn: Function = yield_factory.call(yield_begin)?;
    app.set("yield", yield_fn)?;
    app.set(
        "sleep",
        lua.create_function(|_, milliseconds: Value| {
            let milliseconds = sol_int_arg(&milliseconds)?;
            if milliseconds > 0 && milliseconds <= 10000 {
                std::thread::sleep(std::time::Duration::from_millis(milliseconds as u64));
            }
            Ok(())
        })?,
    )?;
    let c = Rc::clone(ctx);
    app.set(
        "getTime",
        lua.create_function(move |_, ()| Ok(c.borrow().started.elapsed().as_millis() as i64))?,
    )?;

    let events = lua.create_table()?;
    let c = Rc::clone(ctx);
    events.set(
        "on",
        lua.create_function(move |_, args: MultiValue| {
            let args: Vec<Value> = args.into_iter().collect();
            // `app.events:on(name, cb)` only: the sol2 lambda
            // takes (self, name, callback), so the dot shape
            // fails conversion before the callee runs.
            let (name, callback) = match args.as_slice() {
                [Value::Table(_), name, Value::Function(cb)] => {
                    (sol_string_arg(name)?, cb.clone())
                }
                _ => {
                    return Err(lua_error(
                        "sol: no matching function call takes this number of arguments and the specified types",
                    ))
                }
            };
            let mut ctx = c.borrow_mut();
            let id = ctx.next_event_id;
            ctx.next_event_id += 1;
            ctx.events.insert(id, (name, callback));
            Ok(id)
        })?,
    )?;
    let c = Rc::clone(ctx);
    events.set(
        "off",
        lua.create_function(move |_, args: MultiValue| {
            let args: Vec<Value> = args.into_iter().collect();
            let id = match args.as_slice() {
                [Value::Table(_), id] => sol_int_arg(id)?,
                _ => {
                    return Err(lua_error(
                        "sol: no matching function call takes this number of arguments and the specified types",
                    ))
                }
            };
            Ok(c.borrow_mut().events.remove(&id).is_some())
        })?,
    )?;
    app.set("events", events)?;

    let keyboard = lua.create_table()?;
    for (index, name) in ["isCtrlDown", "isShiftDown", "isAltDown"]
        .into_iter()
        .enumerate()
    {
        let c = Rc::clone(ctx);
        keyboard.set(
            name,
            lua.create_function(move |_, ()| {
                let keyboard = c.borrow().keyboard;
                Ok(match index {
                    0 => keyboard.0,
                    1 => keyboard.1,
                    _ => keyboard.2,
                })
            })?,
        )?;
    }
    app.set("keyboard", keyboard)?;

    for (name, counter) in [("copy", 0), ("cut", 1), ("paste", 2)] {
        let c = Rc::clone(ctx);
        app.set(
            name,
            lua.create_function(move |_, ()| {
                let mut ctx = c.borrow_mut();
                match counter {
                    0 => {
                        ctx.copy_count += 1;
                        ctx.app_actions.push(LuaAppAction::Copy);
                    }
                    1 => {
                        ctx.cut_count += 1;
                        ctx.app_actions.push(LuaAppAction::Cut);
                    }
                    _ => {
                        ctx.paste_count += 1;
                        ctx.app_actions.push(LuaAppAction::Paste);
                    }
                }
                Ok(())
            })?,
        )?;
    }

    // mapView overlays (`setupMapView` + `LuaOverlayManager`;
    // drawing/hover dispatch lives in `crate::overlay`).
    let map_view = lua.create_table()?;
    let c = Rc::clone(ctx);
    map_view.set(
        "addOverlay",
        lua.create_function(move |_, args: MultiValue| {
            let args: Vec<Value> = args.into_iter().collect();
            let (id, table) = match args.as_slice() {
                [id, Value::Table(t)] => match sol_string_arg(id) {
                    Ok(id) => (id, t.clone()),
                    Err(_) => return Ok(false),
                },
                [_, id, Value::Table(t)] => match sol_string_arg(id) {
                    Ok(id) => (id, t.clone()),
                    Err(_) => return Ok(false),
                },
                _ => return Ok(false),
            };
            // sol2 get_or coercion: any non-nil `enabled` goes
            // through lua_toboolean, a numeric string `order`
            // converts; non-function callbacks are kept and
            // error at call time, as in the original.
            let callback = |key: &str| match table.get::<Value>(key) {
                Ok(Value::Nil) | Err(_) => None,
                Ok(value) => Some(value),
            };
            let overlay = LuaOverlay {
                enabled: match table.get::<Value>("enabled") {
                    Ok(Value::Boolean(value)) => value,
                    _ => true,
                },
                order: match table.get::<Value>("order") {
                    Ok(Value::Integer(value)) => value as i32,
                    Ok(Value::Number(value)) => value as i32,
                    Ok(Value::String(value)) => value
                        .to_str()
                        .ok()
                        .and_then(|text| text.trim().parse::<f64>().ok())
                        .map_or(0, |value| value as i32),
                    _ => 0,
                },
                seq: 0,
                ondraw: callback("ondraw"),
                onhover: callback("onhover"),
            };
            Ok(crate::overlay::add_overlay(
                &mut c.borrow_mut(),
                &id,
                overlay,
            ))
        })?,
    )?;
    let c = Rc::clone(ctx);
    map_view.set(
        "removeOverlay",
        lua.create_function(move |_, args: MultiValue| {
            let args: Vec<Value> = args.into_iter().collect();
            let id = match args.as_slice() {
                [id] | [_, id] => match sol_string_arg(id) {
                    Ok(id) => id,
                    Err(_) => return Ok(false),
                },
                _ => return Ok(false),
            };
            Ok(crate::overlay::remove_overlay(&mut c.borrow_mut(), &id))
        })?,
    )?;
    let c = Rc::clone(ctx);
    map_view.set(
        "setEnabled",
        lua.create_function(move |_, args: MultiValue| {
            let args: Vec<Value> = args.into_iter().collect();
            let (id, enabled) = match args.as_slice() {
                [id, Value::Boolean(b)] | [_, id, Value::Boolean(b)] => match sol_string_arg(id) {
                    Ok(id) => (id, *b),
                    Err(_) => return Ok(false),
                },
                _ => return Ok(false),
            };
            Ok(crate::overlay::set_overlay_enabled(
                &mut c.borrow_mut(),
                &id,
                enabled,
            ))
        })?,
    )?;
    let c = Rc::clone(ctx);
    map_view.set(
        "registerShow",
        lua.create_function(move |_, args: MultiValue| {
            // `handleRegisterShow`: (label, overlayId[, enabled|opts])
            // with optional self table first.
            let args: Vec<Value> = args.into_iter().collect();
            let string_at = |index: usize| {
                args.get(index)
                    .and_then(|value| sol_string_arg(value).ok())
                    .unwrap_or_default()
            };
            let (label, overlay_id) = if args.len() == 2 {
                (string_at(0), string_at(1))
            } else if args.len() >= 3 && matches!(args[0], Value::Table(_)) {
                (string_at(1), string_at(2))
            } else if args.len() >= 3 {
                (string_at(0), string_at(1))
            } else {
                (String::new(), String::new())
            };
            let mut enabled = true;
            let mut ontoggle = None;
            if args.len() >= 3 {
                match args.last() {
                    Some(Value::Table(opts)) => {
                        // `get_or<bool>`: any non-nil value
                        // reads through lua_toboolean.
                        if let Ok(value) = opts.get::<Value>("enabled") {
                            if !matches!(value, Value::Nil) {
                                enabled = !matches!(value, Value::Boolean(false));
                            }
                        }
                        ontoggle = match opts.get::<Value>("ontoggle") {
                            Ok(Value::Nil) | Err(_) => None,
                            Ok(value @ Value::Function(_)) => Some(value),
                            Ok(_) => return Err(lua_error("ontoggle must be a function")),
                        };
                    }
                    Some(Value::Boolean(b)) => enabled = *b,
                    _ => {}
                }
            }
            Ok(crate::overlay::register_overlay_show(
                &mut c.borrow_mut(),
                &label,
                &overlay_id,
                enabled,
                ontoggle,
            ))
        })?,
    )?;
    app.set("mapView", map_view)?;

    // Dynamic properties via metatable, as the original.
    let metatable = lua.create_table()?;
    let c = Rc::clone(ctx);
    metatable.set(
        "__index",
        lua.create_function(move |lua, (_self, key): (Table, String)| {
            let ctx = c.borrow();
            Ok(match key.as_str() {
                "map" if ctx.map.is_some() => {
                    drop(ctx);
                    Value::UserData(lua.create_userdata(LuaMap { ctx: Rc::clone(&c) })?)
                }
                "selection" if ctx.map.is_some() => {
                    drop(ctx);
                    Value::UserData(lua.create_userdata(LuaSelection { ctx: Rc::clone(&c) })?)
                }
                "borders" => Value::Table(lua.create_table()?),
                "editor" if ctx.map.is_some() => {
                    drop(ctx);
                    Value::UserData(lua.create_userdata(LuaEditor { ctx: Rc::clone(&c) })?)
                }
                "brush" => {
                    drop(ctx);
                    let info = current_brush(&mut c.borrow_mut());
                    return brush_value(lua, &c, info);
                }
                "brushSize" => Value::Integer(i64::from(ctx.brush_size)),
                // `GetBrushShape` forces square for the spawn
                // brushes, whatever shape is stored.
                "brushShape" => Value::String(lua.create_string(
                    if ctx.brush_shape_circle && !ctx.spawn_brush_current {
                        "circle"
                    } else {
                        "square"
                    },
                )?),
                "brushVariation" => Value::Integer(i64::from(ctx.brush_variation)),
                "spawnTime" => Value::Integer(0),
                _ => Value::Nil,
            })
        })?,
    )?;
    let c = Rc::clone(ctx);
    metatable.set(
        "__newindex",
        lua.create_function(move |_, (_self, key, value): (Table, String, Value)| {
            let mut ctx = c.borrow_mut();
            // `value.is<int>()` / `is<std::string>()` gate each
            // setter; anything else (and every other key) is
            // swallowed by __newindex.
            match key.as_str() {
                "brushSize" => {
                    if let Some(v) = sol_int(&value) {
                        ctx.brush_size = v;
                    }
                }
                "brushShape" => match sol_string_arg(&value).as_deref() {
                    Ok("circle") => ctx.brush_shape_circle = true,
                    Ok("square") => ctx.brush_shape_circle = false,
                    _ => {}
                },
                "brushVariation" => {
                    // `SetBrushVariation` only assigns for a
                    // doodad current brush (and only on change).
                    if let Some(v) = sol_int(&value) {
                        let is_doodad =
                            current_brush(&mut ctx).is_some_and(|brush| brush.is_doodad);
                        if is_doodad && v != ctx.brush_variation {
                            ctx.brush_variation = v;
                        }
                    }
                }
                _ => {}
            }
            Ok(())
        })?,
    )?;
    app.set_metatable(Some(metatable));
    lua.globals().set("app", app)
}

/// Registers the editor-bound APIs in `LuaAPI::registerAll` relative
/// order (Item, Creature, Tile, Map, Selection, App, Dialog,
/// Brush, Image). Position/Color come before these and
/// json/http/noise/algo/geo after them in the original;
/// [`crate::register_all_apis`] reproduces the full order.
pub fn register_editor_apis(lua: &Lua, ctx: &SharedLuaEditorContext) -> Result<()> {
    register_items(lua, ctx)?;
    register_creature(lua, ctx)?;
    register_handle_tables(lua, ctx)?;
    register_app(lua, ctx)?;
    crate::dialog::register_dialog(lua, ctx)?;
    register_brush(lua, ctx)?;
    crate::image_api::register_image(lua, ctx)
}

/// Tile/Map/Selection/Editor are handle types only; sol2 also
/// exposes their names as usertype tables carrying every member
/// as an unbound function (`Tile.select(tile)`, `Item.count(item,
/// 5)`). Mirror that with dispatch wrappers (see
/// `table_helpers::set_usertype_members`); constructors stay
/// absent (`sol::no_constructor` in every registration below).
/// Member lists are the original `new_usertype` entries:
/// `sol::property` names first, then the plain methods.
pub(crate) fn register_handle_tables(lua: &Lua, ctx: &SharedLuaEditorContext) -> Result<()> {
    use crate::table_helpers::set_usertype_members;
    let types: &[(&str, &[&str], &[&str])] = &[
        (
            "Item",
            &[
                "id",
                "clientId",
                "name",
                "fullName",
                "count",
                "subtype",
                "actionId",
                "uniqueId",
                "text",
                "description",
                "isSelected",
                "isStackable",
                "isMoveable",
                "isPickupable",
                "isBlocking",
                "isGroundTile",
                "isBorder",
                "isWall",
                "isDoor",
                "isTable",
                "isCarpet",
                "isHangable",
                "isRoteable",
                "isFluidContainer",
                "isSplash",
                "hasCharges",
                "hasElevation",
                "zOrder",
            ],
            &[
                "select",
                "deselect",
                "clone",
                "rotate",
                "getName",
                "getDescription",
            ],
        ),
        (
            "Creature",
            &["name", "isNpc", "spawnTime", "direction", "isSelected"],
            &["select", "deselect"],
        ),
        (
            "Spawn",
            &["size", "radius", "isSelected"],
            &["select", "deselect"],
        ),
        (
            "Tile",
            &[
                "position",
                "x",
                "y",
                "z",
                "ground",
                "hasGround",
                "items",
                "itemCount",
                "houseId",
                "isHouseTile",
                "isHouseExit",
                "isPZ",
                "isBlocking",
                "hasBorders",
                "hasWall",
                "hasTable",
                "hasCarpet",
                "groundZOrder",
                "isNoPvp",
                "isNoLogout",
                "isPvpZone",
                "mapFlags",
                "isSelected",
                "creature",
                "spawn",
                "hasCreature",
                "hasSpawn",
            ],
            &[
                "select",
                "deselect",
                "setCreature",
                "removeCreature",
                "setSpawn",
                "removeSpawn",
                "addItem",
                "removeItem",
                "applyBrush",
                "borderize",
                "wallize",
                "moveItem",
                "getPosition",
                "getItemAt",
                "getTopItem",
                "getWall",
                "getTable",
                "getCarpet",
            ],
        ),
        (
            "Map",
            &[
                "name",
                "filename",
                "description",
                "width",
                "height",
                "houseFilename",
                "spawnFilename",
                "hasFile",
                "hasChanged",
                "tileCount",
                "tiles",
                "spawns",
            ],
            &["getTile", "getOrCreateTile"],
        ),
        (
            "Selection",
            &[
                "isEmpty",
                "size",
                "isBusy",
                "tiles",
                "bounds",
                "minPosition",
                "maxPosition",
            ],
            &["start", "finish", "clear", "add", "remove"],
        ),
        (
            "Editor",
            &["historyIndex", "historySize"],
            &[
                "undo",
                "redo",
                "canUndo",
                "canRedo",
                "getHistory",
                "goToHistory",
            ],
        ),
        (
            "Brush",
            &[
                "id",
                "name",
                "lookId",
                "type",
                "canDrag",
                "canSmear",
                "needsBorders",
                "oneSizeFitsAll",
                "maxVariation",
                "visibleInPalette",
                "isRaw",
                "isDoodad",
                "isTerrain",
                "isGround",
                "isWall",
                "isTable",
                "isCarpet",
                "isDoor",
                "isCreature",
                "isSpawn",
                "isHouse",
                "isEraser",
            ],
            &[],
        ),
    ];
    for (name, properties, methods) in types {
        if matches!(lua.globals().get::<Value>(*name)?, Value::Nil) {
            let table = lua.create_table()?;
            set_usertype_members(lua, &table, properties, methods)?;
            lua.globals().set(*name, table)?;
        }
    }
    // `Item.getName`/`getDescription` are plain functions taking
    // an id in the original registration (no self), so the
    // unbound form is `Item.getName(2148)`; `item:getName(2148)`
    // also works there (sol2 drops the self), hence the optional
    // leading handle argument.
    if let Value::Table(item) = lua.globals().get::<Value>("Item")? {
        for (name, description) in [("getName", false), ("getDescription", true)] {
            let c = Rc::clone(ctx);
            item.set(
                name,
                lua.create_function(move |_, args: MultiValue| {
                    let id = args
                        .iter()
                        .filter_map(|arg| match arg {
                            Value::Integer(i) => Some(*i),
                            Value::Number(n) => Some(*n as i64),
                            _ => None,
                        })
                        .next_back()
                        .unwrap_or(0);
                    Ok(c.borrow()
                        .items
                        .get(id as u16)
                        .filter(|t| t.id != 0)
                        .map_or_else(String::new, |t| {
                            if description {
                                t.description.clone()
                            } else {
                                t.name.clone()
                            }
                        }))
                })?,
            )?;
        }
    }
    // Iterator usertypes (`lua_api_map.cpp`): no constructor, a
    // `next` member; our iterators are closure functions, so the
    // global forwards to the closure itself.
    for name in ["MapTileIterator", "MapSpawnIterator"] {
        if matches!(lua.globals().get::<Value>(name)?, Value::Nil) {
            let table = lua.create_table()?;
            table.set(
                "next",
                lua.create_function(|_, value: Value| match value {
                    Value::Function(next) => next.call::<MultiValue>(()),
                    _ => Err(lua_error("next expects an iterator")),
                })?,
            )?;
            lua.globals().set(name, table)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rme_data::appearances::{Appearance, AppearanceFlags};
    use rme_data::Appearances;

    fn context() -> SharedLuaEditorContext {
        let object = |id: u32, name: &str, flags: AppearanceFlags| Appearance {
            id,
            name: name.to_owned(),
            flags: Some(flags),
            ..Appearance::default()
        };
        let mut appearances = Appearances::default();
        appearances.objects = vec![
            object(
                4526,
                "grass",
                AppearanceFlags {
                    bank_waypoints: Some(150),
                    ..AppearanceFlags::default()
                },
            ),
            object(
                2148,
                "gold coin",
                AppearanceFlags {
                    cumulative: true,
                    ..AppearanceFlags::default()
                },
            ),
            object(1988, "backpack", AppearanceFlags::default()),
        ];
        let mut ctx = LuaEditorContext::new(Map::default());
        ctx.map_name = "test".to_owned();
        ctx.items = ItemDatabase::from_appearances(&appearances);
        ctx.shared()
    }

    fn run(ctx: &SharedLuaEditorContext, code: &str) -> mlua::Result<()> {
        let lua = Lua::new();
        crate::register_standalone_apis(&lua)?;
        register_editor_apis(&lua, ctx)?;
        lua.load(code).exec()
    }

    #[test]
    fn map_tile_item_flow() {
        let ctx = context();
        run(
            &ctx,
            r#"
            assert(app.hasMap())
            assert(app.version == "4.0.0" and app.apiVersion == 1)
            local map = app.map
            assert(tostring(map) == 'Map("test", 1024x1024)')
            assert(map:getTile(100, 100, 7) == nil)
            local tile = map:getOrCreateTile(100, 100, 7)
            assert(tostring(tile) == "Tile(100, 100, 7)")
            tile.ground = 4526
            assert(tile.hasGround and tile.ground.id == 4526)
            assert(tile.ground.name == "grass" and tile.ground.isGroundTile)
            local coins = tile:addItem(2148, 50)
            assert(coins.count == 50 and coins.subtype == 50)
            assert(coins.isStackable and coins.name == "gold coin")
            coins.actionId = 1234
            coins.text = "hello"
            assert(tile.items[1].actionId == 1234)
            assert(tile:getItemAt(1).id == 4526)
            assert(tile:getItemAt(2).id == 2148)
            assert(tile:getTopItem().id == 2148)
            assert(tile.itemCount == 2)
            local ok, err = pcall(function() coins.count = 70000 end)
            assert(not ok and tostring(err):find("count must be between 0 and 65535"))
            local clone = coins:clone()
            clone.count = 5
            assert(coins.count == 50 and clone.count == 5)
            assert(tostring(coins) == 'Item(id=2148, name="gold coin")')
            assert(Items.exists(2148) and not Items.exists(9999))
            assert(Items.getName(2148) == "gold coin")
            assert(Items.findIdByName("GOLD COIN") == 2148)
            assert(#Items.findByName("coin") == 1)
            assert(Items.getInfo(2148).isStackable)
            local n = 0
            for t in map.tiles do n = n + 1 end
            assert(n == 1 and map.tileCount == 1)
            assert(tile:removeItem(coins))
            assert(#tile.items == 0)
            tile.ground = nil
            assert(not tile.hasGround)
            "#,
        )
        .unwrap();
        let ctx = ctx.borrow();
        assert!(ctx.has_changed);
        assert!(ctx.map.as_ref().unwrap().tiles[&Position::new(100, 100, 7)]
            .items
            .is_empty());
    }

    #[test]
    fn map_description_iterators_and_argument_conversion() {
        let ctx = context();
        {
            let mut borrowed = ctx.borrow_mut();
            let map = borrowed.map.as_mut().unwrap();
            map.descriptions = vec![b"first".to_vec(), b"last".to_vec()];
            // Spawn centres out of set order, one duplicated, one
            // without a tile at its centre.
            for center in [
                Position::new(200, 100, 7),
                Position::new(100, 100, 7),
                Position::new(100, 100, 7),
                Position::new(150, 100, 7),
            ] {
                map.monster_spawns.push(rme_core::SpawnArea {
                    center,
                    radius: 3,
                    creatures: Vec::new(),
                    selected: false,
                });
            }
        }
        run(
            &ctx,
            r#"
            local map = app.map
            -- One description string: the last OTBM tag wins.
            assert(map.description == "last")
            -- Tiles walk in MapIterator hex-tree order: the 4x4
            -- leaf at (100,100) by slot (x&3)*4+(y&3), floor
            -- before slot, and a far leaf after nearer ones only
            -- by tree position, not by z/y/x.
            map:getOrCreateTile(101, 100, 7)
            map:getOrCreateTile(100, 101, 7)
            map:getOrCreateTile(100, 100, 8)
            map:getOrCreateTile(100, 100, 7)
            map:getOrCreateTile(5000, 100, 7)
            map:getOrCreateTile(200, 100, 7)
            local seen = {}
            for key, tile in map.tiles do
                assert(key.position.x == tile.position.x)
                seen[#seen + 1] = tile.position.x .. "," .. tile.position.y .. "," .. tile.position.z
            end
            assert(table.concat(seen, " ") ==
                "100,100,7 100,101,7 101,100,7 100,100,8 200,100,7 5000,100,7",
                table.concat(seen, " "))
            -- A tile created ahead of the walk still appears.
            local it = map.tiles
            assert(it().position.x == 100)
            map:getOrCreateTile(102, 100, 7)
            local rest = {}
            for tile in it do rest[#rest + 1] = tile.position.x end
            assert(table.concat(rest, ",") == "100,101,102,100,200,5000",
                table.concat(rest, ","))
            -- Spawns: set order (z, y, x), deduplicated; the
            -- centre without a tile yields nil and a manual call
            -- resumes past it.
            local spawns = map.spawns
            assert(spawns().position.x == 100)
            assert(spawns() == nil)
            assert(spawns().position.x == 200)
            assert(spawns() == nil)
            -- sol int conversion: numeric strings and truncating
            -- floats match getTile's overload; other shapes raise.
            assert(map:getTile("100", 100.9, 7) ~= nil)
            assert(not pcall(function() return map:getTile(100, 100) end))
            assert(not pcall(function() return map:getTile(true, 100, 7) end))
            assert(not pcall(function() return map:getTile(100, 100, 7, 7) end))
            -- getOrCreateTile reads three values with as<int>:
            -- a non-number becomes 0; wrong arity throws its
            -- own message.
            assert(map:getOrCreateTile("103", 100.9, 7).position.x == 103)
            assert(map:getOrCreateTile(nil, 100, 7).position.x == 0)
            local ok, err = pcall(function() return map:getOrCreateTile(1, 2) end)
            assert(not ok and tostring(err):find("getOrCreateTile expects"))
            "#,
        )
        .unwrap();
    }

    #[test]
    fn transaction_commit_and_rollback() {
        let ctx = context();
        run(
            &ctx,
            r#"
            app.transaction("paint", function()
                local tile = app.map:getOrCreateTile(10, 10, 7)
                tile.ground = 4526
            end)
            assert(app.map:getTile(10, 10, 7).hasGround)
            assert(app.editor:canUndo())
            assert(app.editor.historySize == 1)
            -- The transaction name is ignored: the batch label is
            -- the ACTION_LUA_SCRIPT label.
            assert(app.editor:getHistory()[1].name == "Lua Script")
            local ok = pcall(function()
                app.transaction("boom", function()
                    app.map:getOrCreateTile(11, 11, 7).ground = 4526
                    error("nope")
                end)
            end)
            assert(not ok)
            assert(not app.map:getTile(11, 11, 7).hasGround)
            app.editor:undo()
            assert(not app.map:getTile(10, 10, 7).hasGround)
            app.editor:redo()
            assert(app.map:getTile(10, 10, 7).hasGround)
            app.editor:goToHistory(0)
            assert(not app.map:getTile(10, 10, 7).hasGround)
            -- Unmarked mutations stay outside the transaction:
            -- an item property edit (no markTileForUndo in the
            -- original) survives rollback.
            local tile = app.map:getOrCreateTile(12, 12, 7)
            local item = tile:addItem(2148, 1)
            local ok2 = pcall(function()
                app.transaction("unmarked", function()
                    item.count = 5
                    error("nope")
                end)
            end)
            assert(not ok2 and item.count == 5)
            "#,
        )
        .unwrap();
    }

    #[test]
    fn creature_spawn_selection() {
        let ctx = context();
        run(
            &ctx,
            r#"
            assert(Direction.NORTH == 0 and Direction.WEST == 3)
            assert(not creatureExists("Rat"))
            local tile = app.map:getOrCreateTile(50, 50, 7)
            tile.ground = 4526
            local rat = tile:setCreature("Rat", 30, Direction.EAST)
            assert(creatureExists("Rat"))
            assert(rat.name == "Rat" and rat.spawnTime == 30 and rat.direction == 1)
            assert(tostring(rat) == 'Creature("Rat", dir=E, spawn=30s)')
            rat.direction = 99
            assert(rat.direction == 1)
            assert(tile.hasCreature and tile.creature.name == "Rat")
            local spawn = tile:setSpawn(5)
            assert(tile.hasSpawn and spawn.size == 5 and spawn.radius == 5)
            spawn.size = 100
            assert(spawn.size == 5)
            spawn.radius = 3
            assert(tostring(spawn) == "Spawn(radius=3)")
            local n = 0
            for t in app.map.spawns do n = n + 1 end
            assert(n == 1)
            local sel = app.selection
            assert(sel.isEmpty and sel.size == 0)
            sel:add(tile)
            tile:addItem(1988)
            sel:add(tile, tile.items[1])
            assert(sel.size == 1 and tile.isSelected and tile.items[1].isSelected)
            assert(sel.bounds.min.x == 50 and sel.bounds.max.y == 50)
            assert(tostring(sel) == "Selection(size=1)")
            sel:clear()
            assert(sel.isEmpty)
            assert(tile:removeCreature())
            assert(not tile.hasCreature)
            assert(tile:removeSpawn())
            assert(not tile.hasSpawn)
            "#,
        )
        .unwrap();
    }

    #[test]
    fn entity_selection_is_the_editor_selection() {
        // Item/creature/spawn select() and Selection:add(tile,
        // item) land in the one editor Selection (entity-level),
        // not a Lua-private set the GUI sync would wipe.
        let ctx = context();
        ctx.borrow_mut().items.get_mut(1988).unwrap().is_border = true;
        run(
            &ctx,
            r#"
            local tile = app.map:getOrCreateTile(50, 50, 7)
            tile.ground = 4526
            tile:addItem(1988)
            local rat = tile:setCreature("Rat", 30, 1)
            local spawn = tile:setSpawn(5)
            local sel = app.selection
            -- add(tile, item) selects only the item.
            sel:add(tile, tile.items[1])
            assert(sel.size == 1 and tile.items[1].isSelected)
            assert(tile.ground.isSelected and not rat.isSelected
                and not spawn.isSelected)
            tile.items[1]:deselect()
            assert(sel.size == 1 and tile.ground.isSelected)
            sel:clear()
            -- Creature/spawn select() are entity selections too.
            rat:select()
            assert(sel.size == 1 and rat.isSelected and tile.isSelected)
            spawn:select()
            rat:deselect()
            assert(sel.size == 1 and spawn.isSelected and not rat.isSelected)
            -- Deselecting one entity of a whole-tile selection
            -- keeps the rest of the tile selected.
            sel:add(tile)
            assert(tile.ground.isSelected and tile.items[1].isSelected
                and rat.isSelected and spawn.isSelected)
            tile.items[1]:deselect()
            assert(sel.size == 1 and not tile.items[1].isSelected)
            assert(tile.ground.isSelected and rat.isSelected
                and spawn.isSelected)
            sel:remove(tile, tile.ground)
            assert(not tile.ground.isSelected and rat.isSelected)
            sel:clear()
            assert(sel.isEmpty and not rat.isSelected
                and not spawn.isSelected)
            -- BORDER_IS_GROUND: the (border) backpack drags the
            -- ground along through Selection:add/remove.
            sel:add(tile, tile.items[1])
            assert(tile.items[1].isSelected and tile.ground.isSelected
                and not rat.isSelected)
            sel:remove(tile, tile.items[1])
            assert(sel.isEmpty)
            -- selectGround/deselectGround take the whole leading
            -- border run, not just the clicked border.
            tile:addItem(1988)
            sel:add(tile, tile.items[2])
            assert(tile.ground.isSelected and tile.items[1].isSelected
                and tile.items[2].isSelected)
            sel:remove(tile, tile.items[2])
            assert(sel.isEmpty)
            -- An empty tile never enters the selection.
            local empty = app.map:getOrCreateTile(60, 60, 7)
            sel:add(empty)
            assert(sel.isEmpty)
            -- A detached clone keeps its own flag.
            local clone = tile.items[1]:clone()
            assert(not clone.isSelected)
            clone:select()
            assert(clone.isSelected and sel.isEmpty)
            "#,
        )
        .unwrap();
        let ctx = ctx.borrow();
        assert!(ctx.selection.is_empty());
        // The model flags were mirrored, not left stale.
        let map = ctx.map.as_ref().unwrap();
        let tile = &map.tiles[&Position::new(50, 50, 7)];
        assert!(!tile.items[0].selected);
        assert!(!map.monster_spawns[0].selected);
        assert!(!map.monster_spawns[0].creatures[0].selected);
    }

    #[test]
    fn selection_session_is_an_undoable_batch() {
        let ctx = context();
        run(
            &ctx,
            r#"
            local tile = app.map:getOrCreateTile(50, 50, 7)
            tile.ground = 4526
            local sel = app.selection
            assert(not sel.isBusy)
            sel:start()
            assert(sel.isBusy)
            sel:add(tile)
            sel:finish()
            assert(not sel.isBusy and sel.size == 1)
            assert(app.editor.historySize == 1)
            assert(app.editor:getHistory()[1].name == "Select")
            app.editor:undo()
            assert(sel.isEmpty)
            app.editor:redo()
            assert(sel.size == 1)
            "#,
        )
        .unwrap();
        let ctx = ctx.borrow();
        assert_eq!(ctx.selection.len(), 1);
        assert!(!ctx.history.has_changes());
    }

    #[test]
    fn app_surface_and_storage() {
        let ctx = context();
        let dir = std::env::temp_dir().join(format!("rme-lua-editor-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let lua = Lua::new();
        crate::register_standalone_apis(&lua).unwrap();
        register_editor_apis(&lua, &ctx).unwrap();
        lua.globals()
            .set("SCRIPT_DIR", dir.to_string_lossy().into_owned())
            .unwrap();
        lua.load(
            r#"
            assert(app.alert("hi") == 1)
            assert(app.alert({title = "T", text = "body", buttons = {"Yes", "No"}}) == 1)
            app.brushSize = 3
            app.brushShape = "circle"
            -- SetBrushVariation assigns only for a doodad
            -- current brush; none is selected here.
            app.brushVariation = 2
            assert(app.brushSize == 3 and app.brushShape == "circle" and app.brushVariation == 0)
            -- Alert options read through sol2 conversions:
            -- numbers convert, a non-string title throws.
            assert(app.alert(42) == 1)
            assert(app.alert({text = 7, buttons = {"No", "Yes"}}) == 1)
            assert(not pcall(app.alert, {title = true}))
            assert(not pcall(app.alert, {buttons = "Yes"}))
            -- events take (self, ...) only, as the sol2
            -- lambdas do: the dot shape throws.
            assert(not pcall(function() app.events.on("x", function() end) end))
            assert(not app.keyboard.isCtrlDown())
            assert(app.spawnTime == 0 and type(app.borders) == "table")
            app.setCameraPosition(1, 2, 7)
            app.setClipboard("clip")
            local id = app.events:on("tileChanged", function() end)
            assert(id >= 1 and app.events:off(id))
            assert(app.mapView.addOverlay("houses", {}))
            assert(app.mapView.registerShow("Houses", "houses", {enabled = true}))
            assert(app.mapView.setEnabled("houses", false))
            assert(app.mapView.removeOverlay("houses"))
            local storage = app.storage("state")
            assert(storage:save({count = 7}))
            assert(storage:load().count == 7)
            assert(storage:clear())
            assert(storage:load() == nil)
            local blocked = app.storage("../escape")
            assert(blocked.path == nil)
            "#,
        )
        .exec()
        .unwrap();
        let ctx = ctx.borrow();
        assert_eq!(ctx.alerts.len(), 4);
        assert_eq!(ctx.camera, Position::new(1, 2, 7));
        assert_eq!(ctx.clipboard, "clip");
        assert!(ctx.overlays.is_empty());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn usertype_tables_carry_unbound_members() {
        // sol2 `new_usertype` tables: every member is an unbound
        // function (`Tile.select(tile)`, `Item.count(item, 5)`),
        // constructors stay absent for the no-constructor types.
        let ctx = context();
        run(
            &ctx,
            r#"
            local tile = Map.getOrCreateTile(app.map, 100, 100, 7)
            assert(Tile.x(tile) == 100 and Tile.y(tile) == 100 and Tile.z(tile) == 7)
            Tile.ground(tile, 4526)
            assert(Tile.hasGround(tile) and Tile.ground(tile).id == 4526)
            local coins = Tile.addItem(tile, 2148, 50)
            assert(Item.count(coins) == 50 and Item.name(coins) == "gold coin")
            Item.count(coins, 5)
            assert(coins.count == 5)
            assert(Item.getName(2148) == "gold coin" and Item.getName(coins, 2148) == "gold coin")
            Tile.select(tile)
            assert(Tile.isSelected(tile) and Selection.size(app.selection) == 1)
            Tile.deselect(tile)
            assert(Selection.isEmpty(app.selection))
            assert(Map.name(app.map) == "test" and Map.tileCount(app.map) == 1)
            assert(type(Map.tiles(app.map)) == "function")
            assert(Editor.historySize(app.editor) >= 0)
            local brush = Brushes.get("Eraser")
            assert(Brush.name(brush) == "Eraser" and Brush.isEraser(brush))
            local pos = Position(1, 2, 7)
            assert(Position.x(pos) == 1 and Position.isValid(pos))
            Position.x(pos, 9)
            assert(pos.x == 9)
            local img = Image()
            assert(Image.valid(img) == false and Image.width(img) == 0)
            local dialog = Dialog{title = "T"}
            Dialog.label(dialog, {text = "hi"})
            assert(type(Dialog.data(dialog)) == "table")
            assert(Tile.new == nil and Item.new == nil and Brush.new == nil)
            local ok = pcall(function() return Tile() end)
            assert(not ok)
            "#,
        )
        .unwrap();
    }

    #[test]
    fn brush_catalog_and_selection() {
        let ctx = context();
        {
            let mut ctx = ctx.borrow_mut();
            let brush = |name: &str, kind: &str| rme_data::BrushDef {
                name: name.to_owned(),
                kind: kind.to_owned(),
                look_id: Some(4526),
                ..rme_data::BrushDef::default()
            };
            let mut doodad = brush("ice hut", "doodad");
            doodad.draggable = true;
            doodad.one_size = true;
            doodad.doodad_alternatives = vec![
                rme_data::DoodadAlternative::default(),
                rme_data::DoodadAlternative::default(),
            ];
            ctx.materials = Some(rme_data::MaterialsDatabase {
                brushes: vec![
                    brush("grass", "ground"),
                    brush("stone wall", "wall"),
                    brush("wooden table", "table"),
                    doodad,
                    brush("mystery", "bogus"),
                ],
                tilesets: vec![rme_data::Tileset {
                    name: "Terrain".to_owned(),
                    terrain_entries: vec![rme_data::TilesetEntry::Brush("grass".to_owned())],
                    ..rme_data::Tileset::default()
                }],
                ..rme_data::MaterialsDatabase::default()
            });
            ctx.items.get_mut(2148).unwrap().has_raw = true;
            ctx.monsters.add_missing("Rat");
            ctx.npcs.add_missing("Cipfried");
        }
        run(
            &ctx,
            r#"
            assert(BrushShape.CIRCLE == 0 and BrushShape.SQUARE == 1)
            local grass = Brushes.get("grass")
            assert(grass.name == "grass" and grass.type == "ground")
            assert(grass.isGround and grass.isTerrain and not grass.isWall)
            assert(grass.canDrag and grass.canSmear and grass.needsBorders)
            assert(not grass.oneSizeFitsAll and grass.maxVariation == 0)
            assert(grass.lookId == 4526 and grass.visibleInPalette)
            assert(grass.id == 1) -- materials construct before Brushes::init
            assert(tostring(grass) == 'Brush("grass", type=ground)')
            local wall = Brushes.get("stone wall")
            assert(wall.type == "wall" and wall.isWall and wall.isTerrain)
            assert(wall.canDrag and not wall.canSmear and wall.needsBorders)
            assert(not wall.visibleInPalette)
            local table_brush = Brushes.get("wooden table")
            assert(table_brush.type == "table" and table_brush.isTable)
            assert(not table_brush.canDrag and table_brush.needsBorders)
            local hut = Brushes.get("ice hut")
            assert(hut.type == "doodad" and hut.isDoodad)
            assert(not hut.canDrag and hut.canSmear and hut.oneSizeFitsAll)
            assert(hut.maxVariation == 2)
            assert(Brushes.get("mystery") == nil)
            assert(Brushes.get("Grass") == nil) -- exact name, like getBrush
            local eraser = Brushes.get("Eraser")
            assert(eraser.id == 6) -- 4 materials + optional border, then eraser
            assert(eraser.type == "eraser" and eraser.isEraser)
            assert(eraser.canDrag and eraser.needsBorders)
            assert(eraser.lookId == -984 and not eraser.visibleInPalette)
            local door = Brushes.get("Normal door brush")
            assert(door.type == "door" and door.isDoor and door.oneSizeFitsAll)
            assert(not door.canDrag and door.lookId == -979)
            local spawn = Brushes.get("SpawnMonster Brush")
            assert(spawn.type == "spawn" and spawn.isSpawn)
            assert(spawn.canDrag and not spawn.canSmear and spawn.oneSizeFitsAll)
            -- getBrushTypeName has no isSpawnNpc/isNpc branch.
            assert(Brushes.get("Spawn Npc Brush").type == "unknown")
            assert(Brushes.get("Cipfried").type == "unknown")
            local rat = Brushes.get("Rat")
            assert(rat.type == "creature" and rat.isCreature)
            assert(not rat.canDrag and rat.canSmear and rat.oneSizeFitsAll)
            assert(rat.visibleInPalette and rat.lookId == 0)
            local raw = Brushes.get("2148 - gold coin")
            assert(raw.type == "raw" and raw.isRaw and raw.lookId == 2148)
            assert(raw.canDrag and raw.visibleInPalette)
            -- populateRawBrushes: every non-metaitem type has one.
            assert(Brushes.get("4526 - grass").isRaw)
            assert(raw.id == 24) -- 4 materials + 18 builtins + raw 1988 first
            local names = Brushes.getNames()
            -- 4 materials + 18 builtins + 3 raw + rat + npc.
            assert(#names == 27)
            for i = 2, #names do assert(names[i - 1] <= names[i]) end
            assert(app.brush == nil and app.getBrush() == nil)
            assert(app.setBrush("grass"))
            assert(app.brush.name == "grass" and app.getBrush().type == "ground")
            assert(not app.setBrush("no such brush"))
            assert(app.brush.name == "grass")
            app.selectRaw(2148)
            assert(app.brush.type == "raw" and app.brush.lookId == 2148)
            app.selectRaw(4526) -- populateRawBrushes made one
            assert(app.brush.type == "raw" and app.brush.lookId == 4526)
            app.selectRaw(9999) -- unknown type: selection unchanged
            assert(app.brush.lookId == 4526)
            -- sol2 std::string arguments convert numbers, reject bools.
            assert(Brushes.get(2148) == nil)
            assert(not pcall(Brushes.get, true))
            assert(not pcall(app.setBrush, {}))
            assert(app.setBrush("2148 - gold coin"))
            assert(app.brush.isRaw)
            "#,
        )
        .unwrap();
        assert_eq!(ctx.borrow().brush_name.as_deref(), Some("raw:2148"));
    }

    #[test]
    fn brush_ids_follow_construction_order_and_counter() {
        let ctx = context();
        let dir = std::env::temp_dir().join(format!("rme-lua-brush-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("materials.xml"),
            br#"<materials>
              <tileset name="Early">
                <terrain><brush name="late grass"/></terrain>
                <items><item id="2148"/></items>
                <monsters><monster name="Rat"/></monsters>
                <npcs><npc name="Cipfried"/></npcs>
              </tileset>
              <brush name="early" type="ground"><item id="4526" chance="1"/></brush>
              <brush name="mystery" type="bogus"/>
              <brush name="mystery" type="ground"><item id="4526" chance="1"/></brush>
              <brush name="early" type="wall"/>
              <tileset name="Late">
                <terrain><brush name="early"/><brush name="mystery"/></terrain>
              </tileset>
              <brush name="late grass" type="ground"><item id="4526" chance="1"/></brush>
            </materials>"#,
        )
        .unwrap();
        let database = rme_data::MaterialsDatabase::load(&dir.join("materials.xml")).unwrap();
        std::fs::remove_dir_all(&dir).ok();
        {
            let mut ctx = ctx.borrow_mut();
            ctx.materials = Some(database);
            ctx.monsters.add_missing("Rat");
            ctx.npcs.add_missing("Cipfried");
        }
        // Construction order: tileset raw/monster/npc, materials
        // brushes (unknown type constructs nothing, the repeated
        // "early" reuses), builtins, remaining raw.
        run(
            &ctx,
            r#"
            assert(Brushes.get("2148 - gold coin").id == 1)
            assert(Brushes.get("Rat").id == 2)
            assert(Brushes.get("Cipfried").id == 3)
            local early = Brushes.get("early")
            assert(early.id == 4 and early.type == "ground" and early.visibleInPalette)
            local mystery = Brushes.get("mystery")
            assert(mystery.id == 5 and mystery.type == "ground" and mystery.visibleInPalette)
            local late = Brushes.get("late grass")
            -- Listed before it existed: dropped, never flagged.
            assert(late.id == 6 and not late.visibleInPalette)
            assert(Brushes.get("Optional Border Tool").id == 7)
            assert(Brushes.get("Eraser").id == 8)
            assert(Brushes.get("1988 - backpack").id == 25)
            assert(Brushes.get("4526 - grass").id == 26)
            "#,
        )
        .unwrap();
        // A creature type appearing later constructs last; the
        // existing ids do not move.
        ctx.borrow_mut().monsters.add_missing("Dragon");
        run(
            &ctx,
            r#"
            assert(Brushes.get("Dragon").id == 27)
            assert(Brushes.get("early").id == 4)
            "#,
        )
        .unwrap();
        // Brushes::clear + reload: fresh ids, counter continues.
        ctx.borrow_mut().clear_brush_ids();
        run(
            &ctx,
            r#"
            assert(Brushes.get("2148 - gold coin").id == 28)
            assert(Brushes.get("early").id == 31)
            assert(Brushes.get("Dragon").id == 54)
            "#,
        )
        .unwrap();
    }

    #[test]
    fn apply_brush_door_brushes() {
        let ctx = context();
        let dir = std::env::temp_dir().join(format!("rme-lua-door-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("materials.xml"),
            br#"<materials>
              <brush name="stone wall" type="wall">
                <wall type="horizontal">
                  <item id="100" chance="100"/>
                  <door id="110" type="normal" open="false"/>
                  <door id="111" type="normal" open="true"/>
                  <door id="112" type="window"/>
                </wall>
              </brush>
            </materials>"#,
        )
        .unwrap();
        let database = rme_data::MaterialsDatabase::load(&dir.join("materials.xml")).unwrap();
        std::fs::remove_dir_all(&dir).ok();
        {
            let mut ctx = ctx.borrow_mut();
            ctx.wall_brushes = Some(WallBrushes::from_materials(&database));
            ctx.materials = Some(database);
        }
        run(
            &ctx,
            r#"
            local tile = app.map:getOrCreateTile(100, 100, 7)
            tile:addItem(100)
            assert(tile:applyBrush("Normal door brush"))
            assert(tile.items[1].id == 110)
            -- Door-to-door across kinds.
            assert(tile:applyBrush("Window brush"))
            assert(tile.items[1].id == 112)
            -- No locked piece in this wall: draw is a no-op, but the
            -- original still reports success for an existing brush.
            assert(tile:applyBrush("Locked door brush"))
            assert(tile.items[1].id == 112)
            assert(not tile:applyBrush("No such brush"))
            local empty = app.map:getOrCreateTile(101, 100, 7)
            assert(empty:applyBrush("Quest door brush"))
            assert(#empty.items == 0)
            -- lua_api_tile registers no NPC accessors (only includes).
            assert(tile.npc == nil and tile.hasNpc == nil)
            "#,
        )
        .unwrap();
    }

    #[test]
    fn no_map_open() {
        let ctx = LuaEditorContext::empty().shared();
        run(
            &ctx,
            r#"
            assert(not app.hasMap())
            assert(app.map == nil and app.selection == nil and app.editor == nil)
            local ok, err = pcall(function() app.transaction("x", function() end) end)
            assert(not ok and tostring(err):find("No map open"))
            "#,
        )
        .unwrap();
    }

    #[test]
    fn move_item_and_flags() {
        let ctx = context();
        run(
            &ctx,
            r#"
            local tile = app.map:getOrCreateTile(20, 20, 7)
            tile:addItem(1988)
            tile:addItem(2148, 3)
            tile:moveItem(1, 2)
            assert(tile.items[1].id == 2148 and tile.items[2].id == 1988)
            local dest = app.map:getOrCreateTile(21, 20, 7)
            tile:moveItem(tile.items[1], dest)
            assert(#tile.items == 1 and dest.items[1].id == 2148)
            tile.mapFlags = 1
            assert(tile.isPZ and tile.mapFlags == 1)
            tile.houseId = 42
            assert(tile.isHouseTile and tile.houseId == 42)
            local pos = tile:getPosition()
            assert(pos.x == 20 and pos.y == 20 and pos.z == 7)
            assert(tile.position == Position(20, 20, 7))
            "#,
        )
        .unwrap();
    }

    #[test]
    fn item_creation_spriteless_and_sol_conversion() {
        use rme_data::{otb_attribute, otb_flag, OtbDatabase, OtbItemType};
        let otb_item = |group: u8, flags: u32, id: u16, client_id: u16| OtbItemType {
            group,
            flags,
            attributes: vec![
                (otb_attribute::SERVER_ID, id.to_le_bytes().to_vec()),
                (otb_attribute::CLIENT_ID, client_id.to_le_bytes().to_vec()),
            ],
        };
        let otb = OtbDatabase {
            major_version: 3,
            items: vec![
                // Known type, no client id: spriteless, Create refuses.
                otb_item(0, 0, 100, 0),
                otb_item(0, otb_flag::STACKABLE, 101, 555),
                // Spriteless ground type.
                otb_item(1, 0, 103, 0),
            ],
            ..OtbDatabase::default()
        };
        let mut ctx = LuaEditorContext::new(Map::default());
        ctx.items = ItemDatabase::from_otb(&otb);
        // Metaitems are spriteless but exempt.
        assert!(ctx.items.load_meta_item(102));
        // A spriteless item already on the map (loaded from file).
        ctx.map
            .as_mut()
            .unwrap()
            .tiles
            .entry(Position::new(10, 10, 7))
            .or_default()
            .items
            .push(Item::new(100));
        let ctx = ctx.shared();
        run(
            &ctx,
            r#"
            local tile = app.map:getOrCreateTile(10, 10, 7)
            local ok, err = pcall(function() tile:addItem(100) end)
            assert(not ok and tostring(err):find("Failed to create item with id 100"))
            assert(tile:addItem(102).id == 102)
            assert(tile:addItem(9999).id == 9999)
            local stack = tile:addItem("101", "7")
            assert(stack.count == 7)
            stack.count = 4294967296 + 9
            assert(stack.count == 9)
            stack.count = "12"
            assert(stack.count == 12)
            stack.text = 123
            assert(stack.text == "123")
            local ok2, err2 = pcall(function() tile.ground = 103 end)
            assert(not ok2 and tostring(err2):find("Failed to create ground item with id 103"))
            tile.ground = 65536 + 101
            assert(tile.ground.id == 101)
            tile.ground = "101"
            assert(tile.ground.id == 101)
            -- Deep-copying a spriteless item as ground removes it.
            tile.ground = tile.items[1]
            assert(not tile.hasGround)
            tile.ground = 101
            tile.ground = -5
            assert(not tile.hasGround)
            assert(tile.items[1]:clone() == nil)
            assert(Items.exists(65536 + 101) and Items.get("101").id == 101)
            assert(Items.getName(-65435) == Items.getName(101))
            assert(Items.findIdByName(101) == nil)
            assert(#Items.findByName(101, "1") == 0)
            assert(not pcall(function() tile:addItem(101, 1, 1) end))
            assert(not pcall(function() tile:addItem({}) end))
            assert(not pcall(function() return Items.exists({}) end))
            "#,
        )
        .unwrap();
    }
}
