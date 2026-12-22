//! Lua scripting for the RME rewrite: port of `source/lua/`.
//!
//! This covers the engine + sandbox (`lua_engine`), script
//! metadata/discovery (`lua_script`, the scan half of
//! `lua_script_manager`) and the standalone `Position`/`Color`/
//! `json`/`noise`/`algo`/`geo` APIs (noise over a FastNoiseLite
//! port, algo/geo over an mt19937 port) and the editor-bound
//! item/creature/tile/map/selection/app APIs over an explicit
//! [`LuaEditorContext`], plus the `http` table, the `Image`
//! usertype and the `Dialog` builder (modal `show` suspends the
//! script thread for the host to render), plus map overlays,
//! events and context-menu dispatch (`lua_overlay_manager`; the
//! original never wired those to its GUI, the host drives them
//! here). The scripts window and the dialog window live in
//! `rme-app`.

pub mod algo;
pub mod api;
pub mod dialog;
pub mod editor_api;
pub mod engine;
pub mod fast_noise;
pub mod geo;
pub mod http;
pub mod image_api;
pub mod manager;
/// The shared `std::mt19937` port lives in `rme-data` (the animator
/// and `common::uniform_random` draw from it too).
pub use rme_data::mt19937;
pub mod overlay;
pub mod script;
mod table_helpers;

pub use dialog::SharedDialog;
pub use editor_api::{
    register_editor_apis, LuaAlert, LuaAppAction, LuaEditorContext, SharedLuaEditorContext,
};
pub use engine::{run_script_file, LuaEngine};
pub use manager::{LuaOutputCallback, ScriptManager};
pub use script::{discover_scripts, LuaScript};

/// Re-exported for host callback dispatch (context-menu/event
/// arguments) without a direct mlua dependency.
pub use mlua::MultiValue;

/// APIs that need no editor state, in `LuaAPI::registerAll`
/// relative order (`registerPosition`, `registerColor`,
/// `registerJson`, `registerHttp`, `registerNoise`, `registerAlgo`,
/// `registerGeo`). `Image` needs the editor context (allowed
/// directories, item/sprite lookup) and registers with the
/// editor-bound APIs.
pub fn register_standalone_apis(lua: &mlua::Lua) -> mlua::Result<()> {
    api::register_position(lua)?;
    api::register_color(lua)?;
    api::register_json(lua)?;
    http::register_http(lua)?;
    api::register_noise(lua)?;
    algo::register_algo(lua)?;
    geo::register_geo(lua)
}

/// `LuaAPI::registerAll` in the original's exact order
/// (`lua_api.cpp`): Position, Item, Color, Creature, Tile, Map,
/// Selection, App, Dialog, Brush, Image, json, http, noise,
/// algo, geo. Tile/Map/Selection are the handle-table step.
pub fn register_all_apis(lua: &mlua::Lua, ctx: &SharedLuaEditorContext) -> mlua::Result<()> {
    api::register_position(lua)?;
    editor_api::register_items(lua, ctx)?;
    api::register_color(lua)?;
    editor_api::register_creature(lua, ctx)?;
    editor_api::register_handle_tables(lua, ctx)?;
    editor_api::register_app(lua, ctx)?;
    dialog::register_dialog(lua, ctx)?;
    editor_api::register_brush(lua, ctx)?;
    image_api::register_image(lua, ctx)?;
    api::register_json(lua)?;
    http::register_http(lua)?;
    api::register_noise(lua)?;
    algo::register_algo(lua)?;
    geo::register_geo(lua)
}
