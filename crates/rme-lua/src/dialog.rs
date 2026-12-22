//! Port of `lua/lua_dialog.cpp` (`Dialog`): the Aseprite-style
//! method-chaining dialog builder scripts use for generator
//! parameters. This module is the headless core: every widget kind
//! of the original (label/input/number/slider/check/radio/
//! combobox/button/color/item/file/image/list/grid/mapCanvas,
//! separator/newrow, tab/endtabs, wrap/box/panel containers),
//! its initial value, `data`/`bounds`/`dockable`/`activeTab`
//! properties, `modify`/`clear`/`repaint`/`layout`, and the
//! callback dispatch (`onchange`/`onclick`/`ondoubleclick`/
//! list+grid click info tables, tab-button and context-menu
//! callbacks, `onclose`) with the original's quirks (see below).
//! The egui window that renders a showing dialog lives in
//! `rme-app`; it mutates widget state and calls the `dialog_*`
//! interaction functions here, exactly where wx events fired.
//!
//! Modal `show()` (the default, `wait = true`) suspends the
//! script: scripts run on a Lua thread (see `manager`), and the
//! Lua-side `show` wrapper yields the dialog to the host, which
//! renders it and resumes the thread once the dialog closes —
//! the egui equivalent of wx `ShowModal`'s nested event loop.
//! Where no host can suspend (plain `lua-run`, a script calling
//! `show` outside a thread), `show` returns at once with the
//! widgets' initial values, like the headless `app.alert`
//! default. `wait = false` and dockable dialogs never suspend.
//!
//! Original quirks kept: button values start `false` and latch
//! `true` on click (also for an item widget with `onclick`);
//! ok/cancel/close buttons without `onclick` close the dialog;
//! check/radio clicks fire only `onchange` (radio never stores
//! one, so its `onclick` is dead); a combobox whose `option`
//! matches nothing reads back as `""`; list values are the
//! 1-based selection (0 = none) and are only collected into
//! `data` on read; `modify` on an item widget does not update
//! its value; bare `show()` keeps `wait` while `show({})`
//! resets it modal; the first tab page is active even when it
//! is a button tab; context-menu callbacks return the menu
//! item table. The GUI renders `mapCanvas` as a tile preview
//! and item picking as the Select Item search picker.
//! Deviations: modal `show` inside a callback returns at once
//! modeless (no nested wx event loop), `type(dlg)` is
//! `"table"` not `"userdata"`, and abandoned dialogs are not
//! garbage-collected.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use mlua::{Function, Lua, Result, Table, UserData, UserDataFields, UserDataMethods, Value};

use crate::editor_api::SharedLuaEditorContext;
use crate::image_api::LuaImage;

/// One entry of a context menu a callback returned
/// (`popupContextMenu`): separator rows have empty text.
#[derive(Clone)]
pub struct DialogMenuItem {
    pub text: String,
    pub separator: bool,
    pub enabled: bool,
    pub onclick: Option<Function>,
}

/// A widget value as `data` reports it (`LuaDialog::values`).
#[derive(Debug, Clone, PartialEq)]
pub enum DialogValue {
    Bool(bool),
    Int(i64),
    Float(f64),
    Text(String),
    Color(u8, u8, u8),
    Image(LuaImage),
    Map { x: i32, y: i32, z: i32, zoom: f64 },
}

impl DialogValue {
    fn to_lua(&self, lua: &Lua) -> Result<Value> {
        Ok(match self {
            DialogValue::Bool(value) => Value::Boolean(*value),
            DialogValue::Int(value) => Value::Integer(*value),
            DialogValue::Float(value) => Value::Number(*value),
            DialogValue::Text(value) => Value::String(lua.create_string(value)?),
            DialogValue::Color(red, green, blue) => {
                let table = lua.create_table()?;
                table.set("red", i32::from(*red))?;
                table.set("green", i32::from(*green))?;
                table.set("blue", i32::from(*blue))?;
                Value::Table(table)
            }
            DialogValue::Image(image) => Value::UserData(lua.create_userdata(image.clone())?),
            DialogValue::Map { x, y, z, zoom } => {
                let table = lua.create_table()?;
                table.set("x", *x)?;
                table.set("y", *y)?;
                table.set("z", *z)?;
                table.set("zoom", *zoom)?;
                Value::Table(table)
            }
        })
    }
}

/// A context menu a callback returned, with the info table its
/// item callbacks receive (`popupContextMenu`).
pub struct DialogContextMenu {
    pub items: Vec<DialogMenuItem>,
    info: Table,
}

impl DialogContextMenu {
    /// Fire item `index`'s `onclick(this, info)`.
    pub fn click(&self, state: &SharedDialog, index: usize) {
        if let Some(item) = self.items.get(index) {
            dialog_menu_item_clicked(state, item, self.info.clone());
        }
    }
}

/// One list/grid entry (`LuaListBoxItem`).
#[derive(Debug, Clone, Default)]
pub struct DialogListItem {
    pub text: String,
    pub icon: i32,
    pub tooltip: String,
    pub image: Option<LuaImage>,
}

/// `applyCommonOptions` + sizer options, stored for the GUI.
#[derive(Debug, Clone)]
pub struct DialogCommon {
    pub tooltip: String,
    pub enabled: bool,
    pub visible: bool,
    pub bgcolor: Option<(u8, u8, u8)>,
    pub fgcolor: Option<(u8, u8, u8)>,
    pub font_size: Option<i32>,
    pub font_weight: String,
    pub font_style: String,
    pub width: i32,
    pub height: i32,
    pub expand: Option<bool>,
    pub align: String,
    pub valign: String,
    pub padding: i32,
    pub margin: i32,
}

impl Default for DialogCommon {
    fn default() -> Self {
        Self {
            tooltip: String::new(),
            enabled: true,
            visible: true,
            bgcolor: None,
            fgcolor: None,
            font_size: None,
            font_weight: String::new(),
            font_style: String::new(),
            width: -1,
            height: -1,
            expand: None,
            align: String::new(),
            valign: String::new(),
            padding: 5,
            margin: 0,
        }
    }
}

/// The widget kinds of `LuaDialog`, with the state wx controls
/// held. Layout containers are markers in the same flat list,
/// like the original's sizer stack.
#[derive(Debug, Clone)]
pub enum DialogWidgetKind {
    Label {
        text: String,
    },
    Input {
        label: String,
        text: String,
        focus: bool,
    },
    Number {
        label: String,
        value: f64,
        min: f64,
        max: f64,
        decimals: i32,
    },
    Slider {
        label: String,
        value: i32,
        min: i32,
        max: i32,
    },
    Check {
        text: String,
        selected: bool,
    },
    Radio {
        text: String,
        selected: bool,
    },
    Combobox {
        label: String,
        options: Vec<String>,
        /// Index into `options`; `None` reads back as `""`.
        selection: Option<usize>,
    },
    Button {
        text: String,
        focus: bool,
        rounded: bool,
        hover_bg: Option<(u8, u8, u8)>,
        hover_fg: Option<(u8, u8, u8)>,
    },
    Color {
        label: String,
        red: u8,
        green: u8,
        blue: u8,
    },
    Item {
        label: String,
        item_id: i32,
        readonly: bool,
    },
    File {
        label: String,
        filename: String,
        filetypes: String,
        save: bool,
    },
    Image {
        label: String,
        image: LuaImage,
        width: i32,
        height: i32,
        smooth: bool,
    },
    List {
        items: Vec<DialogListItem>,
        selection: Option<usize>,
        width: i32,
        height: i32,
        icon_width: i32,
        icon_height: i32,
        item_height: i32,
        show_text: bool,
        smooth: bool,
    },
    Grid {
        label: String,
        items: Vec<DialogListItem>,
        selection: Option<usize>,
        icon_width: i32,
        icon_height: i32,
        cell_width: i32,
        cell_height: i32,
        label_wrap: bool,
        show_text: bool,
    },
    MapCanvas {
        label: String,
        x: i32,
        y: i32,
        z: i32,
        zoom: f64,
        client_w: i32,
        client_h: i32,
        light: bool,
        /// `modify{sync = true}` waiting for the GUI view.
        sync_pending: bool,
    },
    Separator,
    NewRow,
    Wrap {
        horizontal: bool,
    },
    EndWrap,
    Box {
        label: String,
        horizontal: bool,
        expand: bool,
    },
    EndBox,
    Panel {
        horizontal: bool,
        expand: bool,
    },
    EndPanel,
    /// A tab page; `index` into [`DialogState::tabs`]. Widgets
    /// after it belong to the page until the next tab/endtabs.
    Tab {
        index: usize,
    },
    EndTabs,
}

impl DialogWidgetKind {
    /// The original's `LuaDialogWidget::type` string.
    pub fn type_name(&self) -> &'static str {
        match self {
            DialogWidgetKind::Label { .. } => "label",
            DialogWidgetKind::Input { .. } => "input",
            DialogWidgetKind::Number { .. } => "number",
            DialogWidgetKind::Slider { .. } => "slider",
            DialogWidgetKind::Check { .. } => "check",
            DialogWidgetKind::Radio { .. } => "radio",
            DialogWidgetKind::Combobox { .. } => "combobox",
            DialogWidgetKind::Button { .. } => "button",
            DialogWidgetKind::Color { .. } => "color",
            DialogWidgetKind::Item { .. } => "item",
            DialogWidgetKind::File { .. } => "file",
            DialogWidgetKind::Image { .. } => "image",
            DialogWidgetKind::List { .. } => "list",
            DialogWidgetKind::Grid { .. } => "grid",
            DialogWidgetKind::MapCanvas { .. } => "mapCanvas",
            DialogWidgetKind::Panel { .. } => "panel",
            _ => "",
        }
    }
}

/// One widget (`LuaDialogWidget`) plus its callbacks.
#[derive(Clone)]
pub struct DialogWidget {
    pub id: String,
    pub kind: DialogWidgetKind,
    pub common: DialogCommon,
    pub onchange: Option<Function>,
    pub onclick: Option<Function>,
    pub ondoubleclick: Option<Function>,
    pub oncontextmenu: Option<Function>,
    pub onleftclick: Option<Function>,
    pub onrightclick: Option<Function>,
}

impl DialogWidget {
    fn new(id: String, kind: DialogWidgetKind, options: &Table) -> Result<Self> {
        Ok(Self {
            id,
            kind,
            common: parse_common(options)?,
            onchange: None,
            onclick: None,
            ondoubleclick: None,
            oncontextmenu: None,
            onleftclick: None,
            onrightclick: None,
        })
    }
}

/// One notebook page (`LuaDialogTab`).
#[derive(Clone)]
pub struct DialogTab {
    /// Notebook group: `endtabs` closes a group, the next
    /// `tab` starts a new notebook (the original clears
    /// `tabInfos` and creates a fresh `wxNotebook`).
    pub group: usize,
    pub id: String,
    pub text: String,
    pub is_button: bool,
    pub onclick: Option<Function>,
    pub oncontextmenu: Option<Function>,
}

/// The whole dialog state the GUI renders and Lua mutates.
pub struct DialogState {
    pub title: String,
    pub resizable: bool,
    pub topmost: bool,
    pub dockable: bool,
    pub dock_id: String,
    pub min_width: i32,
    pub min_height: i32,
    pub req_width: i32,
    pub req_height: i32,
    pub req_x: i32,
    pub req_y: i32,
    /// Current bounds (`getBounds`); the GUI keeps it updated
    /// from the egui window rect and applies `bounds_dirty`.
    pub bounds: [i32; 4],
    pub bounds_dirty: bool,
    pub widgets: Vec<DialogWidget>,
    pub tabs: Vec<DialogTab>,
    /// Active page of the latest notebook group.
    pub active_tab: Option<usize>,
    /// Active page per notebook group.
    pub active_tabs: BTreeMap<usize, usize>,
    /// Current notebook group (incremented by `endtabs`).
    pub tab_group: usize,
    /// The original's `widgets.size()`: only registered widgets
    /// count (label only with a non-empty id, panel yes;
    /// separator/newrow/wrap/box/tab/end* no) — auto ids are
    /// built from it.
    pub registered_count: usize,
    /// `show` asked to centre on the parent/screen; the GUI
    /// consumes it on the next frame.
    pub center_pending: bool,
    /// Constructor x/y not yet applied by the GUI.
    pub position_dirty: bool,
    pub values: BTreeMap<String, DialogValue>,
    /// `setData` entries that are not widget values (kept
    /// verbatim; widget ids are overwritten on collect, as in
    /// the original).
    pub extra_values: BTreeMap<String, Value>,
    pub showing: bool,
    pub wait_mode: bool,
    pub onclose: Option<Function>,
    /// The Lua proxy table scripts hold; callbacks receive it
    /// as `this`, like sol2 passed the usertype.
    pub self_value: Option<Value>,
    /// Callback/script errors the original showed as message
    /// boxes (`Script error: ...`); the GUI surfaces and drains
    /// them, headless callers can inspect them.
    pub errors: Vec<String>,
    pub repaint_count: usize,
    pub layout_count: usize,
}

pub type SharedDialog = Rc<RefCell<DialogState>>;

impl DialogState {
    fn new(title: String) -> Self {
        Self {
            title,
            resizable: true,
            topmost: false,
            dockable: false,
            dock_id: String::new(),
            min_width: -1,
            min_height: -1,
            req_width: -1,
            req_height: -1,
            req_x: -1,
            req_y: -1,
            bounds: [0, 0, 300, 200],
            bounds_dirty: false,
            widgets: Vec::new(),
            tabs: Vec::new(),
            active_tab: None,
            active_tabs: BTreeMap::new(),
            tab_group: 0,
            registered_count: 0,
            center_pending: false,
            position_dirty: false,
            values: BTreeMap::new(),
            extra_values: BTreeMap::new(),
            showing: false,
            wait_mode: true,
            onclose: None,
            self_value: None,
            errors: Vec::new(),
            repaint_count: 0,
            layout_count: 0,
        }
    }

    /// `collectAllValues`: refresh `values` from widget state.
    /// Item/image/button/label/panel values are event-driven in
    /// the original and stay as they are.
    pub fn collect_values(&mut self) {
        let widgets = self.widgets.clone();
        // `updateValue` breaks at the first widget with the id,
        // so with duplicate ids the first one wins.
        let mut seen = std::collections::BTreeSet::new();
        for widget in &widgets {
            if widget.id.is_empty() || !seen.insert(widget.id.clone()) {
                continue;
            }
            let value = match &widget.kind {
                DialogWidgetKind::Input { text, .. } => Some(DialogValue::Text(text.clone())),
                DialogWidgetKind::Number { value, .. } => Some(DialogValue::Float(*value)),
                DialogWidgetKind::Slider { value, .. } => Some(DialogValue::Int(i64::from(*value))),
                DialogWidgetKind::Check { selected, .. }
                | DialogWidgetKind::Radio { selected, .. } => Some(DialogValue::Bool(*selected)),
                DialogWidgetKind::Combobox {
                    options, selection, ..
                } => Some(DialogValue::Text(
                    selection
                        .and_then(|index| options.get(index))
                        .cloned()
                        .unwrap_or_default(),
                )),
                DialogWidgetKind::Color {
                    red, green, blue, ..
                } => Some(DialogValue::Color(*red, *green, *blue)),
                DialogWidgetKind::File { filename, .. } => {
                    Some(DialogValue::Text(filename.clone()))
                }
                DialogWidgetKind::List { selection, .. }
                | DialogWidgetKind::Grid { selection, .. } => Some(DialogValue::Int(
                    selection.map_or(0, |index| index as i64 + 1),
                )),
                DialogWidgetKind::MapCanvas { x, y, z, zoom, .. } => Some(DialogValue::Map {
                    x: *x,
                    y: *y,
                    z: *z,
                    zoom: *zoom,
                }),
                _ => None,
            };
            if let Some(value) = value {
                self.values.insert(widget.id.clone(), value);
            }
        }
    }

    fn widget_mut(&mut self, id: &str) -> Option<&mut DialogWidget> {
        self.widgets.iter_mut().find(|widget| widget.id == id)
    }
}

// ---------------------------------------------------------------------
// Option parsing helpers (sol2 `get_or` shapes)

fn opt_string(options: &Table, key: &str, default: &str) -> Result<String> {
    Ok(options
        .get::<Option<String>>(key)?
        .unwrap_or_else(|| default.to_owned()))
}

fn opt_bool(options: &Table, key: &str, default: bool) -> Result<bool> {
    Ok(options.get::<Option<bool>>(key)?.unwrap_or(default))
}

fn opt_i32(options: &Table, key: &str, default: i32) -> Result<i32> {
    Ok(options.get::<Option<i32>>(key)?.unwrap_or(default))
}

fn opt_f64(options: &Table, key: &str, default: f64) -> Result<f64> {
    Ok(options.get::<Option<f64>>(key)?.unwrap_or(default))
}

/// `std::clamp` shape without the panic: inverted or NaN
/// bounds (wx assert/UB territory) keep the value in the
/// wider interval instead of crashing the editor.
fn clamp_f64(value: f64, min: f64, max: f64) -> f64 {
    if min.is_nan() || max.is_nan() || value.is_nan() {
        return value;
    }
    value.clamp(min.min(max), min.max(max))
}

fn clamp_i32(value: i32, min: i32, max: i32) -> i32 {
    value.clamp(min.min(max), min.max(max))
}

fn opt_function(options: &Table, key: &str) -> Result<Option<Function>> {
    options.get::<Option<Function>>(key)
}

/// `parseColor`: table `{r,g,b}` (defaults 255) or `[1..3]`,
/// `#rgb`/`#rrggbb`, or a colour name.
fn parse_color(value: &Value) -> Result<Option<(u8, u8, u8)>> {
    parse_color_defaults(value, (255, 255, 255))
}

/// `parseColor` with explicit channel defaults (the button
/// hover parser defaults r=1, g=2, b=3 in the original).
/// Channels wrap like `unsigned char` (300 -> 44, -1 -> 255);
/// an invalid hex digit throws like `std::stoul`.
fn parse_color_defaults(value: &Value, defaults: (i32, i32, i32)) -> Result<Option<(u8, u8, u8)>> {
    match value {
        Value::Table(table) => {
            let channel = |key: &str, index: i64, default: i32| -> u8 {
                table
                    .get::<Option<i32>>(key)
                    .ok()
                    .flatten()
                    .or_else(|| table.get::<Option<i32>>(index).ok().flatten())
                    .unwrap_or(default) as u8
            };
            Ok(Some((
                channel("r", 1, defaults.0),
                channel("g", 2, defaults.1),
                channel("b", 3, defaults.2),
            )))
        }
        Value::String(text) => {
            let text = text.to_string_lossy();
            if let Some(hex) = text.strip_prefix('#') {
                let expanded = if hex.len() == 3 {
                    hex.chars().flat_map(|c| [c, c]).collect::<String>()
                } else {
                    hex.to_owned()
                };
                if expanded.len() == 6 {
                    // `std::stoul(..., 16)` throws on a bad digit
                    // (and stops at the first one, so a valid
                    // prefix still parses).
                    let prefix: String = expanded
                        .chars()
                        .take_while(|c| c.is_ascii_hexdigit())
                        .collect();
                    if prefix.is_empty() {
                        return Err(mlua::Error::runtime(
                            "stoul: no conversion could be performed",
                        ));
                    }
                    let value = u32::from_str_radix(&prefix, 16).unwrap_or(0);
                    return Ok(Some(((value >> 16) as u8, (value >> 8) as u8, value as u8)));
                }
                return Ok(Some((0, 0, 0)));
            }
            Ok(named_color(&text))
        }
        _ => Ok(None),
    }
}

/// The wx colour database (`wxColour(name)`, case-insensitive,
/// spaces optional in wx's lookup): the X11/CSS name set with
/// wx's own values where they differ (green is 0,255,0).
fn named_color(name: &str) -> Option<(u8, u8, u8)> {
    let key: String = name
        .chars()
        .filter(|c| !c.is_whitespace())
        .flat_map(|c| c.to_lowercase())
        .collect();
    let rgb = match key.as_str() {
        "aliceblue" => (240, 248, 255),
        "antiquewhite" => (250, 235, 215),
        "aquamarine" => (127, 255, 212),
        "azure" => (240, 255, 255),
        "beige" => (245, 245, 220),
        "bisque" => (255, 228, 196),
        "black" => (0, 0, 0),
        "blanchedalmond" => (255, 235, 205),
        "blue" => (0, 0, 255),
        "blueviolet" => (138, 43, 226),
        "brown" => (165, 42, 42),
        "burlywood" => (222, 184, 135),
        "cadetblue" => (95, 158, 160),
        "chartreuse" => (127, 255, 0),
        "chocolate" => (210, 105, 30),
        "coral" => (255, 127, 80),
        "cornflowerblue" => (100, 149, 237),
        "cornsilk" => (255, 248, 220),
        "crimson" => (220, 20, 60),
        "cyan" => (0, 255, 255),
        "darkblue" => (0, 0, 139),
        "darkcyan" => (0, 139, 139),
        "darkgoldenrod" => (184, 134, 11),
        "darkgray" | "darkgrey" => (169, 169, 169),
        "darkgreen" => (0, 100, 0),
        "darkkhaki" => (189, 183, 107),
        "darkmagenta" => (139, 0, 139),
        "darkolivegreen" => (85, 107, 47),
        "darkorange" => (255, 140, 0),
        "darkorchid" => (153, 50, 204),
        "darkred" => (139, 0, 0),
        "darksalmon" => (233, 150, 122),
        "darkseagreen" => (143, 188, 143),
        "darkslateblue" => (72, 61, 139),
        "darkslategray" | "darkslategrey" => (47, 79, 79),
        "darkturquoise" => (0, 206, 209),
        "darkviolet" => (148, 0, 211),
        "deeppink" => (255, 20, 147),
        "deepskyblue" => (0, 191, 255),
        "dimgray" | "dimgrey" => (105, 105, 105),
        "dodgerblue" => (30, 144, 255),
        "firebrick" => (178, 34, 34),
        "floralwhite" => (255, 250, 240),
        "forestgreen" => (34, 139, 34),
        "gainsboro" => (220, 220, 220),
        "ghostwhite" => (248, 248, 255),
        "gold" => (255, 215, 0),
        "goldenrod" => (218, 165, 32),
        "gray" | "grey" => (128, 128, 128),
        "green" => (0, 255, 0),
        "greenyellow" => (173, 255, 47),
        "honeydew" => (240, 255, 240),
        "hotpink" => (255, 105, 180),
        "indianred" => (205, 92, 92),
        "indigo" => (75, 0, 130),
        "ivory" => (255, 255, 240),
        "khaki" => (240, 230, 140),
        "lavender" => (230, 230, 250),
        "lavenderblush" => (255, 240, 245),
        "lawngreen" => (124, 252, 0),
        "lemonchiffon" => (255, 250, 205),
        "lightblue" => (173, 216, 230),
        "lightcoral" => (240, 128, 128),
        "lightcyan" => (224, 255, 255),
        "lightgoldenrodyellow" => (250, 250, 210),
        "lightgray" | "lightgrey" => (211, 211, 211),
        "lightgreen" => (144, 238, 144),
        "lightpink" => (255, 182, 193),
        "lightsalmon" => (255, 160, 122),
        "lightseagreen" => (32, 178, 170),
        "lightskyblue" => (135, 206, 250),
        "lightslategray" | "lightslategrey" => (119, 136, 153),
        "lightsteelblue" => (176, 196, 222),
        "lightyellow" => (255, 255, 224),
        "limegreen" => (50, 205, 50),
        "linen" => (250, 240, 230),
        "magenta" => (255, 0, 255),
        "maroon" => (128, 0, 0),
        "mediumaquamarine" => (102, 205, 170),
        "mediumblue" => (0, 0, 205),
        "mediumorchid" => (186, 85, 211),
        "mediumpurple" => (147, 112, 219),
        "mediumseagreen" => (60, 179, 113),
        "mediumslateblue" => (123, 104, 238),
        "mediumspringgreen" => (0, 250, 154),
        "mediumturquoise" => (72, 209, 204),
        "mediumvioletred" => (199, 21, 133),
        "midnightblue" => (25, 25, 112),
        "mintcream" => (245, 255, 250),
        "mistyrose" => (255, 228, 225),
        "moccasin" => (255, 228, 181),
        "navajowhite" => (255, 222, 173),
        "navy" => (0, 0, 128),
        "oldlace" => (253, 245, 230),
        "olive" => (128, 128, 0),
        "olivedrab" => (107, 142, 35),
        "orange" => (255, 165, 0),
        "orangered" => (255, 69, 0),
        "orchid" => (218, 112, 214),
        "palegoldenrod" => (238, 232, 170),
        "palegreen" => (152, 251, 152),
        "paleturquoise" => (175, 238, 238),
        "palevioletred" => (219, 112, 147),
        "papayawhip" => (255, 239, 213),
        "peachpuff" => (255, 218, 185),
        "peru" => (205, 133, 63),
        "pink" => (255, 192, 203),
        "plum" => (221, 160, 221),
        "powderblue" => (176, 224, 230),
        "purple" => (128, 0, 128),
        "red" => (255, 0, 0),
        "rosybrown" => (188, 143, 143),
        "royalblue" => (65, 105, 225),
        "saddlebrown" => (139, 69, 19),
        "salmon" => (250, 128, 114),
        "sandybrown" => (244, 164, 96),
        "seagreen" => (46, 139, 87),
        "seashell" => (255, 245, 238),
        "sienna" => (160, 82, 45),
        "silver" => (192, 192, 192),
        "skyblue" => (135, 206, 235),
        "slateblue" => (106, 90, 205),
        "slategray" | "slategrey" => (112, 128, 144),
        "snow" => (255, 250, 250),
        "springgreen" => (0, 255, 127),
        "steelblue" => (70, 130, 180),
        "tan" => (210, 180, 140),
        "teal" => (0, 128, 128),
        "thistle" => (216, 191, 216),
        "tomato" => (255, 99, 71),
        "turquoise" => (64, 224, 208),
        "violet" => (238, 130, 238),
        "violetred" => (208, 32, 144),
        "wheat" => (245, 222, 179),
        "white" => (255, 255, 255),
        "whitesmoke" => (245, 245, 245),
        "yellow" => (255, 255, 0),
        "yellowgreen" => (154, 205, 50),
        _ => return None,
    };
    Some(rgb)
}

fn parse_common(options: &Table) -> Result<DialogCommon> {
    let mut common = DialogCommon {
        tooltip: opt_string(options, "tooltip", "")?,
        enabled: opt_bool(options, "enabled", true)?,
        visible: opt_bool(options, "visible", true)?,
        font_size: options.get::<Option<i32>>("font_size")?,
        font_weight: opt_string(options, "font_weight", "")?,
        font_style: opt_string(options, "font_style", "")?,
        width: opt_i32(options, "width", -1)?,
        height: opt_i32(options, "height", -1)?,
        expand: options.get::<Option<bool>>("expand")?,
        align: opt_string(options, "align", "")?,
        valign: opt_string(options, "valign", "")?,
        padding: opt_i32(options, "padding", 5)?,
        margin: opt_i32(options, "margin", 0)?,
        ..DialogCommon::default()
    };
    if let Some(value) = options.get::<Option<Value>>("bgcolor")? {
        common.bgcolor = parse_color(&value)?;
    }
    if let Some(value) = options.get::<Option<Value>>("fgcolor")? {
        common.fgcolor = parse_color(&value)?;
    }
    Ok(common)
}

/// Merge `modify` common options over the stored ones (only the
/// keys present, like `applyCommonOptions`).
fn apply_common(common: &mut DialogCommon, options: &Table) -> Result<()> {
    if options.contains_key("tooltip")? {
        common.tooltip = opt_string(options, "tooltip", "")?;
    }
    if options.contains_key("enabled")? {
        common.enabled = opt_bool(options, "enabled", true)?;
    }
    if options.contains_key("visible")? {
        common.visible = opt_bool(options, "visible", true)?;
    }
    if let Some(value) = options.get::<Option<Value>>("bgcolor")? {
        common.bgcolor = parse_color(&value)?;
    }
    if let Some(value) = options.get::<Option<Value>>("fgcolor")? {
        common.fgcolor = parse_color(&value)?;
    }
    if options.contains_key("font_size")? {
        common.font_size = options.get::<Option<i32>>("font_size")?;
    }
    if options.contains_key("font_weight")? {
        common.font_weight = opt_string(options, "font_weight", "")?;
    }
    if options.contains_key("font_style")? {
        common.font_style = opt_string(options, "font_style", "")?;
    }
    if options.contains_key("width")? || options.contains_key("height")? {
        common.width = opt_i32(options, "width", -1)?;
        common.height = opt_i32(options, "height", -1)?;
    }
    Ok(())
}

/// `items` rows. For a list (`for_grid` false) an entry with
/// no valid image and `icon > 0` loads that sprite
/// (`LuaDialogListBox::AddItem`); the grid ignores `icon`
/// entirely in the original, so it does here too.
fn parse_list_items(
    ctx: &SharedLuaEditorContext,
    options: &Table,
    for_grid: bool,
) -> Result<Vec<DialogListItem>> {
    let mut items = Vec::new();
    if let Some(table) = options.get::<Option<Table>>("items")? {
        for pair in table.pairs::<Value, Value>() {
            let (_, value) = pair?;
            let Value::Table(item) = value else {
                continue;
            };
            let image = match item.get::<Option<Value>>("image")? {
                Some(Value::UserData(data)) => {
                    data.borrow::<LuaImage>().ok().map(|image| (*image).clone())
                }
                Some(Value::String(path)) => Some(crate::image_api::load_from_file(
                    ctx,
                    &path.to_string_lossy(),
                )),
                _ => None,
            };
            let icon = opt_i32(&item, "icon", 0)?;
            let image = match image {
                Some(image) if image.is_valid() => Some(image),
                other => {
                    if !for_grid && icon > 0 {
                        Some(crate::image_api::load_from_sprite(ctx, icon, false))
                    } else {
                        other
                    }
                }
            };
            items.push(DialogListItem {
                text: opt_string(&item, "text", "")?,
                icon,
                tooltip: opt_string(&item, "tooltip", "")?,
                image,
            });
        }
    }
    Ok(items)
}

fn parse_image_source(ctx: &SharedLuaEditorContext, options: &Table) -> Result<Option<LuaImage>> {
    if let Some(value) = options.get::<Option<Value>>("image")? {
        // `options["image"].get<LuaImage>()` throws on any
        // other type in the original.
        if let Value::UserData(data) = &value {
            if let Ok(image) = data.borrow::<LuaImage>() {
                return Ok(Some((*image).clone()));
            }
        }
        return Err(mlua::Error::runtime(format!(
            "stack index 1, expected LuaImage, received {}",
            value.type_name()
        )));
    }
    if let Some(path) = options.get::<Option<String>>("path")? {
        return Ok(Some(crate::image_api::load_from_file(ctx, &path)));
    }
    if let Some(item_id) = options.get::<Option<i32>>("itemid")? {
        return Ok(Some(crate::image_api::load_from_sprite(ctx, item_id, true)));
    }
    if let Some(sprite_id) = options.get::<Option<i32>>("spriteid")? {
        return Ok(Some(crate::image_api::load_from_sprite(
            ctx, sprite_id, false,
        )));
    }
    Ok(None)
}

// ---------------------------------------------------------------------
// Callback dispatch (wx event handlers of the original)

fn call_callback(
    state: &SharedDialog,
    callback: Option<Function>,
    args: impl mlua::IntoLuaMulti,
    error_prefix: &str,
) -> Option<Value> {
    let callback = callback?;
    match callback.call::<Value>(args) {
        Ok(value) => Some(value),
        Err(error) => {
            state
                .borrow_mut()
                .errors
                .push(format!("{error_prefix}{error}"));
            None
        }
    }
}

fn self_value(state: &SharedDialog) -> Value {
    state.borrow().self_value.clone().unwrap_or(Value::Nil)
}

/// `onWidgetChange`: collect the widget's value, fire `onchange`.
pub fn dialog_widget_changed(lua: &Lua, state: &SharedDialog, id: &str) {
    let _ = lua;
    let callback = {
        let mut state = state.borrow_mut();
        state.collect_values();
        state
            .widgets
            .iter()
            .find(|widget| widget.id == id)
            .and_then(|widget| widget.onchange.clone())
    };
    let this = self_value(state);
    call_callback(state, callback, this, "Script error: ");
}

/// `onWidgetDoubleClick`.
pub fn dialog_widget_double_clicked(state: &SharedDialog, id: &str) {
    let callback = {
        let mut state = state.borrow_mut();
        state.collect_values();
        state
            .widgets
            .iter()
            .find(|widget| widget.id == id)
            .and_then(|widget| widget.ondoubleclick.clone())
    };
    let this = self_value(state);
    call_callback(state, callback, this, "Script error: ");
}

/// `onButtonClick`: latch the value, fire `onclick`, or close
/// for ok/cancel/close ids without one.
pub fn dialog_button_clicked(lua: &Lua, state: &SharedDialog, id: &str) {
    let callback = {
        let mut state = state.borrow_mut();
        state.values.insert(id.to_owned(), DialogValue::Bool(true));
        state
            .widgets
            .iter()
            .find(|widget| widget.id == id)
            .and_then(|widget| widget.onclick.clone())
    };
    if callback.is_some() {
        let this = self_value(state);
        call_callback(state, callback, this, "Script error: ");
        return;
    }
    let lower = id.to_ascii_lowercase();
    if lower == "ok" || lower == "cancel" || lower == "close" {
        dialog_close(lua, state);
    }
}

/// `handleItemButtonClick`'s picker result: store the id and
/// fire `onchange` (only reached without `onclick`, not readonly).
pub fn dialog_item_picked(lua: &Lua, state: &SharedDialog, id: &str, item_id: i32) {
    {
        let mut state = state.borrow_mut();
        if let Some(widget) = state.widget_mut(id) {
            if let DialogWidgetKind::Item { item_id: slot, .. } = &mut widget.kind {
                *slot = item_id;
            }
        }
        state
            .values
            .insert(id.to_owned(), DialogValue::Int(i64::from(item_id)));
    }
    dialog_widget_changed(lua, state, id);
}

/// Which list/grid mouse callback fired.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DialogClickKind {
    Left,
    Right,
    ContextMenu,
}

fn click_info(
    lua: &Lua,
    type_name: &str,
    index: usize,
    item: &DialogListItem,
    id: &str,
) -> Result<Table> {
    let info = lua.create_table()?;
    info.set("type", type_name)?;
    info.set("index", index as i64 + 1)?;
    info.set("text", item.text.clone())?;
    if !item.tooltip.is_empty() {
        info.set("tooltip", item.tooltip.clone())?;
    }
    info.set("widget_id", id)?;
    Ok(info)
}

/// `handleListClick`/`handleGridClick`: select the row, store
/// the 1-based index, fire the click callback with the info
/// table. Context-menu clicks return the menu items instead.
pub fn dialog_list_clicked(
    lua: &Lua,
    state: &SharedDialog,
    id: &str,
    index: usize,
    kind: DialogClickKind,
) -> Option<DialogContextMenu> {
    let (callback, item, type_name) = {
        let mut state = state.borrow_mut();
        let widget = state.widgets.iter_mut().find(|w| w.id == id)?;
        let (items, selection, type_name) = match &mut widget.kind {
            DialogWidgetKind::List {
                items, selection, ..
            } => (items, selection, "list"),
            DialogWidgetKind::Grid {
                items, selection, ..
            } => (items, selection, "grid"),
            _ => return None,
        };
        let item = items.get(index).cloned()?;
        // Right click selects only with an onrightclick
        // handler; a bare oncontextmenu leaves it alone.
        if kind == DialogClickKind::Left
            || (kind == DialogClickKind::Right && widget.onrightclick.is_some())
        {
            *selection = Some(index);
        }
        let callback = match kind {
            DialogClickKind::Left => widget.onleftclick.clone(),
            DialogClickKind::Right => widget.onrightclick.clone(),
            DialogClickKind::ContextMenu => widget.oncontextmenu.clone(),
        };
        if kind == DialogClickKind::Left
            || (kind == DialogClickKind::Right && widget.onrightclick.is_some())
        {
            state
                .values
                .insert(id.to_owned(), DialogValue::Int(index as i64 + 1));
        }
        (callback, item, type_name)
    };
    let Ok(info) = click_info(lua, type_name, index, &item, id) else {
        return None;
    };
    let this = self_value(state);
    let result = call_callback(state, callback, (this, info.clone()), "Script error: ");
    if kind == DialogClickKind::ContextMenu {
        let items = menu_items(result);
        if !items.is_empty() {
            return Some(DialogContextMenu { items, info });
        }
    }
    None
}

/// Tab click: button tabs fire `onclick(this, info)` and never
/// activate; normal tabs become active.
pub fn dialog_tab_clicked(lua: &Lua, state: &SharedDialog, index: usize) {
    let (is_button, callback) = {
        let mut state = state.borrow_mut();
        let Some(tab) = state.tabs.get(index) else {
            return;
        };
        let is_button = tab.is_button;
        let group = tab.group;
        let callback = tab.onclick.clone();
        if !is_button {
            state.active_tabs.insert(group, index);
            if group == state.tab_group || state.active_tab.is_none() {
                state.active_tab = Some(index);
            }
        }
        (is_button, callback)
    };
    if is_button {
        if let Ok(info) = tab_info(lua, state, index) {
            let this = self_value(state);
            call_callback(state, callback, (this, info), "Script error: ");
        }
    }
}

/// Tab context menu (`handleTabContextMenu` + `popupContextMenu`).
pub fn dialog_tab_context_menu(
    lua: &Lua,
    state: &SharedDialog,
    index: usize,
) -> Option<DialogContextMenu> {
    let callback = state
        .borrow()
        .tabs
        .get(index)
        .and_then(|tab| tab.oncontextmenu.clone());
    let Ok(info) = tab_info(lua, state, index) else {
        return None;
    };
    let _ = info.set("type", "tab");
    let this = self_value(state);
    let result = call_callback(state, callback, (this, info.clone()), "Script error: ");
    let items = menu_items(result);
    if items.is_empty() {
        None
    } else {
        Some(DialogContextMenu { items, info })
    }
}

fn tab_info(lua: &Lua, state: &SharedDialog, index: usize) -> Result<Table> {
    let info = lua.create_table()?;
    let state = state.borrow();
    if let Some(tab) = state.tabs.get(index) {
        info.set("index", index as i64 + 1)?;
        info.set("text", tab.text.clone())?;
        info.set("id", tab.id.clone())?;
        info.set("is_button", tab.is_button)?;
    }
    Ok(info)
}

/// `popupContextMenu`'s item table: `{text, separator, enabled,
/// onclick}` rows; empty text also means separator.
fn menu_items(result: Option<Value>) -> Vec<DialogMenuItem> {
    let Some(Value::Table(items)) = result else {
        return Vec::new();
    };
    let mut menu = Vec::new();
    for pair in items.pairs::<Value, Value>() {
        let Ok((_, Value::Table(item))) = pair else {
            continue;
        };
        let separator = item
            .get::<Option<bool>>("separator")
            .ok()
            .flatten()
            .unwrap_or(false);
        let text = item
            .get::<Option<String>>("text")
            .ok()
            .flatten()
            .unwrap_or_default();
        if separator || text.is_empty() {
            menu.push(DialogMenuItem {
                text: String::new(),
                separator: true,
                enabled: false,
                onclick: None,
            });
            continue;
        }
        menu.push(DialogMenuItem {
            text,
            separator: false,
            enabled: item
                .get::<Option<bool>>("enabled")
                .ok()
                .flatten()
                .unwrap_or(true),
            onclick: item.get::<Option<Function>>("onclick").ok().flatten(),
        });
    }
    menu
}

/// Fire a chosen context-menu item (`onclick(this, info)`).
pub fn dialog_menu_item_clicked(state: &SharedDialog, item: &DialogMenuItem, info: Table) {
    let this = self_value(state);
    call_callback(state, item.onclick.clone(), (this, info), "Script error: ");
}

/// `close()` / window X: hide and fire `onclose` (no arguments),
/// even when already hidden, as the original does.
pub fn dialog_close(_lua: &Lua, state: &SharedDialog) {
    let callback = {
        let mut state = state.borrow_mut();
        state.showing = false;
        state.onclose.clone()
    };
    call_callback(state, callback, (), "Script error in onclose: ");
}

// ---------------------------------------------------------------------
// The Lua usertype (core) + proxy table with the yielding show

struct LuaDialog {
    state: SharedDialog,
    ctx: SharedLuaEditorContext,
}

impl LuaDialog {
    fn add_widget(&self, widget: DialogWidget, value: Option<DialogValue>) -> SharedDialog {
        let mut state = self.state.borrow_mut();
        // Registered in the original's `widgets` vector (the
        // auto-id counter): everything except layout markers
        // and id-less labels.
        let registered = match &widget.kind {
            DialogWidgetKind::Separator
            | DialogWidgetKind::NewRow
            | DialogWidgetKind::Wrap { .. }
            | DialogWidgetKind::EndWrap
            | DialogWidgetKind::Box { .. }
            | DialogWidgetKind::EndBox
            | DialogWidgetKind::EndPanel
            | DialogWidgetKind::Tab { .. }
            | DialogWidgetKind::EndTabs => false,
            DialogWidgetKind::Label { .. } => !widget.id.is_empty(),
            _ => true,
        };
        if registered {
            state.registered_count += 1;
        }
        if let Some(value) = value {
            state.values.insert(widget.id.clone(), value);
        }
        state.widgets.push(widget);
        drop(state);
        Rc::clone(&self.state)
    }

    fn widget_count(&self) -> usize {
        self.state.borrow().registered_count
    }
}

macro_rules! widget_method {
    ($methods:ident, $name:literal, $build:expr) => {
        $methods.add_method($name, |_, this, options: Table| {
            let build: &dyn Fn(&LuaDialog, &Table) -> Result<SharedDialog> = &$build;
            build(this, &options)?;
            Ok(LuaDialog {
                state: Rc::clone(&this.state),
                ctx: this.ctx.clone(),
            })
        });
    };
}

impl UserData for LuaDialog {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        fields.add_field_method_get("dockable", |_, this| Ok(this.state.borrow().dockable));
        fields.add_field_method_get("activeTab", |_, this| {
            let state = this.state.borrow();
            Ok(state
                .active_tab
                .and_then(|index| state.tabs.get(index))
                .map(|tab| tab.text.clone()))
        });
    }

    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        widget_method!(methods, "label", |this: &LuaDialog, options: &Table| {
            let id = opt_string(options, "id", "")?;
            let text = opt_string(options, "text", "label")?;
            let widget = DialogWidget::new(id, DialogWidgetKind::Label { text }, options)?;
            Ok(this.add_widget(widget, None))
        });
        widget_method!(methods, "input", |this: &LuaDialog, options: &Table| {
            let id = opt_string(options, "id", &format!("input_{}", this.widget_count()))?;
            let text = opt_string(options, "text", "")?;
            let mut widget = DialogWidget::new(
                id,
                DialogWidgetKind::Input {
                    label: opt_string(options, "label", "")?,
                    text: text.clone(),
                    focus: opt_bool(options, "focus", false)?,
                },
                options,
            )?;
            widget.onchange = opt_function(options, "onchange")?;
            Ok(this.add_widget(widget, Some(DialogValue::Text(text))))
        });
        widget_method!(methods, "number", |this: &LuaDialog, options: &Table| {
            let id = opt_string(options, "id", &format!("number_{}", this.widget_count()))?;
            // `text` wins over `value` in the original.
            let value = match options.get::<Option<f64>>("text")? {
                Some(text) => text,
                None => opt_f64(options, "value", 0.0)?,
            };
            let min = opt_f64(options, "min", -999999.0)?;
            let max = opt_f64(options, "max", 999999.0)?;
            let value = clamp_f64(value, min, max);
            let mut widget = DialogWidget::new(
                id,
                DialogWidgetKind::Number {
                    label: opt_string(options, "label", "")?,
                    value,
                    min,
                    max,
                    decimals: opt_i32(options, "decimals", 0)?,
                },
                options,
            )?;
            widget.onchange = opt_function(options, "onchange")?;
            Ok(this.add_widget(widget, Some(DialogValue::Float(value))))
        });
        widget_method!(methods, "slider", |this: &LuaDialog, options: &Table| {
            let id = opt_string(options, "id", &format!("slider_{}", this.widget_count()))?;
            let min = opt_i32(options, "min", 0)?;
            let max = opt_i32(options, "max", 100)?;
            let value = clamp_i32(opt_i32(options, "value", 0)?, min, max);
            let mut widget = DialogWidget::new(
                id,
                DialogWidgetKind::Slider {
                    label: opt_string(options, "label", "")?,
                    value,
                    min,
                    max,
                },
                options,
            )?;
            widget.onchange = opt_function(options, "onchange")?;
            Ok(this.add_widget(widget, Some(DialogValue::Int(i64::from(value)))))
        });
        widget_method!(methods, "check", |this: &LuaDialog, options: &Table| {
            let id = opt_string(options, "id", &format!("check_{}", this.widget_count()))?;
            let selected = opt_bool(options, "selected", false)?;
            let mut widget = DialogWidget::new(
                id,
                DialogWidgetKind::Check {
                    text: opt_string(options, "text", "")?,
                    selected,
                },
                options,
            )?;
            widget.onclick = opt_function(options, "onclick")?;
            widget.onchange = opt_function(options, "onchange")?;
            Ok(this.add_widget(widget, Some(DialogValue::Bool(selected))))
        });
        widget_method!(methods, "radio", |this: &LuaDialog, options: &Table| {
            let id = opt_string(options, "id", &format!("radio_{}", this.widget_count()))?;
            let selected = opt_bool(options, "selected", false)?;
            let mut widget = DialogWidget::new(
                id,
                DialogWidgetKind::Radio {
                    text: opt_string(options, "text", "")?,
                    selected,
                },
                options,
            )?;
            widget.onclick = opt_function(options, "onclick")?;
            if selected {
                // wx radio group: selecting one clears the rest.
                let mut state = this.state.borrow_mut();
                for other in &mut state.widgets {
                    if let DialogWidgetKind::Radio { selected, .. } = &mut other.kind {
                        *selected = false;
                    }
                }
            }
            Ok(this.add_widget(widget, Some(DialogValue::Bool(selected))))
        });
        widget_method!(methods, "combobox", |this: &LuaDialog, options: &Table| {
            let id = opt_string(options, "id", &format!("combobox_{}", this.widget_count()))?;
            let mut choices = Vec::new();
            if let Some(table) = options.get::<Option<Table>>("options")? {
                for choice in table.sequence_values::<String>() {
                    choices.push(choice?);
                }
            }
            let selected = opt_string(options, "option", "")?;
            let selection = if !selected.is_empty() {
                choices
                    .iter()
                    .position(|choice| choice.eq_ignore_ascii_case(&selected))
            } else if choices.is_empty() {
                None
            } else {
                Some(0)
            };
            let initial = if selected.is_empty() {
                choices.first().cloned().unwrap_or_default()
            } else {
                selected
            };
            let mut widget = DialogWidget::new(
                id,
                DialogWidgetKind::Combobox {
                    label: opt_string(options, "label", "")?,
                    options: choices,
                    selection,
                },
                options,
            )?;
            widget.onchange = opt_function(options, "onchange")?;
            Ok(this.add_widget(widget, Some(DialogValue::Text(initial))))
        });
        widget_method!(methods, "button", |this: &LuaDialog, options: &Table| {
            let id = opt_string(options, "id", &format!("button_{}", this.widget_count()))?;
            let (hover_bg, hover_fg) = match options.get::<Option<Table>>("hover")? {
                Some(hover) => (
                    match hover.get::<Option<Value>>("bgcolor")? {
                        Some(value) => parse_color_defaults(&value, (1, 2, 3))?,
                        None => None,
                    },
                    match hover.get::<Option<Value>>("fgcolor")? {
                        Some(value) => parse_color_defaults(&value, (1, 2, 3))?,
                        None => None,
                    },
                ),
                None => (None, None),
            };
            let mut widget = DialogWidget::new(
                id,
                DialogWidgetKind::Button {
                    text: opt_string(options, "text", "Button")?,
                    focus: opt_bool(options, "focus", false)?,
                    rounded: opt_bool(options, "rounded", false)?,
                    hover_bg,
                    hover_fg,
                },
                options,
            )?;
            widget.onclick = opt_function(options, "onclick")?;
            Ok(this.add_widget(widget, Some(DialogValue::Bool(false))))
        });
        widget_method!(methods, "color", |this: &LuaDialog, options: &Table| {
            let id = opt_string(options, "id", &format!("color_{}", this.widget_count()))?;
            let (red, green, blue) = match options.get::<Option<Table>>("color")? {
                Some(color) => {
                    let channel = |key: &str, index: i64| -> u8 {
                        color
                            .get::<Option<i32>>(key)
                            .ok()
                            .flatten()
                            .or_else(|| color.get::<Option<i32>>(index).ok().flatten())
                            .unwrap_or(0) as u8
                    };
                    (channel("red", 1), channel("green", 2), channel("blue", 3))
                }
                None => (0, 0, 0),
            };
            let mut widget = DialogWidget::new(
                id,
                DialogWidgetKind::Color {
                    label: opt_string(options, "label", "")?,
                    red,
                    green,
                    blue,
                },
                options,
            )?;
            widget.onchange = opt_function(options, "onchange")?;
            Ok(this.add_widget(widget, Some(DialogValue::Color(red, green, blue))))
        });
        widget_method!(methods, "item", |this: &LuaDialog, options: &Table| {
            let id = opt_string(options, "id", &format!("item_{}", this.widget_count()))?;
            let item_id = opt_i32(options, "itemid", 0)?;
            let mut widget = DialogWidget::new(
                id,
                DialogWidgetKind::Item {
                    label: opt_string(options, "label", "")?,
                    item_id,
                    readonly: opt_bool(options, "readonly", false)?,
                },
                options,
            )?;
            widget.onchange = opt_function(options, "onchange")?;
            widget.onclick = opt_function(options, "onclick")?;
            Ok(this.add_widget(widget, Some(DialogValue::Int(i64::from(item_id)))))
        });
        widget_method!(methods, "file", |this: &LuaDialog, options: &Table| {
            let id = opt_string(options, "id", &format!("file_{}", this.widget_count()))?;
            let filename = opt_string(options, "filename", "")?;
            let mut widget = DialogWidget::new(
                id,
                DialogWidgetKind::File {
                    label: opt_string(options, "label", "")?,
                    filename: filename.clone(),
                    filetypes: opt_string(options, "filetypes", "*.*")?,
                    save: opt_bool(options, "save", false)?,
                },
                options,
            )?;
            widget.onchange = opt_function(options, "onchange")?;
            Ok(this.add_widget(widget, Some(DialogValue::Text(filename))))
        });
        widget_method!(methods, "image", |this: &LuaDialog, options: &Table| {
            let id = opt_string(options, "id", &format!("image_{}", this.widget_count()))?;
            let image = parse_image_source(&this.ctx, options)?.unwrap_or_default();
            let widget = DialogWidget::new(
                id,
                DialogWidgetKind::Image {
                    label: opt_string(options, "label", "")?,
                    image: image.clone(),
                    width: opt_i32(options, "width", -1)?,
                    height: opt_i32(options, "height", -1)?,
                    smooth: opt_bool(options, "smooth", true)?,
                },
                options,
            )?;
            Ok(this.add_widget(widget, Some(DialogValue::Image(image))))
        });
        widget_method!(methods, "list", |this: &LuaDialog, options: &Table| {
            let id = opt_string(options, "id", &format!("list_{}", this.widget_count()))?;
            let items = parse_list_items(&this.ctx, options, false)?;
            let selection = opt_i32(options, "selection", 0)?;
            let selection = if selection > 0 && (selection as usize) <= items.len() {
                Some(selection as usize - 1)
            } else {
                None
            };
            let icon_size = opt_i32(options, "icon_size", -1)?;
            let (icon_width, icon_height) = if icon_size > 0 {
                (icon_size, icon_size)
            } else {
                (
                    opt_i32(options, "icon_width", 16)?,
                    opt_i32(options, "icon_height", 16)?,
                )
            };
            let mut widget = DialogWidget::new(
                id,
                DialogWidgetKind::List {
                    items,
                    selection,
                    width: opt_i32(options, "width", 200)?,
                    height: opt_i32(options, "height", 150)?,
                    icon_width,
                    icon_height,
                    item_height: opt_i32(options, "item_height", 24)?,
                    show_text: opt_bool(options, "show_text", true)?,
                    smooth: opt_bool(options, "smooth", true)?,
                },
                options,
            )?;
            widget.onchange = opt_function(options, "onchange")?;
            widget.ondoubleclick = opt_function(options, "ondoubleclick")?;
            widget.oncontextmenu = opt_function(options, "oncontextmenu")?;
            widget.onleftclick = opt_function(options, "onleftclick")?;
            widget.onrightclick = opt_function(options, "onrightclick")?;
            // No initial value in the original; collect fills it.
            Ok(this.add_widget(widget, None))
        });
        widget_method!(methods, "grid", |this: &LuaDialog, options: &Table| {
            let id = opt_string(options, "id", &format!("grid_{}", this.widget_count()))?;
            let mut icon_width = opt_i32(options, "icon_width", 32)?;
            let mut icon_height = opt_i32(options, "icon_height", 32)?;
            for (key, width) in [
                ("icon_size", true),
                ("item_size", true),
                ("item_width", true),
                ("item_height", false),
            ] {
                let value = opt_i32(options, key, -1)?;
                if value > 0 {
                    if width {
                        icon_width = value;
                    }
                    if key != "item_width" {
                        icon_height = value;
                    }
                }
            }
            if icon_width <= 0 {
                icon_width = 32;
            }
            if icon_height <= 0 {
                icon_height = 32;
            }
            let cell_size = opt_i32(options, "cell_size", -1)?;
            let (cell_width, cell_height) = if cell_size > 0 {
                (cell_size, cell_size)
            } else {
                (
                    opt_i32(options, "cell_width", -1)?,
                    opt_i32(options, "cell_height", -1)?,
                )
            };
            let show_text = opt_bool(options, "show_text", true)?;
            let mut items = parse_list_items(&this.ctx, options, true)?;
            if !show_text {
                for item in &mut items {
                    item.text.clear();
                }
            }
            let mut widget = DialogWidget::new(
                id,
                DialogWidgetKind::Grid {
                    label: opt_string(options, "label", "")?,
                    items,
                    selection: None,
                    icon_width,
                    icon_height,
                    cell_width,
                    cell_height,
                    label_wrap: opt_bool(options, "label_wrap", true)?,
                    show_text,
                },
                options,
            )?;
            widget.ondoubleclick = opt_function(options, "ondoubleclick")?;
            widget.onchange = opt_function(options, "onchange")?;
            widget.onleftclick = opt_function(options, "onleftclick")?;
            widget.onrightclick = opt_function(options, "onrightclick")?;
            widget.oncontextmenu = opt_function(options, "oncontextmenu")?;
            Ok(this.add_widget(widget, Some(DialogValue::Int(0))))
        });
        widget_method!(methods, "mapCanvas", |this: &LuaDialog, options: &Table| {
            if this.ctx.borrow().map.is_none() {
                // The original's error message box.
                this.state
                    .borrow_mut()
                    .errors
                    .push("You must have a map open to use the Map Canvas widget.".to_owned());
                return Ok(Rc::clone(&this.state));
            }
            let id = opt_string(options, "id", &format!("map_c_{}", this.widget_count()))?;
            let widget = DialogWidget::new(
                id,
                DialogWidgetKind::MapCanvas {
                    label: opt_string(options, "label", "")?,
                    x: 1000,
                    y: 1000,
                    z: 7,
                    zoom: 1.0,
                    client_w: 25,
                    client_h: 25,
                    light: false,
                    sync_pending: false,
                },
                options,
            )?;
            Ok(this.add_widget(widget, None))
        });
        methods.add_method("separator", |lua, this, options: Option<Table>| {
            let options = options.unwrap_or_else(|| lua.create_table().expect("table"));
            let widget = DialogWidget::new(String::new(), DialogWidgetKind::Separator, &options)?;
            this.add_widget(widget, None);
            Ok(LuaDialog {
                state: Rc::clone(&this.state),
                ctx: this.ctx.clone(),
            })
        });
        methods.add_method("newrow", |_, this, ()| {
            let widget = DialogWidget {
                id: String::new(),
                kind: DialogWidgetKind::NewRow,
                common: DialogCommon::default(),
                onchange: None,
                onclick: None,
                ondoubleclick: None,
                oncontextmenu: None,
                onleftclick: None,
                onrightclick: None,
            };
            this.add_widget(widget, None);
            Ok(LuaDialog {
                state: Rc::clone(&this.state),
                ctx: this.ctx.clone(),
            })
        });
        widget_method!(methods, "wrap", |this: &LuaDialog, options: &Table| {
            let horizontal = opt_string(options, "orient", "horizontal")? == "horizontal";
            let widget = DialogWidget::new(
                String::new(),
                DialogWidgetKind::Wrap { horizontal },
                options,
            )?;
            Ok(this.add_widget(widget, None))
        });
        widget_method!(methods, "box", |this: &LuaDialog, options: &Table| {
            let label = opt_string(options, "label", "")?;
            let expand = match options.get::<Option<bool>>("expand")? {
                Some(expand) => expand,
                None => label.is_empty(),
            };
            let widget = DialogWidget::new(
                String::new(),
                DialogWidgetKind::Box {
                    label,
                    horizontal: opt_string(options, "orient", "vertical")? == "horizontal",
                    expand,
                },
                options,
            )?;
            Ok(this.add_widget(widget, None))
        });
        widget_method!(methods, "panel", |this: &LuaDialog, options: &Table| {
            let id = opt_string(options, "id", &format!("panel_{}", this.widget_count()))?;
            let widget = DialogWidget::new(
                id,
                DialogWidgetKind::Panel {
                    horizontal: opt_string(options, "orient", "vertical")? == "horizontal",
                    expand: opt_bool(options, "expand", false)?,
                },
                options,
            )?;
            Ok(this.add_widget(widget, None))
        });
        for (name, kind) in [
            ("endwrap", DialogWidgetKind::EndWrap),
            ("endbox", DialogWidgetKind::EndBox),
            ("endpanel", DialogWidgetKind::EndPanel),
            ("endtabs", DialogWidgetKind::EndTabs),
        ] {
            methods.add_method(name, move |_, this, ()| {
                if name == "endtabs" {
                    this.state.borrow_mut().tab_group += 1;
                }
                let widget = DialogWidget {
                    id: String::new(),
                    kind: kind.clone(),
                    common: DialogCommon::default(),
                    onchange: None,
                    onclick: None,
                    ondoubleclick: None,
                    oncontextmenu: None,
                    onleftclick: None,
                    onrightclick: None,
                };
                this.add_widget(widget, None);
                Ok(LuaDialog {
                    state: Rc::clone(&this.state),
                    ctx: this.ctx.clone(),
                })
            });
        }
        widget_method!(methods, "tab", |this: &LuaDialog, options: &Table| {
            let tab = DialogTab {
                group: this.state.borrow().tab_group,
                id: opt_string(options, "id", &format!("tab_{}", this.widget_count()))?,
                text: opt_string(options, "text", "Tab")?,
                is_button: opt_bool(options, "button", false)?
                    || opt_bool(options, "is_button", false)?,
                onclick: opt_function(options, "onclick")?,
                oncontextmenu: opt_function(options, "oncontextmenu")?,
            };
            let insert_index = opt_i32(options, "index", -1)?;
            let mut state = this.state.borrow_mut();
            let group = state.tab_group;
            // Insert position is within the current notebook.
            let group_start = state
                .tabs
                .iter()
                .position(|tab| tab.group == group)
                .unwrap_or(state.tabs.len());
            let index = if insert_index > 0 {
                let index = (group_start + insert_index as usize - 1).min(state.tabs.len());
                state.tabs.insert(index, tab);
                // Shift marker/active indices at or after the
                // insert, like the notebook shifting its pages.
                for widget in &mut state.widgets {
                    if let DialogWidgetKind::Tab { index: marker } = &mut widget.kind {
                        if *marker >= index {
                            *marker += 1;
                        }
                    }
                }
                for active in state.active_tabs.values_mut() {
                    if *active >= index {
                        *active += 1;
                    }
                }
                if let Some(active) = state.active_tab {
                    if active >= index {
                        state.active_tab = Some(active + 1);
                    }
                }
                index
            } else {
                state.tabs.push(tab);
                state.tabs.len() - 1
            };
            // wxNotebook selects its first page, button or not;
            // later pages do not steal the selection.
            state.active_tabs.entry(group).or_insert(index);
            state.active_tab = state.active_tabs.get(&group).copied();
            state.widgets.push(DialogWidget {
                id: String::new(),
                kind: DialogWidgetKind::Tab { index },
                common: DialogCommon::default(),
                onchange: None,
                onclick: None,
                ondoubleclick: None,
                oncontextmenu: None,
                onleftclick: None,
                onrightclick: None,
            });
            drop(state);
            Ok(Rc::clone(&this.state))
        });

        // Dialog control. `show` itself is the Lua proxy wrapper
        // (it must yield from Lua); `_show_begin` is its Rust half.
        methods.add_method("_show_begin", |_, this, options: Option<Table>| {
            let mut state = this.state.borrow_mut();
            if state.dockable {
                state.showing = true;
                return Ok(false);
            }
            if let Some(options) = &options {
                // `waitMode = opts.get_or("wait", true)`: an
                // options table without wait resets to modal;
                // only a bare show() keeps the previous mode.
                state.wait_mode = opt_bool(options, "wait", true)?;
                if let Some(bounds) = options.get::<Option<Table>>("bounds")? {
                    apply_bounds(&mut state, &bounds)?;
                } else if state.req_x == -1 && state.req_y == -1 {
                    let mut wants_center = true;
                    if let Some(Value::Boolean(flag)) = options.get::<Option<Value>>("center")? {
                        wants_center = flag;
                    }
                    state.center_pending = wants_center;
                }
            } else if state.req_x == -1 && state.req_y == -1 {
                state.center_pending = true;
            }
            state.showing = true;
            Ok(state.wait_mode && !state.dockable)
        });
        methods.add_method("close", |lua, this, ()| {
            dialog_close(lua, &this.state);
            Ok(())
        });
        methods.add_method("modify", |_, this, options: Table| {
            modify_dialog(&this.ctx, &this.state, &options)?;
            Ok(LuaDialog {
                state: Rc::clone(&this.state),
                ctx: this.ctx.clone(),
            })
        });
        methods.add_method("repaint", |_, this, ()| {
            this.state.borrow_mut().repaint_count += 1;
            Ok(())
        });
        methods.add_method("layout", |_, this, ()| {
            this.state.borrow_mut().layout_count += 1;
            Ok(())
        });
        methods.add_method("clear", |_, this, ()| {
            let mut state = this.state.borrow_mut();
            state.widgets.clear();
            state.values.clear();
            state.extra_values.clear();
            state.tabs.clear();
            state.active_tab = None;
            state.active_tabs.clear();
            state.tab_group = 0;
            state.registered_count = 0;
            Ok(())
        });
        methods.add_method("_get_data", |lua, this, ()| {
            let mut state = this.state.borrow_mut();
            state.collect_values();
            let data = lua.create_table()?;
            for (id, value) in &state.extra_values {
                data.set(id.clone(), value.clone())?;
            }
            for (id, value) in &state.values {
                data.set(id.clone(), value.to_lua(lua)?)?;
            }
            Ok(data)
        });
        methods.add_method("_set_data", |_, this, data: Table| {
            let mut state = this.state.borrow_mut();
            for pair in data.pairs::<String, Value>() {
                let (id, value) = pair?;
                state.extra_values.insert(id, value);
            }
            Ok(())
        });
        methods.add_method("_get_bounds", |lua, this, ()| {
            let state = this.state.borrow();
            let bounds = lua.create_table()?;
            bounds.set("x", state.bounds[0])?;
            bounds.set("y", state.bounds[1])?;
            bounds.set("width", state.bounds[2])?;
            bounds.set("height", state.bounds[3])?;
            Ok(bounds)
        });
        methods.add_method("_set_bounds", |_, this, bounds: Table| {
            apply_bounds(&mut this.state.borrow_mut(), &bounds)
        });
    }
}

fn apply_bounds(state: &mut DialogState, bounds: &Table) -> Result<()> {
    state.bounds[0] = opt_i32(bounds, "x", state.bounds[0])?;
    state.bounds[1] = opt_i32(bounds, "y", state.bounds[1])?;
    state.bounds[2] = opt_i32(bounds, "width", state.bounds[2])?;
    state.bounds[3] = opt_i32(bounds, "height", state.bounds[3])?;
    state.bounds_dirty = true;
    Ok(())
}

/// `LuaDialog::modify`: per-type property branches, first widget
/// with the id only, common options last.
fn modify_dialog(
    ctx: &SharedLuaEditorContext,
    state: &SharedDialog,
    options: &Table,
) -> Result<()> {
    for pair in options.pairs::<String, Table>() {
        let (id, props) = pair?;
        let mut state = state.borrow_mut();
        let Some(widget) = state.widgets.iter_mut().find(|w| w.id == id) else {
            continue;
        };
        let mut pending_value: Option<DialogValue> = None;
        match &mut widget.kind {
            DialogWidgetKind::MapCanvas {
                x,
                y,
                z,
                zoom,
                client_w,
                client_h,
                light,
                sync_pending,
                ..
            } => {
                if props.contains_key("x")? && props.contains_key("y")? {
                    *x = opt_i32(&props, "x", 1000)?;
                    *y = opt_i32(&props, "y", 1000)?;
                    *z = opt_i32(&props, "z", *z)?;
                }
                if props.contains_key("zoom")? {
                    *zoom = opt_f64(&props, "zoom", 1.0)?.clamp(0.125, 25.0);
                }
                if props.contains_key("floor")? {
                    *z = opt_i32(&props, "floor", 7)?;
                }
                if opt_bool(&props, "sync", false)? {
                    *sync_pending = true;
                }
                if props.contains_key("client_w")? && props.contains_key("client_h")? {
                    *client_w = opt_i32(&props, "client_w", 25)?;
                    *client_h = opt_i32(&props, "client_h", 25)?;
                }
                if props.contains_key("light")? {
                    *light = opt_bool(&props, "light", false)?;
                }
            }
            DialogWidgetKind::Input { text, .. } => {
                if props.contains_key("text")? {
                    *text = opt_string(&props, "text", "")?;
                }
            }
            DialogWidgetKind::Number {
                value, min, max, ..
            } => {
                if props.contains_key("value")? {
                    *value = clamp_f64(opt_f64(&props, "value", 0.0)?, *min, *max);
                }
            }
            DialogWidgetKind::Check { selected, .. } => {
                if props.contains_key("selected")? {
                    *selected = opt_bool(&props, "selected", false)?;
                }
            }
            DialogWidgetKind::Item { item_id, .. } => {
                // Sets the sprite only; the value stays stale.
                if props.contains_key("itemid")? {
                    *item_id = opt_i32(&props, "itemid", 0)?;
                }
            }
            DialogWidgetKind::Label { text } => {
                if props.contains_key("text")? {
                    *text = opt_string(&props, "text", "")?;
                }
            }
            DialogWidgetKind::Combobox {
                options: choices,
                selection,
                ..
            } => {
                if let Some(table) = props.get::<Option<Table>>("options")? {
                    choices.clear();
                    *selection = None;
                    for choice in table.sequence_values::<String>() {
                        choices.push(choice?);
                    }
                }
                if props.contains_key("option")? {
                    let selected = opt_string(&props, "option", "")?;
                    if let Some(index) = choices
                        .iter()
                        .position(|c| c.eq_ignore_ascii_case(&selected))
                    {
                        *selection = Some(index);
                        pending_value = Some(DialogValue::Text(choices[index].clone()));
                    }
                } else if !choices.is_empty() && selection.is_none() {
                    *selection = Some(0);
                    pending_value = Some(DialogValue::Text(choices[0].clone()));
                }
            }
            DialogWidgetKind::List {
                items,
                selection,
                icon_width,
                icon_height,
                item_height,
                show_text,
                smooth,
                ..
            } => {
                if props.contains_key("icon_width")?
                    || props.contains_key("icon_height")?
                    || props.contains_key("icon_size")?
                {
                    *icon_width = opt_i32(&props, "icon_width", *icon_width)?;
                    *icon_height = opt_i32(&props, "icon_height", *icon_height)?;
                    let icon_size = opt_i32(&props, "icon_size", -1)?;
                    if icon_size > 0 {
                        *icon_width = icon_size;
                        *icon_height = icon_size;
                    }
                }
                if props.contains_key("item_height")? {
                    *item_height = opt_i32(&props, "item_height", *item_height)?;
                }
                if props.contains_key("show_text")? {
                    *show_text = opt_bool(&props, "show_text", true)?;
                }
                if props.contains_key("smooth")? {
                    *smooth = opt_bool(&props, "smooth", true)?;
                }
                if props.contains_key("items")? {
                    *items = parse_list_items(ctx, &props, false)?;
                    *selection = None;
                }
                if props.contains_key("selection")? {
                    let wanted = opt_i32(&props, "selection", 0)?;
                    *selection = if wanted > 0 && (wanted as usize) <= items.len() {
                        Some(wanted as usize - 1)
                    } else {
                        None
                    };
                }
            }
            DialogWidgetKind::Grid {
                items,
                selection,
                icon_width,
                icon_height,
                cell_width,
                cell_height,
                ..
            } => {
                let old_icon = (*icon_width, *icon_height);
                let mut update_icon = false;
                for (key, is_width) in [
                    ("icon_size", true),
                    ("item_size", true),
                    ("item_width", true),
                    ("item_height", false),
                    ("icon_width", true),
                    ("icon_height", false),
                ] {
                    let value = opt_i32(&props, key, -1)?;
                    if value > 0 {
                        if is_width {
                            *icon_width = value;
                        }
                        if key != "item_width" {
                            *icon_height = value;
                        }
                        update_icon = true;
                    }
                }
                // Without `items` the new icon size only feeds
                // the cell spacing in the original; the control
                // keeps its old iconWidth/iconHeight.
                let pending_icon = (*icon_width, *icon_height);
                if !props.contains_key("items")? {
                    *icon_width = old_icon.0;
                    *icon_height = old_icon.1;
                }
                let _ = update_icon;
                let mut update_cell = false;
                let cell_size = opt_i32(&props, "cell_size", -1)?;
                if cell_size > 0 {
                    *cell_width = cell_size;
                    *cell_height = cell_size;
                    update_cell = true;
                }
                if opt_i32(&props, "cell_width", -1)? > 0 {
                    *cell_width = opt_i32(&props, "cell_width", -1)?;
                    update_cell = true;
                }
                if opt_i32(&props, "cell_height", -1)? > 0 {
                    *cell_height = opt_i32(&props, "cell_height", -1)?;
                    update_cell = true;
                }
                if update_cell {
                    if *cell_width <= 0 {
                        *cell_width = pending_icon.0 + 8;
                    }
                    if *cell_height <= 0 {
                        *cell_height = pending_icon.1 + 8;
                    }
                }
                if props.contains_key("selection")? {
                    let wanted = opt_i32(&props, "selection", 0)?;
                    *selection = if wanted > 0 && (wanted as usize) <= items.len() {
                        Some(wanted as usize - 1)
                    } else {
                        None
                    };
                }
                if props.contains_key("items")? {
                    // `DeleteAllItems` drops the selection set
                    // just above, and the text is not cleared
                    // here even with show_text=false (only the
                    // constructor clears it).
                    *items = parse_list_items(ctx, &props, true)?;
                    *selection = None;
                }
            }
            DialogWidgetKind::Image {
                image,
                width,
                height,
                smooth,
                ..
            } => {
                if let Some(new_image) = parse_image_source(ctx, &props)? {
                    if new_image.is_valid() {
                        *width = opt_i32(&props, "width", -1)?;
                        *height = opt_i32(&props, "height", -1)?;
                        *smooth = opt_bool(&props, "smooth", true)?;
                        *image = new_image.clone();
                        pending_value = Some(DialogValue::Image(new_image));
                    }
                }
            }
            _ => {}
        }
        apply_common(&mut widget.common, &props)?;
        if let Some(value) = pending_value {
            state.values.insert(id.clone(), value);
        }
    }
    Ok(())
}

/// The dialog a yielded script thread is waiting on: the
/// proxy table `show` yielded, matched against the registry.
pub fn dialog_for_yield(ctx: &SharedLuaEditorContext, yielded: &Value) -> Option<SharedDialog> {
    ctx.borrow()
        .dialogs
        .iter()
        .rev()
        .find(|dialog| {
            dialog
                .borrow()
                .self_value
                .as_ref()
                .is_some_and(|self_value| self_value == yielded)
        })
        .cloned()
}

/// `LuaAPI::registerDialog`: `Dialog(title)` / `Dialog{...}`
/// constructor returning the proxy table whose `show` yields.
pub fn register_dialog(lua: &Lua, ctx: &SharedLuaEditorContext) -> Result<()> {
    // The proxy: forwards methods/properties to the core
    // userdata, converts chaining returns back to itself, and
    // defines `show` in Lua so `coroutine.yield` is yieldable.
    lua.load(
        r#"
        function __rme_dialog_wrap(core)
            local proxy = { _core = core }
            local mt = {}
            mt.__index = function(t, k)
                if k == "show" then
                    return function(_, options)
                        local wait = core:_show_begin(options)
                        if wait and coroutine.isyieldable() then
                            coroutine.yield(t)
                        end
                        return t
                    end
                elseif k == "data" then
                    return core:_get_data()
                elseif k == "bounds" then
                    return core:_get_bounds()
                end
                local v = core[k]
                if type(v) == "function" then
                    return function(_, ...)
                        local r = v(core, ...)
                        -- Chaining methods return a fresh core
                        -- userdata wrapping the same state.
                        if type(r) == "userdata" then return t end
                        return r
                    end
                end
                return v
            end
            mt.__newindex = function(t, k, v)
                if k == "data" then
                    core:_set_data(v)
                elseif k == "bounds" then
                    core:_set_bounds(v)
                elseif k == "dockable" or k == "activeTab" then
                    error("attempt to set a read-only property: " .. k, 2)
                else
                    rawset(t, k, v)
                end
            end
            return setmetatable(proxy, mt)
        end
        "#,
    )
    .exec()?;
    let wrap: Function = lua.globals().get("__rme_dialog_wrap")?;
    lua.globals().set("__rme_dialog_wrap", Value::Nil)?;

    let table = lua.create_table()?;
    let metatable = lua.create_table()?;
    {
        let ctx = ctx.clone();
        metatable.set(
            "__call",
            lua.create_function(move |lua, args: mlua::MultiValue| {
                let mut values = args.into_iter();
                let _ = values.next(); // the Dialog table itself
                let state = match values.next() {
                    Some(Value::String(title)) => DialogState::new(title.to_string_lossy()),
                    Some(Value::Table(options)) => {
                        let mut state =
                            DialogState::new(opt_string(&options, "title", "Script Dialog")?);
                        state.resizable = opt_bool(&options, "resizable", true)?;
                        state.topmost = opt_bool(&options, "topmost", false)?;
                        state.req_width = opt_i32(&options, "width", -1)?;
                        state.req_height = opt_i32(&options, "height", -1)?;
                        state.req_x = opt_i32(&options, "x", -1)?;
                        state.req_y = opt_i32(&options, "y", -1)?;
                        state.bounds = [
                            if state.req_x != -1 { state.req_x } else { 0 },
                            if state.req_y != -1 { state.req_y } else { 0 },
                            if state.req_width != -1 {
                                state.req_width
                            } else {
                                300
                            },
                            if state.req_height != -1 {
                                state.req_height
                            } else {
                                200
                            },
                        ];
                        state.position_dirty = state.req_x != -1 || state.req_y != -1;
                        state.dockable = opt_bool(&options, "dockable", false)?;
                        if state.dockable {
                            state.dock_id = opt_string(&options, "id", &state.title.clone())?;
                            state.min_width = opt_i32(
                                &options,
                                "min_width",
                                if state.req_width != -1 {
                                    state.req_width
                                } else {
                                    200
                                },
                            )?;
                            state.min_height = opt_i32(
                                &options,
                                "min_height",
                                if state.req_height != -1 {
                                    state.req_height
                                } else {
                                    150
                                },
                            )?;
                        }
                        state.onclose = opt_function(&options, "onclose")?;
                        state
                    }
                    _ => {
                        return Err(mlua::Error::runtime(
                            "Dialog expects a title string or an options table",
                        ))
                    }
                };
                let shared: SharedDialog = Rc::new(RefCell::new(state));
                ctx.borrow_mut().dialogs.push(Rc::clone(&shared));
                let core = lua.create_userdata(LuaDialog {
                    state: Rc::clone(&shared),
                    ctx: ctx.clone(),
                })?;
                let proxy: Value = wrap.call(Value::UserData(core))?;
                shared.borrow_mut().self_value = Some(proxy.clone());
                Ok(proxy)
            })?,
        )?;
    }
    // sol2 usertype members as unbound functions
    // (`Dialog.label(dialog, "...")`, `Dialog.data(dialog)`).
    crate::table_helpers::set_usertype_members(
        lua,
        &table,
        &["data", "bounds", "dockable", "activeTab"],
        &[
            "label",
            "input",
            "number",
            "slider",
            "check",
            "radio",
            "combobox",
            "button",
            "color",
            "item",
            "file",
            "image",
            "separator",
            "newrow",
            "tab",
            "endtabs",
            "wrap",
            "endwrap",
            "box",
            "endbox",
            "panel",
            "endpanel",
            "mapCanvas",
            "list",
            "grid",
            "show",
            "close",
            "modify",
            "repaint",
            "clear",
            "layout",
        ],
    )?;
    table.set_metatable(Some(metatable));
    lua.globals().set("Dialog", table)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor_api::LuaEditorContext;

    fn setup() -> (Lua, SharedLuaEditorContext) {
        let ctx = LuaEditorContext::empty().shared();
        let lua = Lua::new();
        crate::image_api::register_image(&lua, &ctx).unwrap();
        register_dialog(&lua, &ctx).unwrap();
        (lua, ctx)
    }

    fn run(lua: &Lua, code: &str) {
        lua.load(code).exec().unwrap();
    }

    #[test]
    fn builder_values_and_data() {
        let (lua, ctx) = setup();
        run(
            &lua,
            r#"
            local dlg = Dialog({title = "Gen", width = 400})
            dlg:label({text = "Hi"})
            dlg:separator()
            dlg:number({id = "cx", label = "X:", value = 1000, min = 1, max = 65000})
            dlg:number({id = "over", value = 999, min = 0, max = 10})
            dlg:input({id = "brush", label = "Brush:", text = "mountain"})
            dlg:check({id = "flag", text = "Flag", selected = true})
            dlg:slider({id = "pct", value = 45, min = 0, max = 100})
            dlg:combobox({id = "mode", options = {"a", "b"}, option = "b"})
            dlg:combobox({id = "missing", options = {"a"}, option = "zzz"})
            dlg:color({id = "tint", color = {red = 10, green = 20, blue = 30}})
            dlg:button({id = "go", text = "Go", focus = true})
            dlg:file({id = "path", filename = "x.otbm", filetypes = "*.otbm"})
            dlg:item({id = "thing", itemid = 4526})
            local data = dlg.data
            assert(data.cx == 1000 and data.over == 10)
            assert(data.brush == "mountain" and data.flag == true)
            assert(data.pct == 45 and data.mode == "b")
            assert(data.missing == "", data.missing)
            assert(data.tint.red == 10 and data.tint.blue == 30)
            assert(data.go == false and data.path == "x.otbm")
            assert(data.thing == 4526)
            assert(dlg.dockable == false and dlg.activeTab == nil)
            assert(dlg.bounds.width == 400)
            dlg.bounds = {x = 5, y = 6, width = 500, height = 300}
            assert(dlg.bounds.x == 5 and dlg.bounds.height == 300)
            -- setData extras survive, widget ids collect over them.
            dlg.data = {extra = 7, cx = 1}
            assert(dlg.data.extra == 7 and dlg.data.cx == 1000)
            -- Chaining returns the same dialog.
            assert(dlg:newrow():label({text = "x"}) == dlg)
            local plain = Dialog("Plain")
            assert(plain.bounds.width == 300)
            "#,
        );
        assert_eq!(ctx.borrow().dialogs.len(), 2);
    }

    #[test]
    fn callbacks_and_close_semantics() {
        let (lua, ctx) = setup();
        run(
            &lua,
            r#"
            closed = 0
            local dlg = Dialog({title = "T", onclose = function() closed = closed + 1 end})
            dlg:button({id = "go", text = "Go", onclick = function(d)
                assert(d == dlg)
                d:close()
            end})
            dlg:button({id = "cancel", text = "Cancel"})
            dlg:show({wait = false})
            _G.dlg = dlg
            "#,
        );
        let state = ctx.borrow().dialogs[0].clone();
        assert!(state.borrow().showing);
        dialog_button_clicked(&lua, &state, "go");
        assert!(!state.borrow().showing);
        assert_eq!(
            state.borrow().values.get("go"),
            Some(&DialogValue::Bool(true))
        );
        run(&lua, "assert(closed == 1)");
        // ok/cancel/close without onclick close; onclose refires.
        state.borrow_mut().showing = true;
        dialog_button_clicked(&lua, &state, "cancel");
        assert!(!state.borrow().showing);
        run(&lua, "assert(closed == 2)");
        // Callback errors land in the error list, not as throws.
        run(
            &lua,
            "dlg:button({id = 'bad', onclick = function() error('boom') end})",
        );
        dialog_button_clicked(&lua, &state, "bad");
        assert!(state
            .borrow()
            .errors
            .iter()
            .any(|error| error.starts_with("Script error: ") && error.contains("boom")));
    }

    #[test]
    fn list_grid_tabs_and_modify() {
        let (lua, ctx) = setup();
        run(
            &lua,
            r#"
            local dlg = Dialog({title = "T"})
            dlg:tab({id = "one", text = "One"})
            dlg:list({id = "lst", items = {{text = "a"}, {text = "b", tooltip = "tip"}},
                      selection = 2,
                      onleftclick = function(d, info)
                          _G.clicked = info.index .. ":" .. info.text .. ":" .. info.type
                      end})
            dlg:tab({id = "act", text = "Act", button = true,
                     onclick = function(d, info) _G.tabbed = info.id end})
            dlg:grid({id = "grd", items = {{text = "g1"}, {text = "g2"}}})
            dlg:endtabs()
            assert(dlg.activeTab == "One")
            assert(dlg.data.lst == 2 and dlg.data.grd == 0)
            dlg:modify({lst = {selection = 1}, grd = {selection = 2}})
            assert(dlg.data.lst == 1 and dlg.data.grd == 2)
            dlg:modify({lst = {items = {{text = "only"}}}})
            assert(dlg.data.lst == 0)
            _G.dlg = dlg
            "#,
        );
        let state = ctx.borrow().dialogs[0].clone();
        dialog_list_clicked(&lua, &state, "lst", 0, DialogClickKind::Left);
        run(&lua, "assert(clicked == '1:only:list', clicked)");
        // Button tab fires onclick and never activates.
        dialog_tab_clicked(&lua, &state, 1);
        run(&lua, "assert(tabbed == 'act' and dlg.activeTab == 'One')");
        // Context menu items from the callback table.
        run(
            &lua,
            r#"
            dlg:list({id = "ctx", items = {{text = "x"}},
                oncontextmenu = function(d, info)
                    return {{text = "Pick", onclick = function(dd, ii)
                                _G.picked = ii.text end},
                            {separator = true},
                            {text = "Off", enabled = false}}
                end})
            "#,
        );
        let menu =
            dialog_list_clicked(&lua, &state, "ctx", 0, DialogClickKind::ContextMenu).unwrap();
        assert_eq!(menu.items.len(), 3);
        assert!(menu.items[1].separator && !menu.items[2].enabled);
        menu.click(&state, 0);
        run(&lua, "assert(picked == 'x')");
    }

    #[test]
    fn modify_and_clear() {
        let (lua, ctx) = setup();
        run(
            &lua,
            r#"
            local dlg = Dialog({title = "T"})
            dlg:label({id = "lab", text = "old"})
            dlg:input({id = "inp", text = "a"})
            dlg:number({id = "num", value = 1, min = 0, max = 5})
            dlg:check({id = "chk"})
            dlg:item({id = "itm", itemid = 100})
            dlg:combobox({id = "cmb", options = {"a"}})
            dlg:modify({lab = {text = "new"}, inp = {text = "b"},
                        num = {value = 99}, chk = {selected = true},
                        itm = {itemid = 200},
                        cmb = {options = {"x", "y"}, option = "y"}})
            local data = dlg.data
            assert(data.inp == "b" and data.num == 5 and data.chk == true)
            -- Item modify does not update the value (original quirk).
            assert(data.itm == 100, data.itm)
            assert(data.cmb == "y")
            dlg:clear()
            assert(next(dlg.data) == nil)
            dlg:repaint() dlg:layout()
            "#,
        );
        let state = ctx.borrow().dialogs[0].clone();
        assert_eq!(state.borrow().repaint_count, 1);
        assert_eq!(state.borrow().layout_count, 1);
    }

    #[test]
    fn modal_show_yields_to_host() {
        let (lua, ctx) = setup();
        let function = lua
            .load(
                r#"
                local dlg = Dialog({title = "T"})
                dlg:number({id = "n", value = 3})
                dlg:button({id = "go", onclick = function(d) d:close() end})
                dlg:show()
                _G.after = dlg.data.n
                "#,
            )
            .into_function()
            .unwrap();
        let thread = lua.create_thread(function).unwrap();
        let yielded: Value = thread.resume(()).unwrap();
        assert_eq!(thread.status(), mlua::ThreadStatus::Resumable);
        assert!(matches!(yielded, Value::Table(_)));
        let state = ctx.borrow().dialogs[0].clone();
        assert!(state.borrow().showing);
        // Host edits the value, clicks Go, resumes.
        {
            let mut state = state.borrow_mut();
            if let DialogWidgetKind::Number { value, .. } = &mut state.widgets[0].kind {
                *value = 42.0;
            }
        }
        dialog_button_clicked(&lua, &state, "go");
        assert!(!state.borrow().showing);
        thread.resume::<()>(()).unwrap();
        assert_eq!(thread.status(), mlua::ThreadStatus::Finished);
        run(&lua, "assert(after == 42)");
    }

    #[test]
    fn audit_quirks() {
        let (lua, ctx) = setup();
        run(
            &lua,
            r##"
            local dlg = Dialog({title = "T"})
            -- Auto ids count registered widgets only: the
            -- id-less label and separator do not advance it.
            dlg:label({text = "x"})
            dlg:separator()
            dlg:input({text = "a"})
            dlg:label({id = "lab", text = "y"})
            dlg:input({text = "b"})
            assert(dlg.data.input_0 == "a", dlg.data.input_0)
            assert(dlg.data.input_2 == "b", dlg.data.input_2)
            -- Duplicate ids: the first widget wins in data.
            dlg:input({id = "dup", text = "first"})
            dlg:input({id = "dup", text = "second"})
            assert(dlg.data.dup == "first", dlg.data.dup)
            -- Combobox matching is case-insensitive (wxChoice).
            dlg:combobox({id = "cmb", options = {"a", "b"}, option = "B"})
            assert(dlg.data.cmb == "b", dlg.data.cmb)
            -- Colour channels wrap like unsigned char; named
            -- colours cover the wx database, spaces optional.
            dlg:color({id = "col", color = {red = 300, green = -1, blue = 12}})
            assert(dlg.data.col.red == 44 and dlg.data.col.green == 255)
            dlg:label({id = "named", text = "x", fgcolor = "Dark Slate Blue"})
            dlg:label({id = "hex", text = "x", fgcolor = "#f80"})
            assert(not pcall(function()
                dlg:label({id = "bad", text = "x", fgcolor = "#gggggg"})
            end))
            -- Inverted bounds do not panic.
            dlg:number({id = "inv", value = 5, min = 10, max = 0})
            dlg:slider({id = "invs", value = 5, min = 10, max = 0})
            -- image with a wrong type throws.
            assert(not pcall(function() dlg:image({image = "x.png"}) end))
            -- Read-only properties reject assignment.
            assert(not pcall(function() dlg.dockable = true end))
            assert(not pcall(function() dlg.activeTab = "x" end))
            -- show({}) resets wait to modal; bare show keeps it.
            local dlg2 = Dialog({title = "W"})
            dlg2:show({wait = false})
            dlg2:show()
            _G.dlg2 = dlg2
            "##,
        );
        let state = ctx.borrow().dialogs[1].clone();
        assert!(!state.borrow().wait_mode);
        run(&lua, "dlg2:show({})");
        assert!(state.borrow().wait_mode);
        // Named/hex colours landed on the widgets.
        let state = ctx.borrow().dialogs[0].clone();
        let fg = |id: &str| {
            state
                .borrow()
                .widgets
                .iter()
                .find(|w| w.id == id)
                .and_then(|w| w.common.fgcolor)
        };
        assert_eq!(fg("named"), Some((72, 61, 139)));
        assert_eq!(fg("hex"), Some((255, 136, 0)));
        // Tabs: first page active even when it is a button tab;
        // a second group after endtabs has its own active page;
        // insert shifts markers.
        run(
            &lua,
            r##"
            local dlg = Dialog({title = "Tabs"})
            dlg:tab({id = "act", text = "Act", button = true,
                     onclick = function() end})
            dlg:label({id = "inact", text = "x"})
            dlg:tab({id = "two", text = "Two"})
            dlg:endtabs()
            assert(dlg.activeTab == "Act", dlg.activeTab)
            dlg:tab({id = "three", text = "Three"})
            dlg:tab({id = "four", text = "Four"})
            dlg:endtabs()
            assert(dlg.activeTab == "Three", dlg.activeTab)
            _G.tabs = dlg
            "##,
        );
        let state = ctx.borrow().dialogs[2].clone();
        assert_eq!(state.borrow().active_tabs.len(), 2);
        assert_eq!(state.borrow().active_tabs[&0], 0);
        assert_eq!(state.borrow().active_tabs[&1], 2);
        // Grid modify: selection set before items is dropped
        // with them; icon size without items does not stick.
        run(
            &lua,
            r##"
            local dlg = Dialog({title = "G"})
            dlg:grid({id = "grd", show_text = false,
                      items = {{text = "g1"}, {text = "g2"}}})
            dlg:modify({grd = {selection = 2,
                               items = {{text = "h1"}, {text = "h2"}}}})
            assert(dlg.data.grd == 0, dlg.data.grd)
            dlg:modify({grd = {icon_size = 64}})
            _G.grd = dlg
            "##,
        );
        let state = ctx.borrow().dialogs[3].clone();
        let state = state.borrow();
        match &state.widgets[0].kind {
            DialogWidgetKind::Grid {
                items, icon_width, ..
            } => {
                // modify items keeps the text (constructor only
                // clears it for show_text=false).
                assert_eq!(items[0].text, "h1");
                assert_eq!(*icon_width, 32);
            }
            _ => panic!("grid widget"),
        }
    }

    #[test]
    fn headless_show_returns_defaults() {
        let (lua, _ctx) = setup();
        // Not in a thread: wait show returns at once.
        run(
            &lua,
            r#"
            local dlg = Dialog({title = "T"})
            dlg:number({id = "n", value = 3})
            dlg:show()
            assert(dlg.data.n == 3)
            -- wait persists: a later bare show() stays modeless.
            local dlg2 = Dialog({title = "T2"})
            dlg2:show({wait = false})
            dlg2:show()
            "#,
        );
    }
}
