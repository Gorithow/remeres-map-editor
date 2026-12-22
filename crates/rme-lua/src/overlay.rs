//! Port of `lua_overlay_manager.h` + the overlay half of
//! `lua_script_manager.cpp` (`collectMapOverlayCommands`,
//! `updateMapOverlayHover`, the show-toggle registry) and the
//! callback dispatch the original declared but never wired up:
//! `LuaScriptManager::emit`/`emitCancellable` and the dynamic
//! context-menu items (`app.addContextMenu`). In the C++ original
//! nothing ever called collect/hover/emit or showed the context
//! items, so the bundled `house_visualizer`/`spawn_visualizer`
//! overlays registered and then never drew; here the host (the
//! GUI canvas) drives them, which is what those scripts print
//! they expect ("Toggle via View menu").
//!
//! Callbacks run with no context borrow held, so `ondraw` can
//! read `app.map` exactly as in the original's global-editor
//! model. Callback errors come back as log lines in the
//! original's wording instead of aborting the remaining overlays.

use std::cell::RefCell;
use std::rc::Rc;

use mlua::{Function, Lua, MultiValue, Table, Value};
use rme_core::Position;

use crate::editor_api::{
    ItemLoc, LuaEditorContext, LuaItem, LuaOverlay, LuaOverlayShow, LuaTile, SharedLuaEditorContext,
};
use crate::image_api::LuaImage;

/// `MapViewInfo` (`map_overlay.h`): the visible tile window the
/// host hands to overlay `ondraw` callbacks as `ctx.view`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MapViewInfo {
    pub start_x: i32,
    pub start_y: i32,
    pub end_x: i32,
    pub end_y: i32,
    pub floor: i32,
    pub zoom: f32,
    pub view_scroll_x: i32,
    pub view_scroll_y: i32,
    pub tile_size: i32,
    pub screen_width: i32,
    pub screen_height: i32,
}

impl Default for MapViewInfo {
    /// `map_overlay.h` member defaults (zoom 1, tile size 32).
    fn default() -> Self {
        Self {
            start_x: 0,
            start_y: 0,
            end_x: 0,
            end_y: 0,
            floor: 0,
            zoom: 1.0,
            view_scroll_x: 0,
            view_scroll_y: 0,
            tile_size: 32,
            screen_width: 0,
            screen_height: 0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverlayCommandKind {
    Rect,
    Line,
    Text,
    Sprite,
}

/// `MapOverlayCommand`: one drawing primitive an overlay emitted.
/// Coordinates are map tiles unless `screen_space`, in which case
/// they are screen pixels (the original never rendered either;
/// the GUI interprets both).
#[derive(Debug, Clone, PartialEq)]
pub struct OverlayCommand {
    pub kind: OverlayCommandKind,
    pub screen_space: bool,
    pub filled: bool,
    pub dashed: bool,
    pub width: i32,
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub w: i32,
    pub h: i32,
    pub x2: i32,
    pub y2: i32,
    pub z2: i32,
    pub sprite_id: u32,
    pub text: String,
    /// RGBA, unmultiplied (`wxColor`).
    pub color: [u8; 4],
}

impl Default for OverlayCommand {
    fn default() -> Self {
        Self {
            kind: OverlayCommandKind::Rect,
            screen_space: false,
            filled: true,
            dashed: false,
            width: 1,
            x: 0,
            y: 0,
            z: 0,
            w: 0,
            h: 0,
            x2: 0,
            y2: 0,
            z2: 0,
            sprite_id: 0,
            text: String::new(),
            color: [255, 255, 255, 255],
        }
    }
}

/// `MapOverlayTooltip`.
#[derive(Debug, Clone, PartialEq)]
pub struct OverlayTooltip {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub text: String,
    pub color: [u8; 4],
}

impl Default for OverlayTooltip {
    fn default() -> Self {
        Self {
            x: 0,
            y: 0,
            z: 0,
            text: String::new(),
            color: [255, 255, 255, 255],
        }
    }
}

/// `MapOverlayHoverState`: what the enabled overlays' `onhover`
/// returned for one tile; `valid` only when something was
/// contributed.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct OverlayHover {
    pub valid: bool,
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub commands: Vec<OverlayCommand>,
    pub tooltips: Vec<OverlayTooltip>,
}

// ---------------------------------------------------------------------
// Registry (`LuaOverlayManager` add/remove/enable/show)

/// `addMapOverlay`: empty id rejected; a registered show toggle
/// for the id overrides the options' `enabled`; re-adding an id
/// replaces the overlay wholesale.
pub fn add_overlay(ctx: &mut LuaEditorContext, id: &str, mut overlay: LuaOverlay) -> bool {
    if id.is_empty() {
        return false;
    }
    if let Some(show) = ctx.overlay_shows.iter().find(|show| show.overlay_id == id) {
        overlay.enabled = show.enabled;
    }
    // Re-adding moves the overlay to the end of the original's
    // registration-order vector.
    ctx.next_overlay_seq += 1;
    overlay.seq = ctx.next_overlay_seq;
    ctx.overlays.insert(id.to_owned(), overlay);
    true
}

/// `removeMapOverlay`: the show toggle (if any) stays registered.
pub fn remove_overlay(ctx: &mut LuaEditorContext, id: &str) -> bool {
    ctx.overlays.remove(id).is_some()
}

/// `setMapOverlayEnabled`: false when no such overlay; the show
/// toggle's state follows.
pub fn set_overlay_enabled(ctx: &mut LuaEditorContext, id: &str, enabled: bool) -> bool {
    let Some(overlay) = ctx.overlays.get_mut(id) else {
        return false;
    };
    overlay.enabled = enabled;
    for show in &mut ctx.overlay_shows {
        if show.overlay_id == id {
            show.enabled = enabled;
        }
    }
    true
}

/// `isMapOverlayEnabled`.
pub fn is_overlay_enabled(ctx: &LuaEditorContext, id: &str) -> bool {
    ctx.overlays.get(id).is_some_and(|overlay| overlay.enabled)
}

/// `registerMapOverlayShow`: dedupes by overlay id *or* label
/// (updating both), keeps a previous `ontoggle` when the new
/// registration has none, and pushes `enabled` into the overlay
/// if it already exists. The original also refreshed the menubar
/// here; the GUI reads `overlay_shows` when building its View
/// menu, so no refresh hook is needed.
pub fn register_overlay_show(
    ctx: &mut LuaEditorContext,
    label: &str,
    overlay_id: &str,
    enabled: bool,
    ontoggle: Option<Value>,
) -> bool {
    if label.is_empty() || overlay_id.is_empty() {
        return false;
    }
    if let Some(show) = ctx
        .overlay_shows
        .iter_mut()
        .find(|show| show.overlay_id == overlay_id || show.label == label)
    {
        show.label = label.to_owned();
        show.overlay_id = overlay_id.to_owned();
        show.enabled = enabled;
        if ontoggle.is_some() {
            show.ontoggle = ontoggle;
        }
    } else {
        ctx.overlay_shows.push(LuaOverlayShow {
            label: label.to_owned(),
            overlay_id: overlay_id.to_owned(),
            enabled,
            ontoggle,
        });
    }
    set_overlay_enabled(ctx, overlay_id, enabled);
    true
}

/// `setMapOverlayShowEnabled`: the View-menu toggle path. Sets
/// overlay + show state and fires the first matching show's
/// `ontoggle(enabled)`; returns whether the overlay itself
/// existed, plus any callback error as a log line.
pub fn set_overlay_show_enabled(
    ctx: &SharedLuaEditorContext,
    overlay_id: &str,
    enabled: bool,
) -> (bool, Vec<String>) {
    let (updated, toggle) = {
        let mut ctx = ctx.borrow_mut();
        let updated = set_overlay_enabled(&mut ctx, overlay_id, enabled);
        let mut toggle = None;
        for show in &mut ctx.overlay_shows {
            if show.overlay_id == overlay_id {
                show.enabled = enabled;
                toggle = show
                    .ontoggle
                    .clone()
                    .map(|callback| (show.label.clone(), callback));
                break;
            }
        }
        (updated, toggle)
    };
    let mut errors = Vec::new();
    if let Some((label, callback)) = toggle {
        if let Err(error) = call_callback::<()>(&callback, enabled) {
            errors.push(format!("Overlay show '{label}' error: {error}"));
        }
    }
    (updated, errors)
}

/// Call a stored overlay callback. Non-function values are kept
/// at registration (the original stores any valid object) and
/// error here, like sol2 calling a non-function.
fn call_callback<T: mlua::FromLuaMulti>(
    callback: &Value,
    args: impl mlua::IntoLuaMulti,
) -> mlua::Result<T> {
    match callback {
        Value::Function(function) => function.call(args),
        other => Err(mlua::Error::RuntimeError(format!(
            "attempt to call a {} value",
            other.type_name()
        ))),
    }
}

// ---------------------------------------------------------------------
// Option-table parsing (`parseColor`, `getOptsTable`, `get_or`)

fn opt_bool(opts: &Table, key: &str, default: bool) -> bool {
    // sol2 `get_or<bool>` goes through lua_toboolean: only nil
    // (missing) takes the default, false stays false, and every
    // other value (0, "false", a table) is true.
    match opts.get::<Value>(key) {
        Ok(Value::Boolean(value)) => value,
        Ok(Value::Nil) | Err(_) => default,
        Ok(_) => true,
    }
}

fn value_as_i32(value: &Value) -> Option<i32> {
    // sol2 `get_or<int>` numeric conversion: numeric strings
    // convert like Lua arithmetic does.
    match value {
        Value::Integer(value) => Some(*value as i32),
        Value::Number(value) => Some(*value as i32),
        Value::String(text) => text
            .to_str()
            .ok()
            .and_then(|text| text.trim().parse::<f64>().ok())
            .map(|value| value as i32),
        _ => None,
    }
}

fn opt_i32(opts: &Table, key: &str, default: i32) -> i32 {
    match opts.get::<Value>(key) {
        Ok(value) => value_as_i32(&value).unwrap_or(default),
        Err(_) => default,
    }
}

fn opt_string(opts: &Table, key: &str, default: &str) -> String {
    match opts.get::<Value>(key) {
        Ok(Value::String(text)) => text
            .to_str()
            .map(|text| text.to_owned())
            .unwrap_or_else(|_| default.to_owned()),
        // sol2 `get_or<std::string>` stringifies numbers.
        Ok(Value::Integer(value)) => value.to_string(),
        Ok(Value::Number(value)) if value.fract() == 0.0 && value.is_finite() => {
            format!("{value:.1}")
        }
        Ok(Value::Number(value)) => value.to_string(),
        _ => default.to_owned(),
    }
}

/// `parseColor`: `{r,g,b,a}` / `{red,green,blue,alpha}` /
/// positional `{r,g,b,a}` (positional wins per channel), each
/// channel defaulting to 255, non-table falls back whole.
fn parse_color(value: Option<Value>, fallback: [u8; 4]) -> [u8; 4] {
    let Some(Value::Table(table)) = value else {
        return fallback;
    };
    let channel = |short: &str, long: &str, index: i64| -> u8 {
        let mut value = opt_i32(&table, short, opt_i32(&table, long, 255));
        if let Ok(positional) = table.get::<Value>(index) {
            if let Some(converted) = value_as_i32(&positional) {
                value = converted;
            }
        }
        // wxColor takes unsigned char: channels wrap (300 -> 44,
        // -1 -> 255), they do not clamp.
        value as u8
    };
    [
        channel("r", "red", 1),
        channel("g", "green", 2),
        channel("b", "blue", 3),
        channel("a", "alpha", 4),
    ]
}

/// `getOptsTable`: the first table argument that is not the
/// drawing context itself (recognised by having both `view` and
/// `rect`), so both `ctx.rect{...}` and `ctx:rect{...}` work.
fn opts_table(args: &MultiValue) -> Option<Table> {
    args.iter().find_map(|value| match value {
        Value::Table(table)
            if !(table.contains_key("view").unwrap_or(false)
                && table.contains_key("rect").unwrap_or(false)) =>
        {
            Some(table.clone())
        }
        _ => None,
    })
}

fn dashed(opts: &Table) -> bool {
    matches!(
        opt_string(opts, "style", "solid").as_str(),
        "dotted" | "dashed"
    )
}

// ---------------------------------------------------------------------
// Drawing (`collectMapOverlayCommands`)

/// Run every enabled overlay's `ondraw(ctx)` in `(order, id)`
/// order and collect the commands they emit through
/// `ctx.rect/line/text/image`. Errors are returned as log lines
/// (`Overlay '<id>' error: ...`) and never stop later overlays.
pub fn collect_overlay_commands(
    lua: &Lua,
    ctx: &SharedLuaEditorContext,
    view: &MapViewInfo,
) -> (Vec<OverlayCommand>, Vec<String>) {
    let callbacks: Vec<(String, Value)> = {
        let ctx = ctx.borrow();
        let mut overlays: Vec<(&String, &LuaOverlay)> = ctx
            .overlays
            .iter()
            .filter(|(_, overlay)| overlay.enabled && overlay.ondraw.is_some())
            .collect();
        overlays.sort_by(|(id_a, a), (id_b, b)| (a.order, *id_a).cmp(&(b.order, *id_b)));
        overlays
            .into_iter()
            .map(|(id, overlay)| (id.clone(), overlay.ondraw.clone().expect("filtered")))
            .collect()
    };
    if callbacks.is_empty() {
        return (Vec::new(), Vec::new());
    }

    let commands: Rc<RefCell<Vec<OverlayCommand>>> = Rc::new(RefCell::new(Vec::new()));
    let draw_ctx = match build_draw_context(lua, view, &commands) {
        Ok(table) => table,
        Err(error) => return (Vec::new(), vec![format!("Overlay error: {error}")]),
    };
    let mut errors = Vec::new();
    for (id, ondraw) in callbacks {
        if let Err(error) = call_callback::<()>(&ondraw, draw_ctx.clone()) {
            errors.push(format!("Overlay '{id}' error: {error}"));
        }
    }
    let collected = commands.borrow().clone();
    (collected, errors)
}

fn build_draw_context(
    lua: &Lua,
    view: &MapViewInfo,
    commands: &Rc<RefCell<Vec<OverlayCommand>>>,
) -> mlua::Result<Table> {
    let ctx = lua.create_table()?;
    let view_table = lua.create_table()?;
    view_table.set("x1", view.start_x)?;
    view_table.set("y1", view.start_y)?;
    view_table.set("x2", view.end_x)?;
    view_table.set("y2", view.end_y)?;
    view_table.set("z", view.floor)?;
    view_table.set("zoom", view.zoom)?;
    view_table.set("screenWidth", view.screen_width)?;
    view_table.set("screenHeight", view.screen_height)?;
    ctx.set("view", view_table)?;

    let floor = view.floor;
    let out = Rc::clone(commands);
    ctx.set(
        "rect",
        lua.create_function(move |_, args: MultiValue| {
            if let Some(opts) = opts_table(&args) {
                out.borrow_mut().push(OverlayCommand {
                    kind: OverlayCommandKind::Rect,
                    screen_space: opt_bool(&opts, "screen", false),
                    filled: opt_bool(&opts, "filled", true),
                    dashed: dashed(&opts),
                    width: opt_i32(&opts, "width", 1),
                    x: opt_i32(&opts, "x", 0),
                    y: opt_i32(&opts, "y", 0),
                    z: opt_i32(&opts, "z", floor),
                    w: opt_i32(&opts, "w", 1),
                    h: opt_i32(&opts, "h", 1),
                    color: parse_color(opts.get::<Value>("color").ok(), [255, 255, 255, 128]),
                    ..OverlayCommand::default()
                });
            }
            Ok(())
        })?,
    )?;
    let out = Rc::clone(commands);
    ctx.set(
        "line",
        lua.create_function(move |_, args: MultiValue| {
            if let Some(opts) = opts_table(&args) {
                out.borrow_mut().push(OverlayCommand {
                    kind: OverlayCommandKind::Line,
                    screen_space: opt_bool(&opts, "screen", false),
                    dashed: dashed(&opts),
                    width: opt_i32(&opts, "width", 1),
                    x: opt_i32(&opts, "x1", 0),
                    y: opt_i32(&opts, "y1", 0),
                    z: opt_i32(&opts, "z1", floor),
                    x2: opt_i32(&opts, "x2", 0),
                    y2: opt_i32(&opts, "y2", 0),
                    z2: opt_i32(&opts, "z2", floor),
                    color: parse_color(opts.get::<Value>("color").ok(), [255, 255, 255, 200]),
                    ..OverlayCommand::default()
                });
            }
            Ok(())
        })?,
    )?;
    let out = Rc::clone(commands);
    ctx.set(
        "text",
        lua.create_function(move |_, args: MultiValue| {
            if let Some(opts) = opts_table(&args) {
                let text = opt_string(&opts, "text", "");
                if !text.is_empty() {
                    out.borrow_mut().push(OverlayCommand {
                        kind: OverlayCommandKind::Text,
                        screen_space: opt_bool(&opts, "screen", false),
                        x: opt_i32(&opts, "x", 0),
                        y: opt_i32(&opts, "y", 0),
                        z: opt_i32(&opts, "z", floor),
                        text,
                        color: parse_color(opts.get::<Value>("color").ok(), [255, 255, 255, 255]),
                        ..OverlayCommand::default()
                    });
                }
            }
            Ok(())
        })?,
    )?;
    let out = Rc::clone(commands);
    ctx.set(
        "image",
        lua.create_function(move |_, args: MultiValue| {
            if let Some(opts) = opts_table(&args) {
                // Only sprite-source images become commands; a
                // file image is silently dropped, as in the
                // original.
                let sprite_id = match opts.get::<Value>("image") {
                    Ok(Value::UserData(data)) => data
                        .borrow::<LuaImage>()
                        .ok()
                        .and_then(|image| image.sprite_source_id()),
                    _ => None,
                };
                if let Some(sprite_id) = sprite_id {
                    let opacity = match opts.get::<Value>("opacity") {
                        Ok(Value::Number(value)) => value,
                        Ok(Value::Integer(value)) => value as f64,
                        _ => 1.0,
                    };
                    out.borrow_mut().push(OverlayCommand {
                        kind: OverlayCommandKind::Sprite,
                        screen_space: opt_bool(&opts, "screen", false),
                        x: opt_i32(&opts, "x", 0),
                        y: opt_i32(&opts, "y", 0),
                        z: opt_i32(&opts, "z", floor),
                        sprite_id: sprite_id as u32,
                        color: [255, 255, 255, (opacity * 255.0) as i32 as u8],
                        ..OverlayCommand::default()
                    });
                }
            }
            Ok(())
        })?,
    )?;
    Ok(ctx)
}

// ---------------------------------------------------------------------
// Hover (`updateMapOverlayHover`)

/// Run every enabled overlay's `onhover(info)` for one tile, in
/// registration order as in the original — hover is *not*
/// order-sorted. `info` carries `pos`, `screen`, and `tile` /
/// `topItem` handles when they exist. A string return is a
/// tooltip; a table return may carry `highlight` and/or
/// `tooltip`. Negative map coordinates short-circuit empty.
pub fn update_overlay_hover(
    lua: &Lua,
    ctx: &SharedLuaEditorContext,
    position: Position,
    screen: (i32, i32),
) -> (OverlayHover, Vec<String>) {
    let mut hover = OverlayHover {
        x: position.x,
        y: position.y,
        z: position.z,
        ..OverlayHover::default()
    };
    if position.x < 0 || position.y < 0 {
        // The original resets to the default state (0,0,0).
        return (OverlayHover::default(), Vec::new());
    }
    let (callbacks, tile_exists, top_item) = {
        let borrowed = ctx.borrow();
        let mut registered: Vec<(&String, &LuaOverlay)> = borrowed
            .overlays
            .iter()
            .filter(|(_, overlay)| overlay.enabled && overlay.onhover.is_some())
            .collect();
        registered.sort_by_key(|(_, overlay)| overlay.seq);
        let callbacks: Vec<(String, Value)> = registered
            .into_iter()
            .map(|(id, overlay)| (id.clone(), overlay.onhover.clone().expect("filtered")))
            .collect();
        let tile = borrowed
            .map
            .as_ref()
            .and_then(|map| map.tiles.get(&position));
        let top_item = tile.and_then(|tile| {
            for (index, item) in tile.items.iter().enumerate().rev() {
                if !borrowed.items.get(item.id).is_some_and(|t| t.is_metaitem) {
                    return Some(ItemLoc::Index(index));
                }
            }
            tile.ground
                .as_ref()
                .filter(|g| !borrowed.items.get(g.id).is_some_and(|t| t.is_metaitem))
                .map(|_| ItemLoc::Ground)
        });
        (callbacks, tile.is_some(), top_item)
    };
    if callbacks.is_empty() {
        return (hover, Vec::new());
    }

    let info = match build_hover_info(lua, ctx, position, screen, tile_exists, top_item) {
        Ok(table) => table,
        Err(error) => return (hover, vec![format!("Overlay hover error: {error}")]),
    };
    let mut errors = Vec::new();
    for (id, onhover) in callbacks {
        match call_callback::<Value>(&onhover, info.clone()) {
            Ok(Value::Nil) => {}
            Ok(Value::String(text)) => {
                hover.tooltips.push(OverlayTooltip {
                    x: position.x,
                    y: position.y,
                    z: position.z,
                    text: text.to_str().map(|s| s.to_owned()).unwrap_or_default(),
                    color: [255, 255, 255, 255],
                });
            }
            Ok(Value::Table(table)) => match parse_hover_highlight(&table, position) {
                Ok(highlight) => {
                    if let Some(highlight) = highlight {
                        hover.commands.push(highlight);
                    }
                    if let Some(tooltip) = parse_hover_tooltip(&table, position) {
                        hover.tooltips.push(tooltip);
                    }
                }
                // `highlight = true`: assigning it to a sol::table
                // throws in the original, caught per overlay, so
                // the tooltip is lost too and the error is logged.
                Err(()) => errors.push(format!(
                    "Overlay hover '{id}' error: highlight is not a table"
                )),
            },
            Ok(_) => {}
            Err(error) => errors.push(format!("Overlay hover '{id}' error: {error}")),
        }
    }
    hover.valid = !hover.commands.is_empty() || !hover.tooltips.is_empty();
    (hover, errors)
}

fn build_hover_info(
    lua: &Lua,
    ctx: &SharedLuaEditorContext,
    position: Position,
    screen: (i32, i32),
    tile_exists: bool,
    top_item: Option<ItemLoc>,
) -> mlua::Result<Table> {
    let info = lua.create_table()?;
    let pos = lua.create_table()?;
    pos.set("x", position.x)?;
    pos.set("y", position.y)?;
    pos.set("z", position.z)?;
    info.set("pos", pos)?;
    let screen_table = lua.create_table()?;
    screen_table.set("x", screen.0)?;
    screen_table.set("y", screen.1)?;
    info.set("screen", screen_table)?;
    if tile_exists {
        info.set(
            "tile",
            lua.create_userdata(LuaTile {
                ctx: ctx.clone(),
                position,
            })?,
        )?;
    }
    if let Some(loc) = top_item {
        info.set(
            "topItem",
            lua.create_userdata(LuaItem::at(ctx, position, loc))?,
        )?;
    }
    Ok(info)
}

/// `parseHoverHighlight`. `Err` for a present non-table
/// highlight (the original's sol::table assignment throws).
fn parse_hover_highlight(table: &Table, position: Position) -> Result<Option<OverlayCommand>, ()> {
    let highlight = match table.get::<Value>("highlight") {
        Ok(Value::Table(highlight)) => highlight,
        Ok(Value::Nil) | Err(_) => return Ok(None),
        Ok(_) => return Err(()),
    };
    Ok(Some(OverlayCommand {
        kind: OverlayCommandKind::Rect,
        x: opt_i32(&highlight, "x", position.x),
        y: opt_i32(&highlight, "y", position.y),
        z: opt_i32(&highlight, "z", position.z),
        w: opt_i32(&highlight, "w", 1),
        h: opt_i32(&highlight, "h", 1),
        filled: opt_bool(&highlight, "filled", false),
        width: opt_i32(&highlight, "width", 1),
        color: parse_color(highlight.get::<Value>("color").ok(), [255, 255, 0, 128]),
        ..OverlayCommand::default()
    }))
}

/// `parseHoverTooltip`: string or `{text, color}`; empty text
/// drops the tooltip.
fn parse_hover_tooltip(table: &Table, position: Position) -> Option<OverlayTooltip> {
    let (text, color) = match table.get::<Value>("tooltip") {
        Ok(Value::String(text)) => (
            text.to_str().map(|s| s.to_owned()).unwrap_or_default(),
            [255, 255, 255, 255],
        ),
        Ok(Value::Table(tooltip)) => (
            opt_string(&tooltip, "text", ""),
            parse_color(tooltip.get::<Value>("color").ok(), [255, 255, 255, 255]),
        ),
        _ => return None,
    };
    if text.is_empty() {
        return None;
    }
    Some(OverlayTooltip {
        x: position.x,
        y: position.y,
        z: position.z,
        text,
        color,
    })
}

// ---------------------------------------------------------------------
// Events + context menus (`emit`, `emitCancellable`, menu items)

fn event_listeners(ctx: &SharedLuaEditorContext, name: &str) -> Vec<Function> {
    // Snapshot first: callbacks may add/remove listeners, as the
    // original's copy allowed.
    ctx.borrow()
        .events
        .values()
        .filter(|(event, _)| event == name)
        .map(|(_, callback)| callback.clone())
        .collect()
}

/// `LuaScriptManager::emit`: every listener for `name`, in
/// registration order; errors logged, never propagated. The
/// original defined no event names and had no call sites; the
/// host decides what to emit.
pub fn emit_event(ctx: &SharedLuaEditorContext, name: &str, args: MultiValue) -> Vec<String> {
    let mut errors = Vec::new();
    for callback in event_listeners(ctx, name) {
        if let Err(error) = callback.call::<()>(args.clone()) {
            errors.push(format!("Event '{name}' error: {error}"));
        }
    }
    errors
}

/// `LuaScriptManager::emitCancellable`: stops at the first
/// listener returning `true` and reports consumed.
pub fn emit_event_cancellable(
    ctx: &SharedLuaEditorContext,
    name: &str,
    args: MultiValue,
) -> (bool, Vec<String>) {
    let mut errors = Vec::new();
    for callback in event_listeners(ctx, name) {
        match callback.call::<Value>(args.clone()) {
            Ok(Value::Boolean(true)) => return (true, errors),
            Ok(_) => {}
            Err(error) => errors.push(format!("Event '{name}' error: {error}")),
        }
    }
    (false, errors)
}

/// Fire one `app.addContextMenu` item by index. Returns whether
/// the item existed, plus any callback error as a log line.
pub fn click_context_menu(
    ctx: &SharedLuaEditorContext,
    index: usize,
    args: MultiValue,
) -> (bool, Vec<String>) {
    let item = ctx.borrow().context_menus.get(index).cloned();
    let Some((label, callback)) = item else {
        return (false, Vec::new());
    };
    match callback.call::<()>(args) {
        Ok(()) => (true, Vec::new()),
        Err(error) => (true, vec![format!("Context menu '{label}' error: {error}")]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor_api::register_editor_apis;
    use rme_core::{Item, Map, Tile};

    fn setup(script: &str) -> (Lua, SharedLuaEditorContext) {
        let mut map = Map::default();
        let mut tile = Tile {
            ground: Some(Item::new(4526)),
            house_id: Some(3),
            ..Tile::default()
        };
        tile.items.push(Item::new(2148));
        map.tiles.insert(Position::new(100, 100, 7), tile);
        let ctx = LuaEditorContext::new(map).shared();
        let lua = Lua::new();
        crate::register_standalone_apis(&lua).unwrap();
        register_editor_apis(&lua, &ctx).unwrap();
        lua.load(script).exec().unwrap();
        (lua, ctx)
    }

    #[test]
    fn registry_semantics_match_original() {
        let (_lua, ctx) = setup(
            r#"
            assert(not app.mapView.addOverlay("", {}))
            assert(app.mapView.registerShow("Houses", "houses", {enabled = false}))
            -- addOverlay inherits the show toggle's state
            assert(app.mapView.addOverlay("houses", {enabled = true, order = 5}))
            assert(app.mapView.setEnabled("houses", true))
            -- dedupe by label retargets the show item
            assert(app.mapView.registerShow("Houses", "other", true))
            assert(not app.mapView.setEnabled("missing", true))
            assert(app.mapView.removeOverlay("houses"))
            assert(not app.mapView.removeOverlay("houses"))
            "#,
        );
        let borrowed = ctx.borrow();
        assert!(borrowed.overlays.is_empty());
        assert_eq!(borrowed.overlay_shows.len(), 1);
        assert_eq!(borrowed.overlay_shows[0].overlay_id, "other");
        assert!(borrowed.overlay_shows[0].enabled);
        drop(borrowed);
        // Re-adding inherits show state; toggle fires ontoggle.
        let (_lua, ctx) = setup(
            r#"
            toggled = nil
            app.mapView.registerShow("H", "h", {enabled = false,
                ontoggle = function(on) toggled = on end})
            app.mapView.addOverlay("h", {enabled = true})
            "#,
        );
        assert!(!is_overlay_enabled(&ctx.borrow(), "h"));
        let (updated, errors) = set_overlay_show_enabled(&ctx, "h", true);
        assert!(updated && errors.is_empty());
        assert!(is_overlay_enabled(&ctx.borrow(), "h"));
        // ontoggle ran (checked through a fresh collect-free path:
        // the global it set).
        let toggled: bool = _lua.globals().get("toggled").unwrap();
        assert!(toggled);
    }

    #[test]
    fn collect_commands_sorted_with_defaults_and_errors() {
        let (lua, ctx) = setup(
            r#"
            app.mapView.addOverlay("late", {order = 10, ondraw = function(ctx)
                ctx.text({x = 1, y = 2, text = "hi"})
                ctx.text({x = 1, y = 2, text = ""})
                ctx:line({x1 = 0, y1 = 0, x2 = 3, y2 = 4, style = "dashed",
                          color = {255, 0, 0}})
            end})
            app.mapView.addOverlay("early", {order = 5, ondraw = function(ctx)
                assert(ctx.view.x1 == 90 and ctx.view.z == 7)
                assert(ctx.view.screenWidth == 800)
                local tile = app.map:getTile(100, 100, 7)
                ctx.rect({x = tile.x, y = tile.y, color = {r = 1, g = 2, b = 3, a = 4}})
            end})
            app.mapView.addOverlay("broken", {order = 1, ondraw = function()
                error("boom")
            end})
            app.mapView.addOverlay("off", {enabled = false, ondraw = function(ctx)
                ctx.rect({x = 9, y = 9})
            end})
            "#,
        );
        let view = MapViewInfo {
            start_x: 90,
            start_y: 90,
            end_x: 110,
            end_y: 110,
            floor: 7,
            zoom: 1.0,
            screen_width: 800,
            screen_height: 600,
            ..MapViewInfo::default()
        };
        let (commands, errors) = collect_overlay_commands(&lua, &ctx, &view);
        assert_eq!(errors.len(), 1);
        assert!(errors[0].starts_with("Overlay 'broken' error:"));
        assert_eq!(commands.len(), 3);
        // order 5 before order 10; disabled overlay absent.
        assert_eq!(commands[0].kind, OverlayCommandKind::Rect);
        assert_eq!((commands[0].x, commands[0].y, commands[0].z), (100, 100, 7));
        assert_eq!((commands[0].w, commands[0].h), (1, 1));
        assert!(commands[0].filled);
        assert_eq!(commands[0].color, [1, 2, 3, 4]);
        assert_eq!(commands[1].kind, OverlayCommandKind::Text);
        assert_eq!(commands[1].text, "hi");
        assert_eq!(commands[1].color, [255, 255, 255, 255]);
        assert_eq!(commands[2].kind, OverlayCommandKind::Line);
        assert!(commands[2].dashed);
        assert_eq!(commands[2].color, [255, 0, 0, 255]);
    }

    #[test]
    fn hover_highlight_tooltip_and_top_item() {
        let (lua, ctx) = setup(
            r#"
            app.mapView.addOverlay("houses", {onhover = function(info)
                assert(info.pos.x == 100 and info.screen.x == 10)
                assert(info.tile.houseId == 3)
                assert(info.topItem.id == 2148)
                return {tooltip = "House ID: 3",
                        highlight = {x = info.tile.x, y = info.tile.y, filled = true}}
            end})
            app.mapView.addOverlay("plain", {onhover = function() return "note" end})
            app.mapView.addOverlay("quiet", {onhover = function() return nil end})
            "#,
        );
        let (hover, errors) =
            update_overlay_hover(&lua, &ctx, Position::new(100, 100, 7), (10, 20));
        assert!(errors.is_empty());
        assert!(hover.valid);
        assert_eq!(hover.commands.len(), 1);
        assert_eq!(hover.commands[0].color, [255, 255, 0, 128]);
        assert!(hover.commands[0].filled);
        assert_eq!(hover.tooltips.len(), 2);
        assert_eq!(hover.tooltips[0].text, "House ID: 3");
        assert_eq!(hover.tooltips[1].text, "note");
        // Negative coordinates: empty, callbacks not run.
        let (hover, _) = update_overlay_hover(&lua, &ctx, Position::new(-1, 100, 7), (0, 0));
        assert!(!hover.valid);
    }

    #[test]
    fn hover_registration_order_and_callback_edges() {
        // Hover runs in registration order, not id order, and
        // re-adding an id moves it to the end (erase + push-back).
        let (lua, ctx) = setup(
            r#"
            app.mapView.addOverlay("z", {onhover = function() return "z" end})
            app.mapView.addOverlay("a", {onhover = function() return "a" end})
            app.mapView.addOverlay("z", {onhover = function() return "z2" end})
            app.mapView.addOverlay("bad", {ondraw = "nope", onhover = 42})
            app.mapView.addOverlay("colours", {order = "5", ondraw = function(ctx)
                ctx.rect({x = "10", color = {300, -1, 0, 256}})
            end})
            app.mapView.addOverlay("malformed", {onhover = function()
                return {highlight = true, tooltip = "lost"}
            end})
            "#,
        );
        let (hover, errors) = update_overlay_hover(&lua, &ctx, Position::new(100, 100, 7), (0, 0));
        let texts: Vec<&str> = hover.tooltips.iter().map(|t| t.text.as_str()).collect();
        assert_eq!(texts, ["a", "z2"]);
        // Non-function onhover and malformed highlight both log.
        assert_eq!(errors.len(), 2, "{errors:?}");
        // Negative coordinates reset to the default state.
        let (hover, _) = update_overlay_hover(&lua, &ctx, Position::new(-5, 100, 7), (0, 0));
        assert_eq!((hover.x, hover.y, hover.z, hover.valid), (0, 0, 0, false));
        // Non-function ondraw logs; colour channels wrap through
        // unsigned char and numeric strings convert.
        let (commands, errors) = collect_overlay_commands(&lua, &ctx, &MapViewInfo::default());
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert!(errors[0].starts_with("Overlay 'bad' error:"));
        assert_eq!(commands.len(), 1);
        assert_eq!(commands[0].x, 10);
        assert_eq!(commands[0].color, [44, 255, 0, 0]);
        // MapViewInfo defaults from map_overlay.h.
        let view = MapViewInfo::default();
        assert_eq!((view.zoom, view.tile_size), (1.0, 32));
        // registerShow with a non-function ontoggle throws.
        assert!(lua
            .load(r#"app.mapView.registerShow("L", "x", {ontoggle = "no"})"#)
            .exec()
            .is_err());
    }

    #[test]
    fn emit_cancellable_and_context_menu() {
        let (lua, ctx) = setup(
            r#"
            seen = {}
            app.events:on("tileChanged", function(x) seen[#seen + 1] = "a" .. x end)
            app.events:on("tileChanged", function() error("bad listener") end)
            app.events:on("tileChanged", function(x) seen[#seen + 1] = "b" .. x end)
            app.events:on("other", function() seen[#seen + 1] = "other" end)
            app.events:on("guard", function() return true end)
            app.events:on("guard", function() seen[#seen + 1] = "never" end)
            app.addContextMenu("Do thing", function(x) seen[#seen + 1] = "menu" .. x end)
            "#,
        );
        let errors = emit_event(
            &ctx,
            "tileChanged",
            MultiValue::from_iter([Value::Integer(7)]),
        );
        assert_eq!(errors.len(), 1);
        assert!(errors[0].starts_with("Event 'tileChanged' error:"));
        let (consumed, errors) = emit_event_cancellable(&ctx, "guard", MultiValue::new());
        assert!(consumed && errors.is_empty());
        let (clicked, errors) =
            click_context_menu(&ctx, 0, MultiValue::from_iter([Value::Integer(9)]));
        assert!(clicked && errors.is_empty());
        assert!(!click_context_menu(&ctx, 5, MultiValue::new()).0);
        let seen: Vec<String> = lua
            .globals()
            .get::<Table>("seen")
            .unwrap()
            .sequence_values()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(seen, ["a7", "b7", "menu9"]);
    }
}
