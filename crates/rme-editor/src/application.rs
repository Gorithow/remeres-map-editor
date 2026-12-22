//! Application shell, headless: `application.cpp` (`Application` +
//! `MainFrame`), `editor_tabs.cpp` (`MapTabbook`/`EditorTab`),
//! `map_tab.cpp` (`MapTab`), `threads.h`, and the trivial headers
//! `main.h`, `rme_forward_declarations.h`, `mkpch.cpp` and
//! `stb_truetype_impl.cpp`.
//!
//! The wxWidgets objects themselves are egui in `rme-app`; what
//! lives here is every decision those files make that does not
//! need a window: command-line parsing, the startup sequence,
//! crash-save recovery (`.saving.txt`), the save/close query
//! state machines, tab bookkeeping and close/change vetoes, the
//! shared-editor reference counting of map tabs, and the thread
//! wrapper. Quirks of the original are preserved and called out.
//!
//! The GUI keeps its own tab strip (`rme-app`) mirroring this
//! model — stashed inactive editors plus the live-log page last —
//! rather than using `MapTabbook` as its backing store. The
//! crash-recovery prompt is wired into startup.

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use crate::art_provider::EditorSprite;
use crate::common::{APPLICATION_NAME, DRAWING_MODE, SELECTION_MODE, VERSION};

// ---------------------------------------------------------------------
// main.h / rme_forward_declarations.h / mkpch.cpp / stb_truetype_impl.cpp
// ---------------------------------------------------------------------

// The rest of `main.h` is the precompiled-header include list
// (wxWidgets, STL, asio, fmt, nlohmann-json, pugixml, spdlog,
// libarchive under `OTGZ_SUPPORT`) plus the Windows SDK knobs
// `WIN32_LEAN_AND_MEAN`/`_WIN32_WINNT 0x0501`; neither has a
// Rust counterpart — the crates that replace those libraries
// are declared in the workspace manifests, and there is no
// PCH to build. What follows is every macro/typedef in the
// header that carries behaviour.

/// `#define wxANY_ID (wxID_ANY)`; wxID_ANY is -1. (Defined but
/// never used in the original outside `main.h` itself.)
pub const WX_ANY_ID: i32 = -1;

/// `ASSERT` is `assert` under `__DEBUG__` and a no-op otherwise;
/// Rust's `debug_assert!` is the same split.
#[macro_export]
macro_rules! rme_assert {
    ($cond:expr) => {
        debug_assert!($cond)
    };
}

/// `#define _MSG(msg) !bool(msg)`: the idiom for putting a
/// message inside an assert — a string literal is a non-null
/// pointer, so `bool(msg)` is true and `_MSG` is always false,
/// making `ASSERT(_MSG("..."))` fire whenever it is reached
/// in a debug build and vanish in release. Its only use is
/// `Brush::setName` on a nameless brush.
pub const fn msg(_message: &str) -> bool {
    false
}

/// `#define newd new`, unless `DEBUG_MEM` (never defined by
/// the original's build files) reroutes it through the MSVC
/// CRT debug allocator with `__FILE__`/`__LINE__` tracking.
/// Either way it is plain heap allocation; `Box::new` is the
/// Rust spelling.
pub fn newd<T>(value: T) -> Box<T> {
    Box::new(value)
}

/// `FROM_DIP(widget, size)` on wx >= 3.1 scales by the display
/// DPI; egui points are already logical, so this is the identity
/// the pre-3.1 branch had.
pub fn from_dip(size: i32) -> i32 {
    size
}

/// `typedef std::vector<uint32_t> HouseExitList`.
pub type HouseExitList = Vec<u32>;
/// `TileVector`/`ItemVector`/`BrushVector`/`TileSet` held raw
/// pointers; the Rust model keys tiles/items/brushes by id/name,
/// so these are the id-shaped equivalents.
pub type TileVector = Vec<crate::Position>;
pub type ItemVector = Vec<u16>;
pub type BrushVector = Vec<String>;
pub type TileSet = std::collections::BTreeSet<crate::Position>;
/// `typedef std::vector<std::string> StringVector`.
pub type StringVector = Vec<String>;
/// `typedef wxFileName FileName`. `PathBuf` is the equivalent
/// path value; the `wxFileName` member quirks the original
/// relies on (`SetExt`, `GetFullPath`, `SetPath`/`SetName`,
/// the screenshot slash quirk) are ported at their call sites
/// in the modules that use them.
pub type FileName = PathBuf;

/// `mkpch.cpp` only includes `main.h` to build the precompiled
/// header; there is nothing to port beyond this marker.
pub const MKPCH_INCLUDES_MAIN_ONLY: bool = true;
/// `stb_truetype_impl.cpp` defines `STB_TRUETYPE_IMPLEMENTATION`;
/// font rasterisation is egui's here, no stb equivalent is used.
pub const STB_TRUETYPE_IMPLEMENTATION: bool = true;

// ---------------------------------------------------------------------
// threads.h
// ---------------------------------------------------------------------

/// `wxThreadKind` as used by `JoinableThread`/`DetachedThread`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThreadKind {
    Joinable,
    Detached,
}

/// `Thread::Execute()` is `Create(); Run();` — create the OS
/// thread, then start it. A joinable thread hands back its
/// handle (wx would `Wait()` on it); a detached one does not.
pub fn execute_thread<F>(kind: ThreadKind, work: F) -> Option<std::thread::JoinHandle<()>>
where
    F: FnOnce() + Send + 'static,
{
    let handle = std::thread::spawn(work);
    match kind {
        ThreadKind::Joinable => Some(handle),
        ThreadKind::Detached => None,
    }
}

// ---------------------------------------------------------------------
// application.cpp: Application
// ---------------------------------------------------------------------

/// `MainFrame` is created at 700x500 with a 4-field status bar
/// reading `Welcome to <name> <version>`.
pub const MAIN_FRAME_SIZE: (i32, i32) = (700, 500);
pub const STATUS_BAR_FIELDS: usize = 4;
pub fn welcome_status_text() -> String {
    format!("Welcome to {APPLICATION_NAME} {VERSION}")
}

/// The five `spdlog::info` lines `OnInit` starts with, verbatim
/// (including the "sucessfull" typo and the last line's trailing
/// newline, which spdlog turns into a blank line).
pub const STARTUP_LOG_LINES: [&str; 5] = [
    "This is free software: you are free to change and redistribute it",
    "There is NO WARRANTY, to the extent permitted by law",
    "Review COPYING in RME distribution for details",
    "Visit our website for updates, support, and resources: https://docs.opentibiabr.com/",
    "Application started sucessfull!\n",
];

/// `GUI::SetTitle` as `OnUpdateMenus`/`UpdateTitle` drives it:
/// the current tab's title plus the application name, or the
/// name alone when no tab is open (`SetTitle("")` at startup).
/// The BETA/SNAPSHOT/build-number suffixes are compile-time
/// defines the original build does not set.
pub fn main_frame_title(tab_title: Option<&str>) -> String {
    match tab_title {
        Some(title) if !title.is_empty() => format!("{title} - {APPLICATION_NAME}"),
        _ => APPLICATION_NAME.to_owned(),
    }
}

/// `Application::ParseCommandLineMap`: exactly one argument
/// (`argc == 2`) is the map to open; zero or several is none.
/// `argv` includes the program name, as in C. (The Rust binary
/// additionally accepts `--client`/`--items`/`--materials` flags
/// for development; that extension lives in `rme-app::main`.)
pub fn parse_command_line_map(argv: &[String]) -> Option<&str> {
    if argv.len() == 2 {
        Some(&argv[1])
    } else {
        None
    }
}

/// The welcome dialog shows only when `WELCOME_DIALOG == 1` and
/// no map was given on the command line; otherwise the main
/// frame shows directly.
pub fn show_welcome_dialog(welcome_setting: i32, file_to_open: &str) -> bool {
    welcome_setting == 1 && file_to_open.is_empty()
}

/// What the first event-loop entry (`OnEventLoopEnter`) does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EventLoopAction {
    /// Not the first entry (`m_startup` already cleared), or the
    /// welcome dialog is up / a new map could not be created.
    Nothing,
    /// A command-line map was given: load it.
    LoadMap(String),
    /// No map and no welcome dialog: create a new empty map and
    /// clear its changed flag ("You generally don't want to save
    /// this map...").
    NewMapClearChanges,
}

/// `Application` state across `OnInit`/`OnEventLoopEnter`.
#[derive(Debug, Default)]
pub struct Application {
    /// `m_startup`: set at the end of a successful `OnInit`,
    /// cleared by the first event-loop entry. Crash recovery
    /// returning early from `OnInit` never sets it, so the
    /// recovered map is not followed by a new-map creation.
    pub startup: bool,
    /// `m_file_to_open`.
    pub file_to_open: String,
}

impl Application {
    /// End of `OnInit` (no crash recovery taken).
    pub fn finish_init(&mut self) {
        self.startup = true;
    }

    /// `OnEventLoopEnter`. `new_map_created` is the result of
    /// `g_gui.NewMap()` when that branch is reached; it is not
    /// consulted otherwise.
    pub fn on_event_loop_enter(
        &mut self,
        welcome_dialog_shown: bool,
        new_map_created: bool,
    ) -> EventLoopAction {
        if !self.startup {
            return EventLoopAction::Nothing;
        }
        self.startup = false;
        if !self.file_to_open.is_empty() {
            EventLoopAction::LoadMap(self.file_to_open.clone())
        } else if !welcome_dialog_shown && new_map_created {
            EventLoopAction::NewMapClearChanges
        } else {
            EventLoopAction::Nothing
        }
    }

    /// `MacOpenFiles`: only the first file is opened.
    pub fn mac_open_files(file_names: &[String]) -> Option<&str> {
        file_names.first().map(String::as_str)
    }

    /// `OnExit` returns 1 (not 0), after shutting Lua and the
    /// process-com services down.
    pub fn on_exit_code() -> i32 {
        1
    }

    /// `Unload()` order: close editors, hotkeys, perspective,
    /// recent files, client assets, settings; root becomes null.
    pub fn unload_steps() -> [&'static str; 6] {
        [
            "CloseAllEditors",
            "SaveHotkeys",
            "SavePerspective",
            "SaveRecentFiles",
            "ClientAssets::save",
            "Settings::save",
        ]
    }

    /// `ShutdownServices()`/`OnExit()` order.
    pub fn shutdown_steps() -> [&'static str; 3] {
        [
            "LuaScripts::shutdown",
            "delete process server",
            "delete single-instance checker",
        ]
    }
}

// ---------------------------------------------------------------------
// Crash-save recovery (.saving.txt)
// ---------------------------------------------------------------------

/// The four backup paths `Editor::saveMap` writes to
/// `.saving.txt` before saving and deletes afterwards; finding
/// the file at startup means the editor crashed while saving.
/// Note the zones backup is renamed during save but is *not* in
/// this file, so recovery never restores it — original quirk.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CrashRecovery {
    pub backup_otbm: String,
    pub backup_house: String,
    pub backup_spawn: String,
    pub backup_spawn_npc: String,
}

impl CrashRecovery {
    /// Four `getline`s; missing lines stay empty. `getline`
    /// strips only the `\n`, so a `\r` from a CRLF marker stays
    /// part of the path (and the rename then misses), as in the
    /// original.
    pub fn parse(text: &str) -> Self {
        let mut lines = text.split('\n');
        Self {
            backup_otbm: lines.next().unwrap_or_default().to_owned(),
            backup_house: lines.next().unwrap_or_default().to_owned(),
            backup_spawn: lines.next().unwrap_or_default().to_owned(),
            backup_spawn_npc: lines.next().unwrap_or_default().to_owned(),
        }
    }

    /// The "Editor Crashed" prompt body, verbatim.
    pub fn prompt_text(&self) -> String {
        format!(
            "IMPORTANT! THE EDITOR CRASHED WHILE SAVING!\n\n\
             Do you want to recover the lost map? (it will be opened immediately):\n\
             {}\n{}\n{}\n{}\n",
            self.backup_otbm, self.backup_house, self.backup_spawn, self.backup_spawn_npc
        )
    }

    /// `(backup, target)` pairs for recovery: each non-empty
    /// backup is renamed over its name minus the last character
    /// (the trailing `~`). The OTBM pair is always first and
    /// always present when a prompt is shown.
    pub fn recover_targets(&self) -> Vec<(String, String)> {
        [
            &self.backup_otbm,
            &self.backup_house,
            &self.backup_spawn,
            &self.backup_spawn_npc,
        ]
        .into_iter()
        .filter(|backup| !backup.is_empty())
        .map(|backup| {
            // `substr(0, size - 1)` cuts a byte, not a char: a
            // backup not ending in the ASCII `~` loses its last
            // byte even mid-UTF-8 (lossy here, raw bytes there).
            let bytes = backup.as_bytes();
            let target = String::from_utf8_lossy(&bytes[..bytes.len() - 1]).into_owned();
            (backup.clone(), target)
        })
        .collect()
    }

    /// Yes at the prompt: remove each target, rename the backup
    /// over it (both unchecked, as in the original), and return
    /// the recovered map path to load.
    pub fn perform_recovery(&self) -> PathBuf {
        let mut map_path = PathBuf::new();
        for (backup, target) in self.recover_targets() {
            let _ = std::fs::remove_file(&target);
            let _ = std::fs::rename(&backup, &target);
            if map_path.as_os_str().is_empty() {
                map_path = PathBuf::from(target);
            }
        }
        map_path
    }
}

/// Startup check: if the marker exists it is read and *always*
/// removed; a prompt is due only when the OTBM backup line is
/// non-empty.
pub fn take_crash_marker(marker: &Path) -> Option<CrashRecovery> {
    // `wxFileName::FileExists` is false for a directory.
    if !marker.is_file() {
        return None;
    }
    // The original reads byte paths through `ifstream`; a
    // non-UTF-8 backup line is not a reason to drop the marker.
    let bytes = std::fs::read(marker).unwrap_or_default();
    let text = String::from_utf8_lossy(&bytes);
    let _ = std::fs::remove_file(marker);
    let recovery = CrashRecovery::parse(&text);
    if recovery.backup_otbm.is_empty() {
        None
    } else {
        Some(recovery)
    }
}

// ---------------------------------------------------------------------
// application.cpp: MainFrame queries
// ---------------------------------------------------------------------

/// A modal answer (`wxID_YES`/`wxID_NO`/`wxID_CANCEL`/`wxID_OK`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DialogAnswer {
    Yes,
    No,
    Cancel,
    Ok,
}

/// `DoQueryClose`: closing while connected to a live server asks
/// "Must Close Server" (OK/Cancel); OK severs the connection
/// and proceeds, Cancel aborts. No editor / not live proceeds
/// silently.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QueryClose {
    Proceed,
    CloseLiveAndProceed,
    Abort,
    AskMustCloseServer,
}

pub fn do_query_close(editor_live: Option<bool>, answer: Option<DialogAnswer>) -> QueryClose {
    match editor_live {
        Some(true) => match answer {
            None => QueryClose::AskMustCloseServer,
            Some(DialogAnswer::Ok) => QueryClose::CloseLiveAndProceed,
            Some(_) => QueryClose::Abort,
        },
        _ => QueryClose::Proceed,
    }
}

/// `DoQuerySaveTileset`: nothing to save proceeds silently; No
/// proceeds without exporting, Cancel aborts, Yes opens the
/// export dialog and the result is `!needSave()` afterwards
/// (so cancelling the export aborts the close).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuerySaveTileset {
    Proceed,
    Abort,
    AskExportTileset,
    OpenExportDialog,
}

pub fn do_query_save_tileset(
    need_save: bool,
    answer: Option<DialogAnswer>,
    still_need_save_after_export: Option<bool>,
) -> QuerySaveTileset {
    if !need_save {
        return QuerySaveTileset::Proceed;
    }
    match answer {
        None => QuerySaveTileset::AskExportTileset,
        Some(DialogAnswer::No) => QuerySaveTileset::Proceed,
        Some(DialogAnswer::Cancel) => QuerySaveTileset::Abort,
        Some(_) => match still_need_save_after_export {
            None => QuerySaveTileset::OpenExportDialog,
            Some(true) => QuerySaveTileset::Abort,
            Some(false) => QuerySaveTileset::Proceed,
        },
    }
}

/// Live state of the current editor for `DoQuerySave`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LiveKind {
    None,
    Client,
    Server,
}

/// Inputs to one `DoQuerySave` step. Answers are supplied as
/// dialogs resolve; the caller re-enters with the next answer
/// filled in (the original recurses after disconnecting, with
/// `checkTileset` back to its default `true` — a quirk the
/// caller reproduces by resetting `tileset_result`).
#[derive(Debug, Clone)]
pub struct QuerySaveInput {
    pub editor_open: bool,
    pub check_tileset: bool,
    /// Result of `DoQuerySaveTileset`, once asked.
    pub tileset_result: Option<bool>,
    pub live: LiveKind,
    pub live_answer: Option<DialogAnswer>,
    pub should_save: bool,
    pub map_name: String,
    pub map_has_file: bool,
    pub save_answer: Option<DialogAnswer>,
    /// Save-As dialog result, once shown.
    pub save_as_chosen: Option<bool>,
    pub doclose: bool,
}

/// The next thing `DoQuerySave` wants.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QuerySave {
    /// Return this to the caller.
    Done(bool),
    AskTileset,
    /// "Disconnect" / "Do you want to disconnect?" (live client).
    AskDisconnect,
    /// "Shutdown" / "Do you want to shut down the server?..."
    AskShutdown,
    /// Close the live server, then re-run `DoQuerySave`.
    CloseLiveAndRetry,
    /// "Save changes" prompt for this map name.
    AskSave(String),
    /// Save to the map's existing file, then finish.
    SaveExisting,
    /// Show the Save-As `*.otbm` dialog.
    SaveAs,
    /// `UnnamedRenderingLock` + close the current editor, then
    /// return true.
    CloseEditor,
}

pub fn do_query_save(input: &QuerySaveInput) -> QuerySave {
    if !input.editor_open {
        return QuerySave::Done(true);
    }
    if input.check_tileset {
        match input.tileset_result {
            None => return QuerySave::AskTileset,
            Some(false) => return QuerySave::Done(false),
            Some(true) => {}
        }
    }
    match input.live {
        LiveKind::Client | LiveKind::Server => {
            return match input.live_answer {
                None => {
                    if input.live == LiveKind::Client {
                        QuerySave::AskDisconnect
                    } else {
                        QuerySave::AskShutdown
                    }
                }
                Some(DialogAnswer::Yes) => QuerySave::CloseLiveAndRetry,
                Some(_) => QuerySave::Done(false),
            };
        }
        LiveKind::None => {}
    }
    if input.should_save {
        match input.save_answer {
            None => return QuerySave::AskSave(input.map_name.clone()),
            Some(DialogAnswer::Yes) => {
                if input.map_has_file {
                    return QuerySave::SaveExisting;
                }
                return match input.save_as_chosen {
                    None => QuerySave::SaveAs,
                    Some(true) => QuerySave::SaveExisting,
                    Some(false) => QuerySave::Done(false),
                };
            }
            Some(DialogAnswer::Cancel) => return QuerySave::Done(false),
            Some(_) => {}
        }
    }
    if input.doclose {
        QuerySave::CloseEditor
    } else {
        QuerySave::Done(true)
    }
}

/// `MainFrame::OnExit` tab loop: prompt once per distinct
/// changed map (several tabs can share one editor), focusing
/// each tab before its prompt. Returns tab indices to prompt,
/// in tab order. `None` map = a tab without a map.
pub fn exit_prompt_tabs(tabs: &[Option<u64>], changed: &[bool]) -> Vec<usize> {
    let mut prompted: Vec<u64> = Vec::new();
    let mut indices = Vec::new();
    for (index, tab) in tabs.iter().enumerate() {
        let Some(map_id) = tab else { continue };
        if !changed.get(index).copied().unwrap_or(false) || prompted.contains(map_id) {
            continue;
        }
        prompted.push(*map_id);
        indices.push(index);
    }
    indices
}

/// `ShowMissingMonsters`/`ShowMissingNpcs`: a text box only
/// when the list is non-empty, title repeated as first line.
pub fn missing_creatures_text(title: &str, names: &[String]) -> Option<String> {
    if names.is_empty() {
        None
    } else {
        Some(format!("{title}:\n{}", names.join("\n")))
    }
}

/// `DoQueryImportCreatures` load plan: configured Lua
/// directories first, then the directories found near the map
/// when they differ (the configured ones may belong to another
/// datapack). Each load happens only while that database still
/// has missing creatures; that check is the caller's, per step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CreatureLoadStep {
    LoadConfiguredMonsters,
    LoadConfiguredNpcs,
    LoadFoundMonsters,
    LoadFoundNpcs,
    /// Still missing afterwards: offer Preferences (page 4).
    AskSearchDirectories,
    ShowMissing,
    RefreshPalettes,
}

pub fn import_creatures_plan(
    monsters_missing: bool,
    npcs_missing: bool,
    found_monsters_differs: bool,
    found_npcs_differs: bool,
) -> Vec<CreatureLoadStep> {
    if !monsters_missing && !npcs_missing {
        return vec![CreatureLoadStep::RefreshPalettes];
    }
    let mut steps = vec![
        CreatureLoadStep::LoadConfiguredMonsters,
        CreatureLoadStep::LoadConfiguredNpcs,
    ];
    if found_monsters_differs {
        steps.push(CreatureLoadStep::LoadFoundMonsters);
    }
    if found_npcs_differs {
        steps.push(CreatureLoadStep::LoadFoundNpcs);
    }
    steps.push(CreatureLoadStep::AskSearchDirectories);
    steps.push(CreatureLoadStep::ShowMissing);
    steps.push(CreatureLoadStep::RefreshPalettes);
    steps
}

/// `PrepareDC`: identity logical origin/axis/scale, text map
/// mode.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PreparedDc {
    pub logical_origin: (i32, i32),
    pub axis_orientation: (i32, i32),
    pub user_scale: (f64, f64),
    pub map_mode_text: bool,
}

pub fn prepare_dc() -> PreparedDc {
    PreparedDc {
        logical_origin: (0, 0),
        axis_orientation: (1, 0),
        user_scale: (1.0, 1.0),
        map_mode_text: true,
    }
}

/// `MainFrame::OnUpdateReceived` payload: `yes:<version>:<url>`
/// (the URL may contain further colons). Anything else, or a
/// missing second colon, is ignored.
pub fn parse_update_notice(data: &str) -> Option<(String, String)> {
    let first = data.find(':')?;
    let second = data[first + 1..]
        .find(':')
        .map(|offset| first + 1 + offset)?;
    if &data[..first] != "yes" {
        return None;
    }
    let version = data[first + 1..second].to_owned();
    let url = if second == data.len() {
        String::new()
    } else {
        data[second + 1..].to_owned()
    };
    Some((version, url))
}

// ---------------------------------------------------------------------
// editor_tabs.cpp / map_tab.cpp
// ---------------------------------------------------------------------

/// What a tab is, for close/change decisions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabKind {
    Map {
        /// Identity of the shared editor (`InternalReference`).
        editor_id: u64,
        map_id: Option<u64>,
        unique_reference: bool,
        live: bool,
        has_changes: bool,
    },
    LiveLog {
        connected: bool,
    },
    Other,
}

/// One `EditorTab`: a window (here an id), a title, and the
/// editor mode last broadcast to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditorTab {
    pub window_id: u64,
    pub title: String,
    pub kind: TabKind,
    pub editor_mode: i32,
}

impl EditorTab {
    pub fn new(window_id: u64, title: impl Into<String>, kind: TabKind) -> Self {
        Self {
            window_id,
            title: title.into(),
            kind,
            editor_mode: DRAWING_MODE,
        }
    }
}

/// `MapTabbook`: the notebook plus the window→tab conversion
/// map. `notebook: false` models the null-notebook guards
/// (`GetTabCount`/`GetTabIndex`/`GetSelection` return 0).
#[derive(Debug, Clone)]
pub struct MapTabbook {
    tabs: Vec<EditorTab>,
    selection: i32,
    notebook: bool,
}

impl Default for MapTabbook {
    fn default() -> Self {
        Self {
            tabs: Vec::new(),
            selection: -1,
            notebook: true,
        }
    }
}

/// Outcome of `OnNotebookPageClose`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PageClose {
    /// Close proceeds; `refresh` = refresh palettes (null map)
    /// and update menus first.
    Allow {
        refresh: bool,
    },
    Veto,
    /// A changed unique map tab: ask `DoQuerySave(false)` and
    /// re-enter with its result.
    AskQuerySave,
}

/// Effects of `OnNotebookPageChanged`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageChanged {
    pub update_minimap: bool,
    /// `None` = no palette refresh; `Some(None)` = refresh with
    /// a null map; `Some(Some(id))` = refresh with that map.
    pub refresh_palettes: Option<Option<u64>>,
    pub update_menus: bool,
    /// Tab indices needing `VisibilityCheck` (old, then new).
    pub visibility_checks: Vec<usize>,
}

/// Where the page formerly at `index` ends up after the page
/// at `from` is moved to final index `to` (drag-reorder).
pub fn moved_tab_index(index: usize, from: usize, to: usize) -> usize {
    if index == from {
        to
    } else if from < index && index <= to {
        index - 1
    } else if to <= index && index < from {
        index + 1
    } else {
        index
    }
}

impl MapTabbook {
    pub fn without_notebook() -> Self {
        Self {
            notebook: false,
            ..Self::default()
        }
    }

    /// `AddTab`: reparent + add page with the tab's title;
    /// `select` focuses the new tab. Without a notebook the
    /// original dereferences null; the model does nothing.
    pub fn add_tab(&mut self, tab: EditorTab, select: bool) {
        if !self.notebook {
            return;
        }
        self.tabs.push(tab);
        if select || self.selection == -1 {
            self.selection = self.tabs.len() as i32 - 1;
        }
    }

    pub fn set_tab_label(&mut self, index: usize, label: impl Into<String>) {
        if self.notebook {
            if let Some(tab) = self.tabs.get_mut(index) {
                tab.title = label.into();
            }
        }
    }

    pub fn set_focused_tab(&mut self, index: i32) {
        if self.notebook && index >= 0 && (index as usize) < self.tabs.len() {
            self.selection = index;
        }
    }

    /// `DeleteTab` deletes the page; the original leaves the
    /// `conv` entry behind (a stale pointer), which the model
    /// does not reproduce. The selection follows its page:
    /// deleting before it shifts the index down, deleting the
    /// selected page selects the next one (clamped to the new
    /// last page), and deleting the final page clears it.
    pub fn delete_tab(&mut self, index: usize) {
        if !self.notebook || index >= self.tabs.len() {
            return;
        }
        self.tabs.remove(index);
        if self.tabs.is_empty() {
            self.selection = -1;
        } else if (index as i32) < self.selection {
            self.selection -= 1;
        } else if self.selection as usize >= self.tabs.len() {
            self.selection = self.tabs.len() as i32 - 1;
        }
    }

    pub fn tab_count(&self) -> usize {
        if self.notebook {
            self.tabs.len()
        } else {
            0
        }
    }

    /// `GetTabIndex` returns 0 without a notebook (not -1).
    pub fn tab_index(&self, window_id: u64) -> i32 {
        if !self.notebook {
            return 0;
        }
        self.tabs
            .iter()
            .position(|tab| tab.window_id == window_id)
            .map(|index| index as i32)
            .unwrap_or(-1)
    }

    /// `GetSelection` likewise returns 0 without a notebook.
    pub fn selection(&self) -> i32 {
        if self.notebook {
            self.selection
        } else {
            0
        }
    }

    pub fn tab(&self, index: usize) -> Option<&EditorTab> {
        self.tabs.get(index)
    }

    /// `GetCurrentTab`: null when empty or nothing selected.
    pub fn current_tab(&self) -> Option<&EditorTab> {
        if self.tab_count() == 0 || self.selection == -1 {
            return None;
        }
        self.tabs.get(self.selection as usize)
    }

    /// `GetCurrentPage`: null when empty. With pages but no
    /// selection the original dereferences the null current
    /// tab; the model returns `None` instead.
    pub fn current_page(&self) -> Option<u64> {
        if self.tab_count() == 0 {
            return None;
        }
        self.current_tab().map(|tab| tab.window_id)
    }

    /// `CycleTab`: wrap-around step. With no pages the original
    /// divides by zero; the model does nothing.
    pub fn cycle_tab(&mut self, forward: bool) {
        if !self.notebook || self.tabs.is_empty() {
            return;
        }
        let count = self.tabs.len() as i32;
        self.selection = if forward {
            (self.selection + 1) % count
        } else {
            (self.selection - 1 + count) % count
        };
    }

    /// `OnSwitchEditorMode`: broadcast to every tab. The loop
    /// is bounded by `GetTabCount`, so without a notebook
    /// nothing is broadcast.
    pub fn on_switch_editor_mode(&mut self, mode: i32) {
        if !self.notebook {
            return;
        }
        for tab in &mut self.tabs {
            tab.editor_mode = mode;
        }
    }

    /// `OnAllowNotebookDND` always allows the drag — but the
    /// handler is never bound in the event table (only page
    /// close/changed are), so dragging a page out to another
    /// notebook is not actually allowed. Reordering inside the
    /// notebook comes from the default `wxAUI_NB_TAB_MOVE`
    /// style instead; see `move_tab`.
    pub fn allow_notebook_dnd(&self) -> bool {
        true
    }

    /// Drag-reorder (`wxAUI_NB_TAB_MOVE`, in the notebook's
    /// default style): move the page at `from` to final index
    /// `to`. The selection follows the page it was on, whether
    /// that is the dragged page or one it crossed. Returns
    /// whether anything moved.
    pub fn move_tab(&mut self, from: usize, to: usize) -> bool {
        if !self.notebook || from >= self.tabs.len() || to >= self.tabs.len() || from == to {
            return false;
        }
        let tab = self.tabs.remove(from);
        self.tabs.insert(to, tab);
        if self.selection >= 0 {
            self.selection = moved_tab_index(self.selection as usize, from, to) as i32;
        }
        true
    }

    /// `OnNotebookPageClose`. `query_save_result` is the
    /// `DoQuerySave(false)` outcome once asked.
    ///
    /// Original quirk: a non-map tab returns before the live-tab
    /// check, so a connected `LiveLogTab` is never actually
    /// vetoed; the model preserves that.
    pub fn on_page_close(&self, index: usize, query_save_result: Option<bool>) -> PageClose {
        let Some(tab) = self.tabs.get(index) else {
            return PageClose::Allow { refresh: false };
        };
        let TabKind::Map {
            map_id,
            unique_reference,
            has_changes,
            ..
        } = tab.kind
        else {
            return PageClose::Allow { refresh: false };
        };
        if unique_reference && map_id.is_some() {
            // Live and non-live editors take the same branch:
            // ask only when there are changes.
            if has_changes {
                return match query_save_result {
                    None => PageClose::AskQuerySave,
                    Some(true) => PageClose::Allow { refresh: true },
                    Some(false) => PageClose::Veto,
                };
            }
            return PageClose::Allow { refresh: true };
        }
        PageClose::Allow { refresh: false }
    }

    /// `OnNotebookPageChanged`: minimap always; palettes refresh
    /// with a null map when the new tab is not a map tab, and
    /// with the new map (plus menus) when the editor reference
    /// changed; both tabs get a visibility check.
    pub fn on_page_changed(&self, old_selection: i32, new_selection: i32) -> PageChanged {
        // wx reports -1 for "no page"; any negative is treated
        // the same rather than cast to a huge index.
        let old_tab = (old_selection >= 0)
            .then(|| self.tabs.get(old_selection as usize))
            .flatten();
        let new_tab = (new_selection >= 0)
            .then(|| self.tabs.get(new_selection as usize))
            .flatten();
        let map_of = |tab: Option<&EditorTab>| match tab.map(|tab| tab.kind) {
            Some(TabKind::Map {
                editor_id, map_id, ..
            }) => Some((editor_id, map_id)),
            _ => None,
        };
        let (refresh_palettes, update_menus) = match (map_of(old_tab), map_of(new_tab)) {
            (_, None) => (Some(None), false),
            (None, Some((_, map_id))) => (Some(map_id), true),
            (Some((old_editor, _)), Some((new_editor, map_id))) => {
                if old_editor == new_editor {
                    (None, false)
                } else {
                    (Some(map_id), true)
                }
            }
        };
        let mut visibility_checks = Vec::new();
        if map_of(old_tab).is_some() {
            visibility_checks.push(old_selection as usize);
        }
        if map_of(new_tab).is_some() {
            visibility_checks.push(new_selection as usize);
        }
        PageChanged {
            update_minimap: true,
            refresh_palettes,
            update_menus,
            visibility_checks,
        }
    }
}

/// What `GUI::secondary_map` points at: nothing, the doodad
/// preview buffer (`doodad_buffer_map`) or the copy buffer's map
/// while pasting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecondaryMap {
    None,
    DoodadBuffer,
    CopyBuffer,
}

/// The side effects of one `GUI::SetSelectionMode` /
/// `SetDrawingMode` that actually switched, for the GUI to apply:
/// broadcast `OnSwitchEditorMode` to every tab (gem sprite plus
/// canvas mode), clear every distinct editor's selection first
/// (drawing only), and the resulting `secondary_map`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModeSwitch {
    pub mode: i32,
    pub clear_selections: bool,
    pub secondary_map: SecondaryMap,
}

/// `GUI::mode` plus `pasting` / `secondary_map` (`gui.cpp`):
/// starts in selection mode, `SwitchMode` (the mode gem,
/// Space) toggles, and each setter is a no-op in its own mode.
/// The current brush is untouched by switching — selection mode
/// keeps it, drawing mode resumes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EditorModeState {
    mode: i32,
    pasting: bool,
    secondary_map: SecondaryMap,
}

impl Default for EditorModeState {
    fn default() -> Self {
        Self {
            mode: SELECTION_MODE,
            pasting: false,
            secondary_map: SecondaryMap::None,
        }
    }
}

impl EditorModeState {
    pub fn new(mode: i32) -> Self {
        Self {
            mode,
            ..Self::default()
        }
    }

    pub fn mode(&self) -> i32 {
        self.mode
    }

    pub fn is_selection_mode(&self) -> bool {
        self.mode == SELECTION_MODE
    }

    pub fn is_drawing_mode(&self) -> bool {
        self.mode == DRAWING_MODE
    }

    pub fn is_pasting(&self) -> bool {
        self.pasting
    }

    pub fn secondary_map(&self) -> SecondaryMap {
        self.secondary_map
    }

    /// The gem sprite every tab shows in this mode
    /// (`MapTab::OnSwitchEditorMode`).
    pub fn gem_sprite(&self) -> EditorSprite {
        MapTabReference::on_switch_editor_mode(self.mode).0
    }

    /// `GUI::SwitchMode`.
    pub fn switch_mode(&mut self, current_brush_is_doodad: bool) -> ModeSwitch {
        if self.is_drawing_mode() {
            self.set_selection_mode(current_brush_is_doodad)
                .expect("drawing switches to selection")
        } else {
            self.set_drawing_mode(current_brush_is_doodad)
                .expect("selection switches to drawing")
        }
    }

    /// `GUI::SetSelectionMode`: a doodad brush drops its preview
    /// buffer; any other secondary map (the copy buffer while
    /// pasting) is left alone. The canvas cancels the draw
    /// gestures (`EnterSelectionMode`).
    pub fn set_selection_mode(&mut self, current_brush_is_doodad: bool) -> Option<ModeSwitch> {
        if self.is_selection_mode() {
            return None;
        }
        if current_brush_is_doodad {
            self.secondary_map = SecondaryMap::None;
        }
        self.mode = SELECTION_MODE;
        Some(ModeSwitch {
            mode: self.mode,
            clear_selections: false,
            secondary_map: self.secondary_map,
        })
    }

    /// `GUI::SetDrawingMode`: every distinct editor's selection
    /// is cleared (one `ACTION_UNSELECT` batch each), the
    /// secondary map becomes the doodad buffer for a doodad
    /// brush and nothing otherwise — except that the canvas
    /// broadcast then ends pasting (`EnterDrawingMode` →
    /// `EndPasting`), which clears it again, doodad or not.
    pub fn set_drawing_mode(&mut self, current_brush_is_doodad: bool) -> Option<ModeSwitch> {
        if self.is_drawing_mode() {
            return None;
        }
        self.secondary_map = if current_brush_is_doodad {
            SecondaryMap::DoodadBuffer
        } else {
            SecondaryMap::None
        };
        self.end_pasting();
        self.mode = DRAWING_MODE;
        Some(ModeSwitch {
            mode: self.mode,
            clear_selections: true,
            secondary_map: self.secondary_map,
        })
    }

    /// `GUI::StartPasting`: only with a current editor.
    pub fn start_pasting(&mut self, has_current_editor: bool) {
        if has_current_editor {
            self.pasting = true;
            self.secondary_map = SecondaryMap::CopyBuffer;
        }
    }

    /// `GUI::EndPasting`: only the paste state clears the
    /// secondary map; ending a paste that never started leaves
    /// a doodad buffer in place.
    pub fn end_pasting(&mut self) {
        if self.pasting {
            self.pasting = false;
            self.secondary_map = SecondaryMap::None;
        }
    }
}

/// `GUI::current_brush` / `GUI::previous_brush` (`gui.cpp`):
/// the brush identity is whatever the GUI uses for one brush
/// object (a materials brush, a raw item brush, a creature
/// brush, a built-in tool brush). `SelectBrushInternal` moves
/// the old current brush into `previous_brush` only when the
/// new brush is a different, non-null brush; selecting the
/// same brush again or selecting nothing leaves
/// `previous_brush` untouched (selecting nothing also leaves
/// the mode alone, which the caller handles).
/// `SelectPreviousBrush` (the B key) reselects
/// `previous_brush` through the same path, so repeated
/// presses toggle between the two brushes.
/// `unloadMapWindow` clears both.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrushSelection<B> {
    current: Option<B>,
    previous: Option<B>,
}

impl<B> Default for BrushSelection<B> {
    fn default() -> Self {
        Self {
            current: None,
            previous: None,
        }
    }
}

impl<B: PartialEq> BrushSelection<B> {
    pub fn current(&self) -> Option<&B> {
        self.current.as_ref()
    }

    pub fn previous(&self) -> Option<&B> {
        self.previous.as_ref()
    }

    /// `SelectBrushInternal(brush)`: returns whether a brush
    /// is now current (the original returns early, without
    /// `SetDrawingMode`, for a null brush).
    pub fn select(&mut self, brush: Option<B>) -> bool {
        if brush.is_some() && self.current != brush {
            self.previous = self.current.take();
        }
        self.current = brush;
        self.current.is_some()
    }

    /// `unloadMapWindow`: both brushes are dropped with the
    /// materials graph they pointed into.
    pub fn clear(&mut self) {
        self.current = None;
        self.previous = None;
    }
}

/// One numerical hotkey (`Hotkey` in `gui.h`): Ctrl+digit in
/// selection mode stores the view centre, in drawing mode the
/// current brush by name (`Brush::getName`); the plain digit
/// jumps to the position or reselects the brush by name through
/// `Brushes::getBrush`. Persisted in `Config::NUMERICAL_HOTKEYS`
/// as ten lines, one per digit.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum NumericHotkey {
    #[default]
    None,
    Position(crate::Position),
    Brush(String),
}

impl NumericHotkey {
    /// `operator<<`: `none:{}`, `pos:{x:y:z}` or
    /// `brush:{name}`; a brush name containing a brace writes
    /// an empty line instead (the original `break`s out of the
    /// switch before printing anything).
    fn to_line(&self) -> String {
        match self {
            Self::None => "none:{}".to_owned(),
            Self::Position(pos) => format!("pos:{{{}:{}:{}}}", pos.x, pos.y, pos.z),
            Self::Brush(name) => {
                if name.contains('{') || name.contains('}') {
                    String::new()
                } else {
                    format!("brush:{{{name}}}")
                }
            }
        }
    }

    /// `operator>>` on one line: the type runs to the first
    /// `:`; `none` and unknown types leave the slot untouched
    /// (a fresh slot stays `None`), `pos`/`brush` skip one
    /// character unconditionally (the `{`) and read the
    /// position (`x:y:z`, stream extraction skips whitespace)
    /// or the name up to the first `}`. A malformed position
    /// leaves the slot `None` here; the original assigns the
    /// half-read `Position` anyway (uninitialised fields when
    /// the first extraction fails), which is not reproduced.
    fn from_line(line: &str) -> Self {
        let Some((kind, rest)) = line.split_once(':') else {
            return Self::None;
        };
        // `is.ignore(1)` after the colon, whatever it is.
        let rest = rest.get(1..).unwrap_or("");
        match kind {
            "pos" => parse_hotkey_position(rest).map_or(Self::None, Self::Position),
            "brush" => {
                let name = rest.split('}').next().unwrap_or("");
                Self::Brush(name.to_owned())
            }
            _ => Self::None,
        }
    }
}

/// `Position` stream extraction: `x:y:z` with whitespace
/// skipped before each token, trailing text ignored.
fn parse_hotkey_position(text: &str) -> Option<crate::Position> {
    let mut rest = text;
    let mut coords = [0i32; 3];
    for (index, coord) in coords.iter_mut().enumerate() {
        rest = rest.trim_start();
        let digits = rest
            .strip_prefix(['-', '+'])
            .unwrap_or(rest)
            .chars()
            .take_while(char::is_ascii_digit)
            .count();
        let len = rest.len() - rest.trim_start_matches(['-', '+']).len() + digits;
        *coord = rest.get(..len)?.parse().ok()?;
        rest = &rest[len..];
        if index < 2 {
            rest = rest.trim_start().strip_prefix(':')?;
        }
    }
    Some(crate::Position::new(coords[0], coords[1], coords[2]))
}

/// `GUI::ListDialog`: an empty list shows nothing; each entry
/// is split at every newline into its own list row (a trailing
/// newline yields a final empty row, as in the original loop).
pub fn list_dialog_lines(items: &[String]) -> Vec<String> {
    items
        .iter()
        .flat_map(|item| item.split('\n').map(str::to_owned).collect::<Vec<_>>())
        .collect()
}

/// `GUI::PopupDialog`: empty text returns `wxID_ANY` without
/// showing a dialog; the `configsave*` parameters are ignored
/// by the original.
pub fn popup_dialog_shows(text: &str) -> bool {
    !text.is_empty()
}

/// `RECENT_EDITED_MAP_POSITION`: the screen-centre `Position`
/// streamed as `x:y:z` by `GUI::SaveCurrentMap`.
pub fn format_position_setting(position: crate::Position) -> String {
    format!("{}:{}:{}", position.x, position.y, position.z)
}

/// The inverse, read back by `GUI::LoadMap` (stream extraction:
/// whitespace skipped, trailing text ignored, a malformed value
/// leaves the view where `FitToMap` put it).
pub fn parse_position_setting(text: &str) -> Option<crate::Position> {
    parse_hotkey_position(text)
}

/// `GUI::hotkeys[10]` plus `LoadHotkeys`/`SaveHotkeys`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct NumericHotkeys {
    slots: [NumericHotkey; 10],
}

impl NumericHotkeys {
    pub fn get(&self, index: usize) -> &NumericHotkey {
        &self.slots[index]
    }

    pub fn set(&mut self, index: usize, hotkey: NumericHotkey) {
        self.slots[index] = hotkey;
    }

    /// `LoadHotkeys`: one line per slot from the setting
    /// string. Lines past the tenth write out of bounds in
    /// the original; here they are ignored, and missing lines
    /// keep the default `none:{}` slots.
    pub fn from_setting(text: &str) -> Self {
        let mut hotkeys = Self::default();
        for (index, line) in text.lines().take(10).enumerate() {
            hotkeys.slots[index] = NumericHotkey::from_line(line);
        }
        hotkeys
    }

    /// `SaveHotkeys`: the ten lines, each newline-terminated,
    /// as stored in `Config::NUMERICAL_HOTKEYS`.
    pub fn to_setting(&self) -> String {
        let mut text = String::new();
        for slot in &self.slots {
            text.push_str(&slot.to_line());
            text.push('\n');
        }
        text
    }
}

/// What the canvas 'z'/'Z' key does (`MapCanvas::OnKeyDown`):
/// selection mode rotates the selected items, a raw brush in
/// drawing mode rotates to its `rotateTo` brush, and every
/// other brush steps the brush variation down. The 'x'/'X'
/// key has no such dispatch — it always steps the variation
/// up, even in selection mode or with a raw brush current
/// (the original's asymmetry, kept). The uppercase cases are
/// the CapsLock key codes: Ctrl+Z / Ctrl+Shift+Z / Ctrl+X are
/// the menubar's Undo/Redo/Cut accelerators and Shift+Z its
/// Zones Palette one, so those never reach the canvas switch,
/// while Shift+X (no menubar binding) does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CanvasZAction {
    RotateSelectedItems,
    RotateCurrentRawBrush,
    ShiftVariation,
}

/// The 'z' dispatch above: `IsSelectionMode` wins over the
/// raw-brush check, so a held raw brush does not rotate while
/// selecting.
pub fn canvas_z_action(selection_mode: bool, current_brush_is_raw: bool) -> CanvasZAction {
    if selection_mode {
        CanvasZAction::RotateSelectedItems
    } else if current_brush_is_raw {
        CanvasZAction::RotateCurrentRawBrush
    } else {
        CanvasZAction::ShiftVariation
    }
}

/// `GUI::SetBrushVariation` behind the z/x variation steps:
/// the new value only lands when it differs from the current
/// one *and* the current brush is a doodad (the only brush
/// whose `getMaxVariation` is nonzero — its alternative
/// count; every other brush reports 0, and `SelectBrushInternal`
/// clamps the variation to that, so leaving a doodad resets
/// it to 0). `max_variation` is the current brush's
/// `getMaxVariation`, `None` with no current brush (the
/// original's ternary then uses 0, and the setter no-ops for
/// want of a doodad).
fn set_brush_variation(current: usize, next: usize, current_is_doodad: bool) -> usize {
    if next != current && current_is_doodad {
        next
    } else {
        current
    }
}

/// The 'z' variation step: one down, wrapping below 0 to
/// `max_variation - 1` (floored at 0, so a one-alternative
/// doodad stays at 0). A variation sitting at `max_variation`
/// — reachable through the `SelectBrushInternal` clamp when
/// switching to a doodad with fewer alternatives — steps to
/// `max_variation - 1` without wrapping.
pub fn brush_variation_after_z(
    current: usize,
    max_variation: Option<usize>,
    current_is_doodad: bool,
) -> usize {
    let next = if current == 0 {
        max_variation.map_or(0, |max| max.saturating_sub(1))
    } else {
        current - 1
    };
    set_brush_variation(current, next, current_is_doodad)
}

/// The 'x' variation step: one up, wrapping to 0 once it
/// reaches `max_variation` (0 with no brush or a non-doodad,
/// so the computed 0 then no-ops in the setter unless a
/// doodad is current).
pub fn brush_variation_after_x(
    current: usize,
    max_variation: Option<usize>,
    current_is_doodad: bool,
) -> usize {
    let next = if current + 1 >= max_variation.unwrap_or(0) {
        0
    } else {
        current + 1
    };
    set_brush_variation(current, next, current_is_doodad)
}

/// `GUI::IncreaseBrushSize` (canvas '[' / '+', Alt+wheel): one
/// step up the radius-like size ladder 0, 1, 2, 4, 6, 8, 11,
/// snapping intermediate sizes (3, 5, 7, 9, 10) up to the next
/// rung. At 11 — and, through the switch's `default`, at any
/// size above it or below 0 — it stays unless `wrap` is set,
/// which wraps to 0; no canvas caller passes `wrap`.
pub fn brush_size_after_increase(current: i32, wrap: bool) -> i32 {
    match current {
        0 => 1,
        1 => 2,
        2 | 3 => 4,
        4 | 5 => 6,
        6 | 7 => 8,
        8..=10 => 11,
        _ if wrap => 0,
        _ => current,
    }
}

/// `GUI::DecreaseBrushSize` (canvas ']' / '-', Alt+wheel): one
/// step down the same ladder, snapping intermediate sizes
/// down. At 0 it stays unless `wrap` wraps to 11; 11 and every
/// other size through the switch's `default` (above 11, below
/// 0) land on 8.
pub fn brush_size_after_decrease(current: i32, wrap: bool) -> i32 {
    match current {
        0 if wrap => 11,
        0 => 0,
        1 => 0,
        2 | 3 => 1,
        4 | 5 => 2,
        6 | 7 => 4,
        8..=10 => 6,
        _ => 8,
    }
}

/// The floor a canvas floor key lands on (`GUI::ChangeFloor`
/// from PageUp / numpad '+' = one up, PageDown / numpad '-' =
/// one down): a target outside `MapMinLayer..=MapMaxLayer`
/// (0..=15) is rejected outright, never clamped, so the
/// current floor is returned unchanged.
pub fn floor_after_change(current: i32, delta: i32) -> i32 {
    let target = current + delta;
    if (0..=15).contains(&target) {
        target
    } else {
        current
    }
}

/// How far one canvas arrow key scrolls, in map tiles
/// (`MapCanvas::OnKeyDown` arrows / numpad arrows): the view
/// start moves `TileSize * tiles * zoom` map pixels, i.e.
/// `tiles * zoom` tiles, where `tiles` is 10 with Ctrl, 1 at
/// exactly 100% (`zoom == 1.0`, the divisor form: 1.0 = 32 px
/// tiles) and 3 otherwise. Zoomed out (`zoom` 2.0) a plain
/// arrow therefore crosses 6 tiles, zoomed in (`zoom` 0.5)
/// only 1.5.
pub fn canvas_arrow_scroll_tiles(ctrl: bool, zoom: f64) -> f64 {
    let tiles = if ctrl {
        10.0
    } else if zoom == 1.0 {
        1.0
    } else {
        3.0
    };
    tiles * zoom
}

/// The zoom a numpad '*' / '/' key lands on, in the
/// original's divisor form (1.0 = 32 px tiles, smaller is
/// closer): '*' subtracts 0.3 (zooming in, clamped at 0.125)
/// and '/' adds 0.3 (zooming out, clamped at 25.0) — each key
/// clamps only its own bound, as in the original. The scroll
/// adjustment that keeps the cursor's tile in place is the
/// caller's; egui has no numpad '*' key, so the GUI reads it
/// from the text event instead.
pub fn zoom_after_numpad_key(zoom: f64, multiply: bool) -> f64 {
    if multiply {
        (zoom - 0.3).max(0.125)
    } else {
        (zoom + 0.3).min(25.0)
    }
}

/// What one canvas mouse-wheel event does
/// (`MapCanvas::OnWheel`): Ctrl changes floor, Alt steps the
/// brush size, plain wheel zooms. Ctrl wins over Alt, as the
/// original's if/else chain checks it first.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CanvasWheelAction {
    /// `GUI::ChangeFloor(floor + delta)`: -1 or +1.
    ChangeFloor(i32),
    /// `GUI::IncreaseBrushSize`.
    IncreaseBrushSize,
    /// `GUI::DecreaseBrushSize`.
    DecreaseBrushSize,
    /// The new zoom, in the original's divisor form
    /// (1.0 = 32 px tiles, smaller is closer), clamped to
    /// 0.125..=25.0. The scroll adjustment that keeps the
    /// cursor's map point in place is the caller's.
    Zoom(f64),
}

/// The `OnWheel` dispatch. `wheel_rotation` is the wx
/// rotation (one notch is 120, positive rolling away/up).
/// The Ctrl and Alt branches accumulate the rotation into a
/// `static double diff` and step when `diff <= 1.0 ||
/// diff >= 1.0` — a condition every value satisfies — then
/// reset it, so every event steps exactly once, by the sign
/// alone: negative rotation goes a floor up / increases the
/// brush, and zero or positive goes a floor down / decreases
/// it. The plain branch moves the zoom divisor by
/// `-rotation * ZOOM_SPEED / 640`, so rolling up zooms in.
pub fn canvas_wheel_action(
    ctrl: bool,
    alt: bool,
    wheel_rotation: f64,
    zoom: f64,
    zoom_speed: f64,
) -> CanvasWheelAction {
    if ctrl {
        CanvasWheelAction::ChangeFloor(if wheel_rotation < 0.0 { -1 } else { 1 })
    } else if alt {
        if wheel_rotation < 0.0 {
            CanvasWheelAction::IncreaseBrushSize
        } else {
            CanvasWheelAction::DecreaseBrushSize
        }
    } else {
        CanvasWheelAction::Zoom(canvas_zoom_clamped(
            zoom - wheel_rotation * zoom_speed / 640.0,
        ))
    }
}

/// What a left click on the canvas starts
/// (`MapCanvas::OnMouseActionClick`): Ctrl+Alt picks the RAW
/// brush of the tile's top item, Alt alone is the camera
/// button, and anything else is the normal selection/drawing
/// click. The Alt branch sits before both modes, so the
/// Alt-painting branches deeper in the original (ground
/// replace, wall shift, door open state) only fire when Alt
/// is pressed mid-drag, during `OnMouseMove`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CanvasLeftClickAction {
    SelectRawBrush,
    Camera,
    Normal,
}

/// The `OnMouseActionClick` modifier dispatch above.
pub fn canvas_left_click_action(ctrl: bool, alt: bool) -> CanvasLeftClickAction {
    if ctrl && alt {
        CanvasLeftClickAction::SelectRawBrush
    } else if alt {
        CanvasLeftClickAction::Camera
    } else {
        CanvasLeftClickAction::Normal
    }
}

/// Whether a camera-button press/release pair counts as a
/// click rather than a drag (`OnMouseCameraRelease`): the
/// release must land strictly within 3 px of the press on
/// both axes, and Ctrl must be up (with Ctrl the press
/// already zoomed to 100% and the release does nothing).
/// A click scrolls by `zoom * (2 * cursor - screensize)`,
/// twice the offset that would centre the cursor — the
/// original's overshoot, kept by the caller.
pub fn camera_release_is_click(
    ctrl: bool,
    press_x: f64,
    press_y: f64,
    release_x: f64,
    release_y: f64,
) -> bool {
    !ctrl
        && press_x > release_x - 3.0
        && press_x < release_x + 3.0
        && press_y > release_y - 3.0
        && press_y < release_y + 3.0
}

/// How one key press reaching the canvas affects
/// `MapCanvas::keyCode`, the flood-fill arm. The event table
/// binds `OnKeyUp` to `EVT_KEY_DOWN` (not `EVT_KEY_UP`), so
/// releasing a key never clears `keyCode`: on a key *down* wx
/// walks the table in order, `OnKeyDown` first, and only a
/// handler that calls `Skip()` lets the walk reach the
/// `OnKeyUp` entry that resets `keyCode` to `WXK_NONE`.
/// `OnKeyDown` skips only in its `default` case, so a handled
/// canvas key (or, on Linux, a dispatched menubar shortcut,
/// which returns before the switch) leaves `keyCode` as it
/// was, while any unhandled key clears it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CanvasKeyDown {
    /// 'd'/'D' without Ctrl: `keyCode = WXK_CONTROL_D`.
    /// With Ctrl held the key code is `WXK_CONTROL_D` itself,
    /// not 'D', so Ctrl-first-then-D lands in `default` and
    /// never arms the fill — 'd' must go down first.
    FillKey,
    /// A key `OnKeyDown` handles (floor/zoom/size/arrows,
    /// Space, Tab, Delete, z/x, q, digits, b) or a menubar
    /// shortcut dispatched before the switch: no `Skip()`,
    /// `keyCode` unchanged.
    Handled,
    /// The `default` case: `Skip()` reaches the mis-bound
    /// `OnKeyUp`, clearing `keyCode`.
    Unhandled,
}

/// `MapCanvas::keyCode`: `WXK_NONE` or `WXK_CONTROL_D`.
/// Read by the click handler as `keyCode == WXK_CONTROL_D &&
/// event.ControlDown() && brush->isGround()` for the flood
/// fill, so once 'd' has been pressed the fill stays armed
/// across its release — and across handled keys — until an
/// unhandled key goes down.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CanvasKeyState {
    fill_armed: bool,
}

impl CanvasKeyState {
    pub fn new() -> Self {
        Self::default()
    }

    /// One key down on the canvas, classified by the caller
    /// (see [`CanvasKeyDown`]).
    pub fn on_key_down(&mut self, key: CanvasKeyDown) {
        match key {
            CanvasKeyDown::FillKey => self.fill_armed = true,
            CanvasKeyDown::Handled => {}
            CanvasKeyDown::Unhandled => self.fill_armed = false,
        }
    }

    /// A key release: `OnKeyUp` is bound to `EVT_KEY_DOWN`,
    /// so this never runs in the original and `keyCode`
    /// survives releasing 'd'.
    pub fn on_key_up(&mut self) {}

    /// `keyCode == WXK_CONTROL_D`.
    pub fn fill_armed(&self) -> bool {
        self.fill_armed
    }
}

/// Who holds keyboard focus in the main window, as far as
/// where a key press goes. `MapCanvas::OnKeyDown` is an
/// `EVT_KEY_DOWN` handler on the GL canvas, so the canvas key
/// switch (Space mode, Delete, Tab, B/z/x/q, digits, arrows,
/// PageUp/PageDown, brush size, numpad zoom, the 'd' fill arm)
/// only runs while the canvas — or a control that forwards
/// its keys to the canvas — has focus:
///
/// - `BrushButton::OnKey` and `BrushIconBox::OnKey` forward
///   every key down to the canvas handler
///   (`GUI::AddPendingCanvasEvent`), and `DCButton::OnClick`
///   / `BrushIconBox::OnLeftDown` take focus on click, so
///   picking a tool brush or an icon-grid brush keeps the
///   canvas keys live.
/// - `MapScrollBar::OnFocus` hands focus straight back to
///   the canvas (its `OnKey` forwards too).
/// - `BrushListBox::OnKey`, `MonsterListBox::OnKeyDown`
///   (after its Space/Delete tick handling, via `Skip()`),
///   `PaletteWindow::OnKey` and `MinimapWindow::OnKey`
///   forward to the *MapTab* handler instead — a `MapWindow`
///   panel with no key handler, so the event propagates up
///   to the frame and only a menubar accelerator can still
///   fire; the canvas switch and the 'd' arm never see it.
/// - Any other control (wxButton, choice, checkbox, slider,
///   spin, the notebook, a plain `DCButton` such as the
///   brush-size/shape buttons or the mode gem) keeps its
///   keys; only the frame accelerator table still applies.
/// - A text control in the main window keeps plain and
///   Shift-only typing, the named editing/navigation keys
///   and the text-editing chords (Ctrl+A/C/V/X/Y/Z); the
///   frame accelerators that cannot be typing — other
///   Ctrl/Alt combinations and the function keys — still
///   fire while one has focus
///   (`text_control_accelerator_shortcut`). A text control
///   in a modal dialog or a floating pane is in a separate
///   top-level window without the main frame's accelerator
///   table (the modal dialog also disables its parent), so
///   no menubar binding fires from there at all: Ctrl+S in
///   the Map Properties description edits text, it does
///   not save (`text_focus_owner`).
///
/// The canvas takes focus back on every action, camera and
/// properties press (`SetFocus()` in `OnMouseActionClick`,
/// `OnMouseCameraClick`, `OnMouseCameraRelease` and
/// `OnMousePropertiesClick`); wheel and motion do not.
///
/// Presses that never move the main window's focus in wx:
/// the menu bar and its menus (a menu grab, focus back to
/// the control that had it when the menu closes), toolbar
/// tools and background, the status bar, and any modal
/// dialog (a separate top-level window; closing it returns
/// focus to the control that had it before). Canvas keys
/// therefore survive a trip through the menus, a toolbar
/// tool or a modal dialog without clicking the canvas
/// again.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum KeyFocusOwner {
    #[default]
    Canvas,
    /// A `BrushButton` tool brush (eraser, zone and door
    /// tools): forwards to the canvas.
    BrushButton,
    /// The icon-grid brush list: forwards to the canvas.
    BrushIconBox,
    /// A map scrollbar: focus bounces to the canvas.
    MapScrollBar,
    /// A listbox-style brush list: forwards to the MapTab.
    BrushListBox,
    /// The monster/ticked list: ticks, then forwards to the
    /// MapTab through the palette window.
    MonsterListBox,
    /// The palette window panel itself: forwards to the
    /// MapTab.
    PaletteWindow,
    /// The minimap panel: forwards to the MapTab.
    Minimap,
    /// Any other main-window control.
    OtherControl,
    /// A `BrushListBox` in a floating palette: forwards
    /// to the MapTab, no frame accelerator.
    FloatingBrushListBox,
    /// A `MonsterListBox` in a floating palette: ticks,
    /// then forwards to the MapTab, no frame accelerator.
    FloatingMonsterListBox,
    /// A floating palette panel itself: forwards to the
    /// MapTab, no frame accelerator.
    FloatingPaletteWindow,
    /// The minimap in its floating pane: forwards to the
    /// MapTab, no frame accelerator.
    FloatingMinimap,
    /// Any other control in a floating pane (the search
    /// results list and buttons included): keeps its
    /// keys, no frame accelerator.
    FloatingOtherControl,
    /// A text entry in the main window.
    TextControl,
    /// A text entry in a floating pane: a separate
    /// top-level frame, no frame accelerator.
    FloatingTextControl,
    /// A text entry in a modal dialog (or a menu popup,
    /// or a side panel standing in for a modal dialog):
    /// a separate top-level window, no frame accelerator,
    /// and closing it returns focus to the main-window
    /// control that had it before.
    ModalTextControl,
}

impl KeyFocusOwner {
    /// Whether a key press reaches `MapCanvas::OnKeyDown`
    /// (directly or forwarded), so the canvas switch, the
    /// 'd' fill arm and `DispatchMenuShortcut` all apply.
    pub fn canvas_keys_reach(self) -> bool {
        matches!(
            self,
            KeyFocusOwner::Canvas
                | KeyFocusOwner::BrushButton
                | KeyFocusOwner::BrushIconBox
                | KeyFocusOwner::MapScrollBar
        )
    }

    /// Whether a key press that misses the canvas can still
    /// fire a menubar accelerator from the frame table
    /// as written, plain bindings included (a text control
    /// keeps those and only lets the non-typing chords
    /// through, `text_control_accelerator_shortcut`;
    /// canvas-reaching owners go through
    /// `DispatchMenuShortcut` instead,
    /// which is the Linux stand-in for the accelerator table
    /// wxGTK does not propagate GL-canvas keys to).
    pub fn frame_accelerator_applies(self) -> bool {
        matches!(
            self,
            KeyFocusOwner::BrushListBox
                | KeyFocusOwner::MonsterListBox
                | KeyFocusOwner::PaletteWindow
                | KeyFocusOwner::Minimap
                | KeyFocusOwner::OtherControl
        )
    }

    /// Whether the owner sits in a floating AUI pane, a
    /// separate top-level frame from the main window.
    pub fn in_floating_pane(self) -> bool {
        matches!(
            self,
            KeyFocusOwner::FloatingBrushListBox
                | KeyFocusOwner::FloatingMonsterListBox
                | KeyFocusOwner::FloatingPaletteWindow
                | KeyFocusOwner::FloatingMinimap
                | KeyFocusOwner::FloatingOtherControl
                | KeyFocusOwner::FloatingTextControl
        )
    }

    /// Whether the non-typing frame accelerators fire
    /// while this owner holds focus through a text entry
    /// (`text_control_accelerator_shortcut`): only a text
    /// control in the main window itself. A modal dialog's
    /// or floating pane's text entry sits in a separate
    /// top-level window without the main frame's table.
    pub fn text_accelerator_applies(self) -> bool {
        matches!(self, KeyFocusOwner::TextControl)
    }

    /// An action/camera/properties press on the canvas:
    /// `SetFocus()` makes the canvas the owner whatever had
    /// focus before.
    pub fn after_canvas_press(self) -> Self {
        KeyFocusOwner::Canvas
    }

    /// `MapScrollBar::OnFocus`: the bar never keeps focus.
    pub fn after_scrollbar_focus(self) -> Self {
        KeyFocusOwner::Canvas
    }

    /// A press on the menu bar, a toolbar tool or the
    /// status bar: none of them takes keyboard focus in
    /// wx, so the owner is unchanged. (The toolbar's
    /// position text fields are real controls and do take
    /// it; the GUI keeps those out through its text-input
    /// suppression while they are being edited.)
    pub fn after_chrome_press(self) -> Self {
        self
    }

    /// A press inside a menu popup or a modal dialog:
    /// menu/dialog input, not a main-window focus change.
    /// When the menu or dialog closes, focus is back with
    /// the control that had it before, so the owner is
    /// unchanged throughout. This also covers a modal
    /// dialog or menu popup geometrically over a floating
    /// pane: the topmost window at the press decides, so
    /// the pane underneath never takes the press.
    pub fn after_menu_or_modal_press(self) -> Self {
        self
    }
}

/// The owner a press inside a floating AUI pane lands on:
/// the pane's background owner (`FloatingPaletteWindow`,
/// `FloatingMinimap`, `FloatingOtherControl`), refined by
/// the control handlers while rendering — except a press
/// on the pane's title bar, which only activates the
/// floating frame itself: no child control takes focus,
/// so neither the palette's MapTab forwarding nor the
/// minimap's applies and the owner is the generic
/// floating control. (Routing is the same either way —
/// no canvas keys, no frame accelerator — but the owner
/// must not claim a forwarding child has focus.)
pub fn floating_pane_press_owner(pane_owner: KeyFocusOwner, title_bar: bool) -> KeyFocusOwner {
    if title_bar {
        KeyFocusOwner::FloatingOtherControl
    } else {
        pane_owner
    }
}

/// The owner a focused text entry lands on, from where the
/// GUI found it at the last layout: a side panel standing
/// in for a modal dialog (Browse Field, Find/Replace,
/// Bitmap to Map) is modal wherever it is drawn; a field
/// in the main window's own layer is the main frame's text
/// control; a field in a recorded floating pane's layer
/// is that pane's; anything else above the main window —
/// a dialog window, a menu popup — is modal input. Only
/// the main-window owner lets the non-typing frame
/// accelerators through (`text_accelerator_applies`).
pub fn text_focus_owner(
    in_main_window_layer: bool,
    in_floating_pane_layer: bool,
    in_modal_standin_panel: bool,
) -> KeyFocusOwner {
    if in_modal_standin_panel {
        KeyFocusOwner::ModalTextControl
    } else if in_main_window_layer {
        KeyFocusOwner::TextControl
    } else if in_floating_pane_layer {
        KeyFocusOwner::FloatingTextControl
    } else {
        KeyFocusOwner::ModalTextControl
    }
}

/// One menubar action a key press fires through the frame
/// accelerator table when focus is *not* on the canvas (or a
/// canvas-forwarding control): the `menubar.xml` bindings
/// exactly as written, plain and Shift-only letters
/// included — plain D selects the doodad palette and plain
/// G toggles ghost items from a palette list or a toolbar
/// button, where from the canvas D arms the flood fill and
/// G is unhandled, because `DispatchMenuShortcut`'s
/// fallback only forwards Ctrl/Alt/function keys. Matching
/// is exact on the accelerator flags, enabled items only,
/// first match in menu order (`bindings` in that order);
/// the hardcoded canvas table does not apply here, so a
/// remapped binding is what fires. Binding `Plus`/`Minus`
/// compare as the `+`/`-` key codes, as in
/// [`dispatch_menu_shortcut`].
pub fn frame_accelerator_shortcut(
    key: rme_data::HotkeyKey,
    ctrl: bool,
    alt: bool,
    shift: bool,
    bindings: &[(rme_data::Hotkey, String)],
    enabled: impl Fn(&str) -> bool,
) -> Option<&str> {
    accelerator_shortcut(key, ctrl, alt, shift, bindings, enabled, |_| true)
}

/// One menubar action a key press fires through the frame
/// accelerator table while a text control has focus. The
/// control keeps everything that is typing or text editing:
/// plain and Shift-only characters (plain D types a `d` in
/// the monster search instead of selecting the doodad
/// palette, Shift+G a `G` instead of toggling the grid),
/// the named keys (Delete, Backspace, arrows, Home/End,
/// PageUp/PageDown, Tab, Enter, Escape, Space — with Ctrl
/// too, word-wise deletion and caret jumps included) and
/// the text-editing chords Ctrl+A/C/V/X/Y/Z (select all,
/// copy, paste, cut, redo, undo; Ctrl+Shift+Z and
/// Ctrl+Shift+V stay with the control as well). What is
/// left cannot be typing, so it still reaches the frame
/// table exactly as in [`frame_accelerator_shortcut`]:
/// other Ctrl/Alt combinations (Ctrl+S saves from inside a
/// search box, Ctrl+Alt+S, Ctrl++ zooms) and the function
/// keys (F5 reloads, F11 fullscreens). An Alt chord is
/// never a text-editing chord, so Ctrl+Alt+C fires its
/// binding where Ctrl+C copies. Matching is exact on the
/// flags, enabled items only, first match in menu order; a
/// binding the control keeps does not block a later
/// eligible binding on the same chord.
pub fn text_control_accelerator_shortcut(
    key: rme_data::HotkeyKey,
    ctrl: bool,
    alt: bool,
    shift: bool,
    bindings: &[(rme_data::Hotkey, String)],
    enabled: impl Fn(&str) -> bool,
) -> Option<&str> {
    use rme_data::HotkeyKey;
    accelerator_shortcut(
        key,
        ctrl,
        alt,
        shift,
        bindings,
        enabled,
        |hotkey| match hotkey.key {
            HotkeyKey::Function(_) => true,
            HotkeyKey::Named(_) => false,
            HotkeyKey::Char(ch) => {
                (hotkey.ctrl || hotkey.alt)
                    && !(hotkey.ctrl
                        && !hotkey.alt
                        && matches!(ch.to_ascii_uppercase(), 'A' | 'C' | 'V' | 'X' | 'Y' | 'Z'))
            }
            HotkeyKey::Plus | HotkeyKey::Minus => hotkey.ctrl || hotkey.alt,
        },
    )
}

/// [`text_control_accelerator_shortcut`] gated on where
/// the focused text entry sits (`text_focus_owner`): a
/// modal dialog's or floating pane's field fires no
/// menubar binding at all, however non-typing the chord.
pub fn text_focus_accelerator_shortcut(
    owner: KeyFocusOwner,
    key: rme_data::HotkeyKey,
    ctrl: bool,
    alt: bool,
    shift: bool,
    bindings: &[(rme_data::Hotkey, String)],
    enabled: impl Fn(&str) -> bool,
) -> Option<&str> {
    if owner.text_accelerator_applies() {
        text_control_accelerator_shortcut(key, ctrl, alt, shift, bindings, enabled)
    } else {
        None
    }
}

/// The shared frame-table match behind
/// [`frame_accelerator_shortcut`] and
/// [`text_control_accelerator_shortcut`]: exact flags,
/// enabled items only, first eligible match in menu order.
fn accelerator_shortcut(
    key: rme_data::HotkeyKey,
    ctrl: bool,
    alt: bool,
    shift: bool,
    bindings: &[(rme_data::Hotkey, String)],
    enabled: impl Fn(&str) -> bool,
    eligible: impl Fn(&rme_data::Hotkey) -> bool,
) -> Option<&str> {
    use rme_data::HotkeyKey;
    let normalize = |key: HotkeyKey| match key {
        HotkeyKey::Plus => HotkeyKey::Char('+'),
        HotkeyKey::Minus => HotkeyKey::Char('-'),
        HotkeyKey::Char(ch) => HotkeyKey::Char(ch.to_ascii_uppercase()),
        other => other,
    };
    // Only the binding side normalizes `Plus`/`Minus`: an
    // event `Plus` is WXK_NUMPAD_ADD, not the '+' key code.
    let key = match key {
        HotkeyKey::Char(ch) => HotkeyKey::Char(ch.to_ascii_uppercase()),
        other => other,
    };
    bindings
        .iter()
        .find(|(hotkey, action)| {
            hotkey.ctrl == ctrl
                && hotkey.alt == alt
                && hotkey.shift == shift
                && normalize(hotkey.key) == key
                && eligible(hotkey)
                && enabled(action)
        })
        .map(|(_, action)| action.as_str())
}

/// One menubar action a canvas key press dispatches to, from
/// `MapCanvas::DispatchMenuShortcut` (the Linux path in
/// `OnKeyDown`, run before the canvas key switch because wxGTK
/// does not propagate GL-canvas keys to the frame accelerator
/// table).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MenuShortcutDispatch<'a> {
    pub action: &'a str,
    /// True for the hardcoded table: those fire whatever
    /// `menubar.xml` binds the key to, even when the menu item
    /// is disabled (or absent — the command event is sent to
    /// the frame handler by id regardless, and a checkable
    /// item's check flips first). False for the
    /// `FindMenuItemByHotkey` fallback over the menubar.xml
    /// bindings, which only forwards Ctrl/Alt/function keys
    /// and only to enabled items.
    pub hardcoded: bool,
}

/// `MapCanvas::DispatchMenuShortcut`: resolve one key press to
/// the menubar action it dispatches, or `None` when the key
/// falls through to the canvas switch.
///
/// The hardcoded branches key on Ctrl/Shift only — Alt is
/// ignored there, so Alt+A is AUTOMAGIC and Ctrl+Alt+Z is
/// UNDO, exactly as in the original. A Ctrl+Shift combination
/// outside the table does not retry the Ctrl branch; it goes
/// to the fallback with both flags. The fallback
/// (`FindMenuItemByHotkey`) runs only for Ctrl, Alt or
/// F1..=F24, matches the accelerator flags and key code
/// exactly, skips disabled items (a later enabled item bound
/// to the same hotkey still fires), and takes the first match
/// in menu order — `bindings` in that order. Plain and
/// Shift-only custom bindings therefore never dispatch from
/// the canvas (plain G/D stay canvas keys whatever
/// menubar.xml says), while the hardcoded plain/Shift letters
/// always do.
///
/// `key` is the wx key code in [`rme_data::HotkeyKey`] terms:
/// letters upper-case (a lower-case `Char` is folded, as the
/// original folds `a`..=`z`), `Char('=')`/`Char('+')` for the
/// equals key without/with Shift, `Char('-')` for minus.
/// Binding `Plus`/`Minus` compare as the `+`/`-` key codes
/// their accelerator entries carry, so `Ctrl++` in
/// menubar.xml does not match Ctrl+Shift+= (flags differ) —
/// Ctrl+= zooms through the hardcoded `=` entry instead.
pub fn dispatch_menu_shortcut<'a>(
    key: rme_data::HotkeyKey,
    ctrl: bool,
    alt: bool,
    shift: bool,
    bindings: &'a [(rme_data::Hotkey, String)],
    enabled: impl Fn(&str) -> bool,
) -> Option<MenuShortcutDispatch<'a>> {
    use rme_data::HotkeyKey;
    let key = match key {
        HotkeyKey::Char(ch) => HotkeyKey::Char(ch.to_ascii_uppercase()),
        other => other,
    };
    let hardcoded = |action: &'static str| {
        Some(MenuShortcutDispatch {
            action,
            hardcoded: true,
        })
    };
    if let HotkeyKey::Char(ch) = key {
        let action = if ctrl && shift {
            match ch {
                'Z' => Some("REDO"),
                'F' => Some("REPLACE_ITEMS"),
                _ => None,
            }
        } else if ctrl {
            match ch {
                'Z' => Some("UNDO"),
                'F' => Some("FIND_ITEM"),
                'B' => Some("BORDERIZE_SELECTION"),
                'G' => Some("GOTO_POSITION"),
                'X' => Some("CUT"),
                'C' => Some("COPY"),
                'V' => Some("PASTE"),
                '=' => Some("ZOOM_IN"),
                '-' => Some("ZOOM_OUT"),
                '0' => Some("ZOOM_NORMAL"),
                'W' => Some("SHOW_ALL_FLOORS"),
                'L' => Some("GHOST_HIGHER_FLOORS"),
                'E' => Some("SHOW_ONLY_COLORS"),
                'M' => Some("SHOW_ONLY_MODIFIED"),
                'H' => Some("SHOW_HOUSES"),
                _ => None,
            }
        } else if shift {
            match ch {
                'I' => Some("SHOW_INGAME_BOX"),
                'L' => Some("SHOW_LIGHTS"),
                'K' => Some("SHOW_LIGHT_STRENGTH"),
                'G' => Some("SHOW_GRID"),
                'E' => Some("SHOW_AS_MINIMAP"),
                'N' => Some("SHOW_NPCS"),
                'Z' => Some("SELECT_ZONES"),
                _ => None,
            }
        } else {
            match ch {
                'A' => Some("AUTOMAGIC"),
                'P' => Some("GOTO_PREVIOUS_POSITION"),
                'J' => Some("JUMP_TO_BRUSH"),
                'V' => Some("HIGHLIGHT_ITEMS"),
                'F' => Some("SHOW_MONSTERS"),
                'S' => Some("SHOW_SPAWNS_MONSTER"),
                'U' => Some("SHOW_SPAWNS_NPC"),
                'E' => Some("SHOW_SPECIAL"),
                'O' => Some("SHOW_PATHING"),
                'Y' => Some("SHOW_TOOLTIPS"),
                'L' => Some("SHOW_PREVIEW"),
                'K' => Some("SHOW_WALL_HOOKS"),
                'M' => Some("WIN_MINIMAP"),
                'T' => Some("SELECT_TERRAIN"),
                'I' => Some("SELECT_ITEM"),
                'H' => Some("SELECT_HOUSE"),
                'C' => Some("SELECT_MONSTER"),
                'N' => Some("SELECT_NPC"),
                'W' => Some("SELECT_WAYPOINT"),
                'R' => Some("SELECT_RAW"),
                _ => None,
            }
        };
        if let Some(action) = action {
            return hardcoded(action);
        }
    }
    // `FindMenuItemByHotkey` fallback: Ctrl/Alt/function keys
    // only, exact flags, enabled items only, menu order.
    if !(ctrl || alt || matches!(key, HotkeyKey::Function(1..=24))) {
        return None;
    }
    // Only the binding side normalizes: an event `Plus` is
    // WXK_NUMPAD_ADD, a different key code from '+'.
    let normalize = |key: HotkeyKey| match key {
        HotkeyKey::Plus => HotkeyKey::Char('+'),
        HotkeyKey::Minus => HotkeyKey::Char('-'),
        HotkeyKey::Char(ch) => HotkeyKey::Char(ch.to_ascii_uppercase()),
        other => other,
    };
    bindings
        .iter()
        .find(|(hotkey, action)| {
            hotkey.ctrl == ctrl
                && hotkey.alt == alt
                && hotkey.shift == shift
                && normalize(hotkey.key) == key
                && enabled(action)
        })
        .map(|(_, action)| MenuShortcutDispatch {
            action,
            hardcoded: false,
        })
}

/// The canvas drag flags (`MapCanvas::dragging`,
/// `boundbox_selection`, `drawing`, `screendragging`,
/// `dragging_draw`, `replace_dragging`) as far as mouse
/// enter/leave touches them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CanvasDragState {
    /// Drag-move of the selection.
    pub dragging: bool,
    pub boundbox_selection: bool,
    /// A drawing stroke is in progress.
    pub drawing: bool,
    /// Camera-button pan.
    pub screendragging: bool,
    /// Borderize-while-dragging; `OnGainMouse` never clears
    /// it (or `replace_dragging`), even with every button up.
    pub dragging_draw: bool,
    pub replace_dragging: bool,
}

impl CanvasDragState {
    /// `OnGainMouse` (`EVT_ENTER_WINDOW`): re-entering with
    /// the left button up abandons the selection drag,
    /// boundbox and drawing stroke (a release outside the
    /// canvas never reached the canvas); the camera pan is
    /// abandoned on the *middle* button alone, so a pan
    /// started with Alt+left or, under `SWITCH_MOUSEBUTTONS`,
    /// the right button is dropped on re-entry even while
    /// that button is still held. `dragging_draw` and
    /// `replace_dragging` are left alone either way.
    pub fn on_gain_mouse(&mut self, left_down: bool, middle_down: bool) {
        if !left_down {
            self.dragging = false;
            self.boundbox_selection = false;
            self.drawing = false;
        }
        if !middle_down {
            self.screendragging = false;
        }
    }

    /// `OnLoseMouse` (`EVT_LEAVE_WINDOW`): only a `Refresh()`
    /// — every drag flag, and the last cursor position,
    /// survive leaving the canvas.
    pub fn on_lose_mouse(&mut self) {}

    /// `MapCanvas::EnterDrawingMode`: the selection drag and
    /// boundbox are abandoned and pasting ends (`EndPasting`,
    /// the caller's `EditorModeState`); a drawing stroke, the
    /// camera pan and the borderize/replace drag flags are
    /// left alone. The canvas then `Refresh()`es.
    pub fn enter_drawing_mode(&mut self) {
        self.dragging = false;
        self.boundbox_selection = false;
    }

    /// `MapCanvas::EnterSelectionMode`: the drawing stroke
    /// and its borderize/replace drags are abandoned and the
    /// caller clears `editor.replace_brush`; the selection
    /// drag, boundbox and camera pan are left alone, and a
    /// paste in progress survives. The canvas then
    /// `Refresh()`es.
    pub fn enter_selection_mode(&mut self) {
        self.drawing = false;
        self.dragging_draw = false;
        self.replace_dragging = false;
    }
}

/// What one `MapCanvas::QueueRefresh` does: the scene cache
/// is marked dirty (`MapDrawer::markDirty`, only when asked),
/// a hard `wxGLCanvas::Update()` forces an immediate paint
/// when the refresh watch has run past `HARD_REFRESH_RATE`,
/// and a soft `wxGLCanvas::Refresh()` always queues a paint.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CanvasRefresh {
    pub mark_scene_dirty: bool,
    pub hard_update: bool,
}

/// `MapCanvas::refresh_watch` (`wxStopWatch`, started at
/// construction): `QueueRefresh` restarts it only when it
/// hard-updates, so soft refreshes do not push the next hard
/// update out. Times are milliseconds on the caller's clock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CanvasRefreshState {
    watch_started_ms: i64,
}

impl CanvasRefreshState {
    /// The canvas constructor: the watch starts ticking.
    pub fn new(now_ms: i64) -> Self {
        Self {
            watch_started_ms: now_ms,
        }
    }

    /// `QueueRefresh(mark_scene_dirty)`: strictly more than
    /// `hard_refresh_rate_ms` (`Config::HARD_REFRESH_RATE`,
    /// default 200) on the watch hard-updates and restarts
    /// it; exactly the rate does not.
    pub fn queue_refresh(
        &mut self,
        now_ms: i64,
        hard_refresh_rate_ms: i64,
        mark_scene_dirty: bool,
    ) -> CanvasRefresh {
        let hard_update = now_ms - self.watch_started_ms > hard_refresh_rate_ms;
        if hard_update {
            self.watch_started_ms = now_ms;
        }
        CanvasRefresh {
            mark_scene_dirty,
            hard_update,
        }
    }

    /// `Refresh()`: always marks the scene dirty.
    pub fn refresh(&mut self, now_ms: i64, hard_refresh_rate_ms: i64) -> CanvasRefresh {
        self.queue_refresh(now_ms, hard_refresh_rate_ms, true)
    }
}

/// `AnimationTimer` (`map_display.cpp`): a repeating timer
/// whose `Notify` queues a canvas refresh with its stored
/// `mark_scene_dirty`. `StartRefresh` is a no-op when the
/// timer already runs with the same interval and dirty flag
/// (so `OnPaint` can call it every frame without resetting
/// the phase); `Stop` clears all three fields, and stopping
/// a stopped timer does nothing.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AnimationTimerState {
    started: bool,
    interval_ms: i32,
    mark_scene_dirty: bool,
}

impl AnimationTimerState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_running(&self) -> bool {
        self.started
    }

    pub fn interval_ms(&self) -> i32 {
        self.interval_ms
    }

    pub fn mark_scene_dirty(&self) -> bool {
        self.mark_scene_dirty
    }

    /// `StartRefresh(interval, mark_scene_dirty)`; returns
    /// whether the timer was (re)started.
    pub fn start_refresh(&mut self, interval_ms: i32, mark_scene_dirty: bool) -> bool {
        if !self.started
            || self.interval_ms != interval_ms
            || self.mark_scene_dirty != mark_scene_dirty
        {
            self.started = true;
            self.interval_ms = interval_ms;
            self.mark_scene_dirty = mark_scene_dirty;
            true
        } else {
            false
        }
    }

    /// `Stop()`; returns whether a running timer stopped.
    pub fn stop(&mut self) -> bool {
        if self.started {
            self.started = false;
            self.mark_scene_dirty = false;
            self.interval_ms = 0;
            true
        } else {
            false
        }
    }

    /// `Notify()`: the dirty flag for the queued refresh, or
    /// `None` when the timer is not running.
    pub fn notify(&self) -> Option<bool> {
        self.started.then_some(self.mark_scene_dirty)
    }
}

/// The `OnPaint` animation-timer decision, in priority
/// order: a live position indicator refreshes every 16 ms,
/// else sprite preview (`SHOW_PREVIEW`) at divisor zoom
/// `<= 2.0` every 250 ms, else performance stats every
/// 500 ms without marking the scene dirty; otherwise the
/// timer stops (`None`). The first two mark the scene dirty.
pub fn canvas_animation_timer(
    position_indicator_time_ms: i64,
    show_preview: bool,
    zoom_divisor: f64,
    show_performance_stats: bool,
) -> Option<(i32, bool)> {
    if position_indicator_time_ms != 0 {
        Some((16, true))
    } else if show_preview && zoom_divisor <= 2.0 {
        Some((250, true))
    } else if show_performance_stats {
        Some((500, false))
    } else {
        None
    }
}

/// One frame's scene-cache inputs (`MapDrawer::SetupVars`
/// plus the `isSceneDirty` tail): the integer view scroll,
/// divisor zoom, floor, topmost drawn floor (`start_z`),
/// canvas size, the canvas drag flags and `SHOW_PREVIEW`.
/// `zoom` is the divisor as a float, compared exactly as
/// the original compares `prevZoom`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SceneCacheInputs {
    pub view_scroll_x: i32,
    pub view_scroll_y: i32,
    pub zoom: f32,
    pub floor: i32,
    pub start_z: i32,
    pub screen_width: i32,
    pub screen_height: i32,
    pub dragging: bool,
    pub dragging_draw: bool,
    pub show_preview: bool,
}

/// The `MapDrawer` scene (FBO) cache: `fboDirty` starts
/// set, `markDirty` (from `QueueRefresh(true)`, i.e. every
/// `MapCanvas::Refresh()`) sets it again, and `Draw`
/// re-renders the scene — background, map and lights —
/// only while `isSceneDirty`, then snapshots the view
/// inputs and clears the flag. The overlays (dragging
/// shadow, ghost floor, selection box, live cursors,
/// brush, grid, ingame box, tooltips, performance stats)
/// draw every paint either way. A selection drag
/// (`dragging`), a shift-drag draw (`dragging_draw`) and
/// sprite preview at divisor zoom `<= 2.0` keep the scene
/// dirty on every frame, so the snapshot taken during
/// them is what a later clean frame reuses.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SceneCacheState {
    prev_scroll_x: i32,
    prev_scroll_y: i32,
    prev_zoom: f32,
    prev_floor: i32,
    prev_start_z: i32,
    prev_screen_width: i32,
    prev_screen_height: i32,
    fbo_dirty: bool,
}

impl Default for SceneCacheState {
    fn default() -> Self {
        Self::new()
    }
}

impl SceneCacheState {
    /// A fresh drawer: previous inputs at their -1
    /// sentinels and the scene dirty.
    pub fn new() -> Self {
        Self {
            prev_scroll_x: -1,
            prev_scroll_y: -1,
            prev_zoom: -1.0,
            prev_floor: -1,
            prev_start_z: -1,
            prev_screen_width: -1,
            prev_screen_height: -1,
            fbo_dirty: true,
        }
    }

    /// `MapDrawer::markDirty`.
    pub fn mark_dirty(&mut self) {
        self.fbo_dirty = true;
    }

    pub fn is_marked_dirty(&self) -> bool {
        self.fbo_dirty
    }

    /// `MapDrawer::isSceneDirty` for this frame's inputs.
    pub fn is_dirty(&self, inputs: &SceneCacheInputs) -> bool {
        self.fbo_dirty
            || inputs.view_scroll_x != self.prev_scroll_x
            || inputs.view_scroll_y != self.prev_scroll_y
            || inputs.zoom != self.prev_zoom
            || inputs.floor != self.prev_floor
            || inputs.start_z != self.prev_start_z
            || inputs.screen_width != self.prev_screen_width
            || inputs.screen_height != self.prev_screen_height
            || inputs.dragging
            || inputs.dragging_draw
            || (inputs.show_preview && inputs.zoom <= 2.0)
    }

    /// The `Draw` decision: whether the scene re-renders
    /// this frame. A re-render snapshots the view inputs
    /// and clears `fboDirty` (even when only a drag or
    /// preview kept it dirty); a clean frame leaves the
    /// snapshot untouched.
    pub fn begin_draw(&mut self, inputs: &SceneCacheInputs) -> bool {
        if !self.is_dirty(inputs) {
            return false;
        }
        self.prev_scroll_x = inputs.view_scroll_x;
        self.prev_scroll_y = inputs.view_scroll_y;
        self.prev_zoom = inputs.zoom;
        self.prev_floor = inputs.floor;
        self.prev_start_z = inputs.start_z;
        self.prev_screen_width = inputs.screen_width;
        self.prev_screen_height = inputs.screen_height;
        self.fbo_dirty = false;
        true
    }
}

/// `rme::PositionIndicatorDuration` (`const.h`).
pub const POSITION_INDICATOR_DURATION_MS: i64 = 5000;

/// `MapDrawer::GetPositionIndicatorTime`: the elapsed time
/// while it is under the duration, else 0 — including at
/// elapsed 0, so an indicator shown and painted within the
/// same millisecond neither draws nor starts the 16 ms
/// timer (the immediate `Update()` in `ShowPositionIndicator`
/// is what normally gets it past that first paint).
pub fn position_indicator_time(elapsed_ms: i64) -> i64 {
    if elapsed_ms < POSITION_INDICATOR_DURATION_MS {
        elapsed_ms
    } else {
        0
    }
}

/// `MapDrawer::DrawPositionIndicator` geometry for one
/// indicator time, in 32 px tile units: the white rect
/// `(offset, size)` and the black rect around it, both
/// stroked 2 px wide. The size pulses with a 1 s period,
/// `32 * (0.3 + |500 - time % 1000| / 1000)` truncated, so
/// it is widest (25) on whole seconds and narrowest (9) at
/// half seconds. `None` at time 0 (not drawn).
pub fn position_indicator_rects(time_ms: i64) -> Option<[(i32, i32); 2]> {
    if time_ms == 0 {
        return None;
    }
    let size = (32.0 * (0.3 + (500 - time_ms % 1000).abs() as f64 / 1000.0)) as i32;
    let offset = (32 - size) / 2;
    Some([(offset + 2, size - 4), (offset + 1, size - 2)])
}

/// `MapDrawer::DrawPerformanceStats` refresh period: the
/// frame counter, RAM and CPU figures update at most every
/// 500 ms (the same period the `OnPaint` animation timer
/// repaints at when only the stats are animating).
pub const PERFORMANCE_STATS_UPDATE_MS: i64 = 500;

/// Where `DrawPerformanceStats` draws: raster position
/// (10, 20) in unscaled screen pixels, yellow
/// (255, 255, 0, 255), in the renderer's 14 px bitmap font,
/// over everything else `MapDrawer::Draw` drew (it runs
/// last, after the tooltips).
pub const PERFORMANCE_STATS_POSITION: (f32, f32) = (10.0, 20.0);
pub const PERFORMANCE_STATS_COLOR: (u8, u8, u8, u8) = (255, 255, 0, 255);
pub const PERFORMANCE_STATS_FONT_PX: f32 = 14.0;

/// Performance overlay state (`MapDrawer`'s monitoring
/// members): `frame_count`, `current_fps`, `current_cpu`,
/// `current_ram` and the previous CPU sample. The update
/// timer starts when the drawer is constructed
/// (`perf_update_timer.Start()` in the constructor), so the
/// first figures appear 500 ms after startup, not on the
/// first frame; until then the overlay reads
/// `FPS: 0.0 | CPU: 0.0% | RAM: 0 MB`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PerformanceStatsState {
    frame_count: i32,
    current_fps: f64,
    current_cpu: f64,
    current_ram_mb: usize,
    last_total_time: u64,
    last_process_time: u64,
    window_start_ms: i64,
}

impl PerformanceStatsState {
    /// A fresh drawer at `now_ms`: counters zeroed, update
    /// timer started.
    pub fn new(now_ms: i64) -> Self {
        Self {
            frame_count: 0,
            current_fps: 0.0,
            current_cpu: 0.0,
            current_ram_mb: 0,
            last_total_time: 0,
            last_process_time: 0,
            window_start_ms: now_ms,
        }
    }

    pub fn current_fps(&self) -> f64 {
        self.current_fps
    }

    pub fn current_cpu(&self) -> f64 {
        self.current_cpu
    }

    pub fn current_ram_mb(&self) -> usize {
        self.current_ram_mb
    }

    pub fn frame_count(&self) -> i32 {
        self.frame_count
    }

    /// One `DrawPerformanceStats` call at `now_ms`, returning
    /// the text to draw. Every call counts a frame; once
    /// 500 ms have elapsed since the window start, FPS is
    /// `frames * 1000 / elapsed`, the counter resets, the
    /// window restarts, and `sample` is consulted for fresh
    /// RAM/CPU figures — `sample` is not called before that,
    /// exactly as `UpdateRAMUsage`/`UpdateCPUUsage` only run
    /// inside the elapsed branch. A `None` RAM figure leaves
    /// the previous one (unreadable `/proc/self/statm`); a
    /// `None` CPU sample leaves both the percentage and the
    /// previous-sample baseline untouched (any failed read
    /// in `UpdateCPUUsage` returns before storing).
    pub fn draw_frame(
        &mut self,
        now_ms: i64,
        sample: impl FnOnce() -> (Option<usize>, Option<(u64, u64)>),
    ) -> String {
        self.frame_count += 1;
        let elapsed = now_ms - self.window_start_ms;
        if elapsed >= PERFORMANCE_STATS_UPDATE_MS {
            self.current_fps = (f64::from(self.frame_count) * 1000.0) / elapsed as f64;
            self.frame_count = 0;
            let (ram_mb, cpu_sample) = sample();
            if let Some(ram_mb) = ram_mb {
                self.current_ram_mb = ram_mb;
            }
            if let Some((process_time, total_time)) = cpu_sample {
                self.update_cpu(process_time, total_time);
            }
            self.window_start_ms = now_ms;
        }
        self.format()
    }

    /// The non-Windows `UpdateCPUUsage` arithmetic: the
    /// process share of total CPU time since the previous
    /// sample, as a percentage. The first sample only stores
    /// the baseline (`last_total_time == 0` gate), a zero
    /// total delta keeps the old percentage, and the
    /// baseline always advances once a sample arrives. No
    /// core-count division or 100 % clamp here — those are
    /// Windows-only in the original.
    pub fn update_cpu(&mut self, process_time: u64, total_time: u64) {
        if self.last_total_time != 0 {
            let total_diff = total_time.wrapping_sub(self.last_total_time);
            let process_diff = process_time.wrapping_sub(self.last_process_time);
            if total_diff > 0 {
                self.current_cpu = (100.0 * process_diff as f64) / total_diff as f64;
            }
        }
        self.last_total_time = total_time;
        self.last_process_time = process_time;
    }

    /// `FormatPerformanceStats`, verbatim.
    pub fn format(&self) -> String {
        format!(
            "FPS: {:.1} | CPU: {:.1}% | RAM: {} MB",
            self.current_fps, self.current_cpu, self.current_ram_mb
        )
    }
}

/// `/proc/self/statm` RAM figure (`UpdateRAMUsage`, non-
/// Windows): the second field is resident pages, converted
/// with the page size and truncated to whole MiB. `None`
/// when the two leading fields do not parse as the
/// original's `uint32_t`s.
pub fn proc_statm_ram_mb(content: &str, page_size: u64) -> Option<usize> {
    let mut fields = content.split_whitespace();
    let _size: u32 = fields.next()?.parse().ok()?;
    let rss: u32 = fields.next()?.parse().ok()?;
    Some(((u64::from(rss) * page_size) / (1024 * 1024)) as usize)
}

/// `/proc/self/stat` process CPU time (`UpdateCPUUsage`,
/// non-Windows): `utime + stime`. The original finds the
/// *first* `)` — a `comm` containing one breaks the parse
/// there, preserved here — then skips two bytes (`") "`)
/// and extracts state plus eleven fields with their C++
/// types before the two times; any failed extraction is
/// `None`. The extraction is off by one against proc(5) —
/// there is no pid field after `comm`, so the original's
/// `utime`/`stime` actually read the real `stime`/`cutime`
/// and the percentage tracks those; preserved verbatim.
pub fn proc_self_stat_process_time(content: &str) -> Option<u64> {
    let pos = content.find(')')?;
    let rest = content.get(pos + 2..)?;
    let mut fields = rest.split_whitespace();
    let _state: char = fields.next()?.parse().ok()?;
    // pid (the field after comm is ppid in proc(5); the
    // original names them pid/ppid/... one off, harmlessly).
    for _ in 0..6 {
        let _: i32 = fields.next()?.parse().ok()?;
    }
    for _ in 0..5 {
        let _: u32 = fields.next()?.parse().ok()?;
    }
    let utime: u64 = fields.next()?.parse().ok()?;
    let stime: u64 = fields.next()?.parse().ok()?;
    Some(utime + stime)
}

/// `/proc/stat` total CPU time (`UpdateCPUUsage`,
/// non-Windows): the first eight counters of the aggregate
/// `cpu` line summed (user..steal; guest times are not
/// read). `None` when the label is not `cpu` — the original
/// then also leaves its baseline untouched — or a counter
/// does not parse.
pub fn proc_stat_total_time(content: &str) -> Option<u64> {
    let mut fields = content.split_whitespace();
    if fields.next()? != "cpu" {
        return None;
    }
    let mut total = 0u64;
    for _ in 0..8 {
        total += fields.next()?.parse::<u64>().ok()?;
    }
    Some(total)
}

/// The Windows `UpdateRAMUsage` figure: working set bytes
/// truncated to whole MiB. Kept as a pure function; the
/// live sampler below is the `/proc` one.
pub fn windows_ram_mb(working_set_bytes: usize) -> usize {
    working_set_bytes / (1024 * 1024)
}

/// The Windows `UpdateCPUUsage` arithmetic: process time
/// over wall time as a percentage, divided by the core
/// count when known, clamped to 100. `None` for a
/// non-positive wall delta (the original keeps the old
/// percentage then).
pub fn windows_cpu_percent(process_diff: f64, system_diff: f64, num_cores: u32) -> Option<f64> {
    if system_diff <= 0.0 {
        return None;
    }
    let mut cpu = (process_diff / system_diff) * 100.0;
    if num_cores > 0 {
        cpu /= f64::from(num_cores);
    }
    if cpu > 100.0 {
        cpu = 100.0;
    }
    Some(cpu)
}

/// Live RAM/CPU sample for [`PerformanceStatsState::draw_frame`],
/// reading the same `/proc` files as the original's
/// non-Windows branch. Any unreadable file yields `None`
/// for its figure, leaving the previous value in place.
/// The page size is 4096 unless `/proc/self/statm` says
/// otherwise — it does not, so the common Linux value is
/// used where `sysconf(_SC_PAGESIZE)` would be consulted.
pub fn sample_performance_stats() -> (Option<usize>, Option<(u64, u64)>) {
    let ram_mb = std::fs::read_to_string("/proc/self/statm")
        .ok()
        .and_then(|content| proc_statm_ram_mb(&content, 4096));
    let cpu_sample = (|| {
        let process_time =
            proc_self_stat_process_time(&std::fs::read_to_string("/proc/self/stat").ok()?)?;
        let total_time = proc_stat_total_time(&std::fs::read_to_string("/proc/stat").ok()?)?;
        Some((process_time, total_time))
    })();
    (ram_mb, cpu_sample)
}

/// `MapCanvas::Reset` — dead code in the original (nothing
/// calls it), ported for completeness: cursor to (0, 0)
/// (the constructor starts it at (-1, -1)), divisor zoom
/// 1.0, floor to the ground layer, every drag flag off,
/// `replace_brush` cleared, drag-start / last-click-map /
/// last-middle-click positions to -1, and the editor's
/// selection and action history cleared. It does *not*
/// touch `keyCode`, the last cursor map position, the
/// last-click absolute/screen positions, the preview
/// map/focus, pasting, or the animation timer, and it does
/// not refresh.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CanvasReset {
    pub cursor: (i32, i32),
    pub zoom_divisor: f64,
    pub floor: i32,
    pub drag: CanvasDragState,
    pub drag_start: (i32, i32, i32),
    pub last_click_map: (i32, i32, i32),
    pub last_mmb_click: (i32, i32),
    pub clear_selection: bool,
    pub clear_actions: bool,
}

/// The values `MapCanvas::Reset` installs; see
/// [`CanvasReset`] for what it leaves alone.
pub fn canvas_reset() -> CanvasReset {
    CanvasReset {
        cursor: (0, 0),
        zoom_divisor: 1.0,
        floor: crate::common::MAP_GROUND_LAYER,
        drag: CanvasDragState::default(),
        drag_start: (-1, -1, -1),
        last_click_map: (-1, -1, -1),
        last_mmb_click: (-1, -1),
        clear_selection: true,
        clear_actions: true,
    }
}

/// The `SetZoom` clamp on the divisor zoom: 0.125..=25.
pub fn canvas_zoom_clamped(value: f64) -> f64 {
    value.clamp(0.125, 25.0)
}

/// The view state of `MapCanvas` (`map_display.cpp`): current
/// floor, divisor zoom (`zoom`: map pixels per screen pixel, so
/// 1.0 is 32 px tiles), the scroll thumb positions
/// (`MapWindow::GetViewStart`, in unscaled map pixels), the
/// canvas size (`MapWindow::GetViewSize`, already multiplied by
/// the content scale factor) and that factor itself. The egui
/// canvas keeps centre + px-per-tile instead; this is the
/// original arithmetic those are derived from.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CanvasViewState {
    pub floor: i32,
    pub zoom_divisor: f64,
    pub view_start: (i32, i32),
    pub view_size: (i32, i32),
    pub content_scale: f64,
}

impl CanvasViewState {
    /// `SetZoom`: clamp to 0.125..=25 first, then only a
    /// changed value does anything (recentre on the old screen
    /// centre, position/zoom status, refresh) — reported as
    /// the return value. Setting the clamped current value is
    /// a silent no-op.
    pub fn set_zoom(&mut self, value: f64) -> bool {
        let value = canvas_zoom_clamped(value);
        if self.zoom_divisor == value {
            return false;
        }
        self.zoom_divisor = value;
        true
    }

    /// `ChangeFloor`: the guard is
    /// `ASSERT(new_floor >= 0 || new_floor <= MapMaxLayer)` —
    /// with `||` it can never fire, so any floor is accepted
    /// unclamped. Position status and `OnFloorChanged` (floor
    /// menu + minimap) run only on a change (the return
    /// value); the canvas refreshes either way.
    pub fn change_floor(&mut self, new_floor: i32) -> bool {
        let changed = self.floor != new_floor;
        self.floor = new_floor;
        changed
    }

    /// `GetViewBox`: (scroll x, scroll y, size x, size y) —
    /// note the size comes from `GetViewSize`, i.e. already
    /// content-scaled, while the scroll start is not.
    pub fn view_box(&self) -> (i32, i32, i32, i32) {
        (
            self.view_start.0,
            self.view_start.1,
            self.view_size.0,
            self.view_size.1,
        )
    }

    /// `ScreenToMap`: the screen point is content-scaled
    /// (truncating to int), then a negative coordinate skips
    /// the zoom entirely (`(start + screen) / TileSize`,
    /// truncating division) while a non-negative one scales
    /// by the divisor zoom. Above-ground floors shift the
    /// result south-east by `MapGroundLayer - floor`; below
    /// ground there is no shift (the mirrored branch is
    /// commented out in the original).
    pub fn screen_to_map(&self, screen_x: i32, screen_y: i32) -> (i32, i32) {
        let axis = |screen: i32, start: i32| {
            let screen = (f64::from(screen) * self.content_scale) as i32;
            if screen < 0 {
                (start + screen) / crate::common::TILE_SIZE
            } else {
                (f64::from(start) + f64::from(screen) * self.zoom_divisor) as i32
                    / crate::common::TILE_SIZE
            }
        };
        let mut map = (
            axis(screen_x, self.view_start.0),
            axis(screen_y, self.view_start.1),
        );
        if self.floor <= crate::common::MAP_GROUND_LAYER {
            let shift = crate::common::MAP_GROUND_LAYER - self.floor;
            map.0 += shift;
            map.1 += shift;
        }
        map
    }

    /// `MouseToMap`: `ScreenToMap` at the stored cursor.
    pub fn mouse_to_map(&self, cursor: (i32, i32)) -> (i32, i32) {
        self.screen_to_map(cursor.0, cursor.1)
    }

    /// `GetScreenCenter`: `ScreenToMap` at half the view size
    /// (integer halving). `view_size` is already
    /// content-scaled and `ScreenToMap` scales again, so on a
    /// scaled display the centre is taken at scale-squared —
    /// an original quirk, preserved.
    pub fn screen_center(&self) -> (i32, i32) {
        self.screen_to_map(self.view_size.0 / 2, self.view_size.1 / 2)
    }

    /// `GetCursorPosition`: the last cursor map position on
    /// the current floor (not recomputed from the cursor).
    pub fn cursor_position(&self, last_cursor_map: (i32, i32)) -> crate::Position {
        crate::Position::new(last_cursor_map.0, last_cursor_map.1, self.floor)
    }
}

/// `MapCanvas` preview state (`SetPreviewMap` /
/// `SetPreviewFocus`), used by the replace-building-walls
/// preview canvas: tiles of the preview map are drawn in
/// place of the editor map's at the same position, and tiles
/// outside the focus set are drawn dimmed. Both setters
/// refresh unconditionally, even when set to the same value.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CanvasPreviewState {
    pub has_preview_map: bool,
    pub focus: Option<std::collections::BTreeSet<crate::Position>>,
}

impl CanvasPreviewState {
    /// `SetPreviewMap(map)` / `SetPreviewMap(nullptr)` (the
    /// compare toggle); always refreshes.
    pub fn set_preview_map(&mut self, present: bool) {
        self.has_preview_map = present;
    }

    /// `SetPreviewFocus(tiles)`; `None` lights everything.
    /// Always refreshes.
    pub fn set_preview_focus(
        &mut self,
        tiles: Option<std::collections::BTreeSet<crate::Position>>,
    ) {
        self.focus = tiles;
    }

    /// `IsPreviewDimmed`: dimmed only when a focus set exists
    /// and does not contain the position. An empty focus set
    /// dims the whole map.
    pub fn is_dimmed(&self, position: crate::Position) -> bool {
        self.focus
            .as_ref()
            .is_some_and(|focus| !focus.contains(&position))
    }
}

/// `GetPreviewTile`: the preview map's tile at a position, or
/// `None` without a preview map (or without a tile there) —
/// the drawer then falls back to the editor map's tile. A
/// preview tile where the editor map has no tile is never
/// drawn, as the drawer only substitutes existing locations.
pub fn preview_tile<T>(
    preview_tiles: Option<&[(crate::Position, T)]>,
    position: crate::Position,
) -> Option<&T> {
    preview_tiles?
        .iter()
        .find(|(tile_position, _)| *tile_position == position)
        .map(|(_, tile)| tile)
}

/// The ground tint `DrawTile` starts from: white, or
/// (96, 96, 96) when preview-dimmed — the other tint
/// adjustments (blocking, highlight, zones) then operate on
/// the dimmed base, and dimmed tiles tint every item layer,
/// not just borders (`DrawTileContents`).
pub fn preview_dimmed_tint(dimmed: bool) -> (u8, u8, u8) {
    if dimmed {
        (96, 96, 96)
    } else {
        (255, 255, 255)
    }
}

/// `DrawingOptions` (`map_drawer.h`): the per-frame drawing
/// flags `MapCanvas::OnPaint` fills from settings (or
/// `SetIngame` for a screenshot) before the virtual
/// `ConfigureDrawingOptions` hook runs. `SetDefault` never
/// writes `show_performance_stats`, so a fresh options object
/// carries it uninitialised in the original — `None` here;
/// `SetIngame` does clear it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DrawingOptionsState {
    pub transparent_floors: bool,
    pub transparent_items: bool,
    pub show_ingame_box: bool,
    pub show_lights: bool,
    pub show_light_strength: bool,
    pub ingame: bool,
    pub dragging: bool,
    pub show_grid: i32,
    pub show_all_floors: bool,
    pub show_monsters: bool,
    pub show_spawns_monster: bool,
    pub show_npcs: bool,
    pub show_spawns_npc: bool,
    pub show_houses: bool,
    pub show_shade: bool,
    pub show_special_tiles: bool,
    pub show_items: bool,
    pub highlight_items: bool,
    pub show_blocking: bool,
    pub show_tooltips: bool,
    pub show_performance_stats: Option<bool>,
    pub show_as_minimap: bool,
    pub show_only_colors: bool,
    pub show_only_modified: bool,
    pub show_preview: bool,
    pub show_hooks: bool,
    pub show_pickupables: bool,
    pub show_moveables: bool,
    pub show_avoidables: bool,
    pub hide_items_when_zoomed: bool,
}

impl Default for DrawingOptionsState {
    /// The constructor: `SetDefault()` only.
    fn default() -> Self {
        let mut options = Self {
            transparent_floors: false,
            transparent_items: false,
            show_ingame_box: false,
            show_lights: false,
            show_light_strength: false,
            ingame: false,
            dragging: false,
            show_grid: 0,
            show_all_floors: false,
            show_monsters: false,
            show_spawns_monster: false,
            show_npcs: false,
            show_spawns_npc: false,
            show_houses: false,
            show_shade: false,
            show_special_tiles: false,
            show_items: false,
            highlight_items: false,
            show_blocking: false,
            show_tooltips: false,
            show_performance_stats: None,
            show_as_minimap: false,
            show_only_colors: false,
            show_only_modified: false,
            show_preview: false,
            show_hooks: false,
            show_pickupables: false,
            show_moveables: false,
            show_avoidables: false,
            hide_items_when_zoomed: false,
        };
        options.set_default();
        options
    }
}

impl DrawingOptionsState {
    /// `SetDefault`: editor view defaults. Leaves
    /// `show_performance_stats` untouched, as the original.
    pub fn set_default(&mut self) {
        self.transparent_floors = false;
        self.transparent_items = false;
        self.show_ingame_box = false;
        self.show_lights = false;
        self.show_light_strength = true;
        self.ingame = false;
        self.dragging = false;
        self.show_grid = 0;
        self.show_all_floors = true;
        self.show_monsters = true;
        self.show_spawns_monster = true;
        self.show_npcs = true;
        self.show_spawns_npc = true;
        self.show_houses = true;
        self.show_shade = true;
        self.show_special_tiles = true;
        self.show_items = true;
        self.highlight_items = false;
        self.show_blocking = false;
        self.show_tooltips = false;
        self.show_as_minimap = false;
        self.show_only_colors = false;
        self.show_only_modified = false;
        self.show_preview = false;
        self.show_hooks = false;
        self.show_pickupables = false;
        self.show_moveables = false;
        self.show_avoidables = false;
        self.hide_items_when_zoomed = true;
    }

    /// `SetIngame`: the client view (screenshot, building
    /// preview). Creatures still show; their spawns, houses,
    /// shade and special tiles do not, and items are never
    /// hidden for zoom.
    pub fn set_ingame(&mut self) {
        self.transparent_floors = false;
        self.transparent_items = false;
        self.show_ingame_box = false;
        self.show_lights = false;
        self.show_light_strength = false;
        self.ingame = true;
        self.dragging = false;
        self.show_grid = 0;
        self.show_all_floors = true;
        self.show_monsters = true;
        self.show_spawns_monster = false;
        self.show_npcs = true;
        self.show_spawns_npc = false;
        self.show_houses = false;
        self.show_shade = false;
        self.show_special_tiles = false;
        self.show_items = true;
        self.highlight_items = false;
        self.show_blocking = false;
        self.show_tooltips = false;
        self.show_performance_stats = Some(false);
        self.show_as_minimap = false;
        self.show_only_colors = false;
        self.show_only_modified = false;
        self.show_preview = false;
        self.show_hooks = false;
        self.show_pickupables = false;
        self.show_moveables = false;
        self.show_avoidables = false;
        self.hide_items_when_zoomed = false;
    }

    pub fn is_only_colors(&self) -> bool {
        self.show_as_minimap || self.show_only_colors
    }

    pub fn is_tile_indicators(&self) -> bool {
        !self.is_only_colors()
            && (self.show_pickupables
                || self.show_moveables
                || self.show_houses
                || self.show_spawns_monster
                || self.show_spawns_npc)
    }

    pub fn is_tooltips(&self) -> bool {
        self.show_tooltips && !self.is_only_colors()
    }
}

/// Which `MapCanvas` subclass a virtual hook dispatch belongs
/// to: the main canvas, the replace-building-walls preview
/// (`BuildingPreviewCanvas`) or the Lua dialog preview
/// (`MapPreviewCanvas`, which overrides fewer hooks than it
/// looks like it does).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CanvasKind {
    Main,
    BuildingPreview,
    LuaPreview,
}

/// `ConfigureDrawingOptions`: only the building preview
/// overrides it — `SetIngame` (which also clears the
/// `dragging` flag `OnPaint` had just set from the boundbox)
/// plus monsters and NPCs off. Main and Lua canvases keep
/// whatever `OnPaint` filled from settings.
pub fn configure_drawing_options(kind: CanvasKind, options: &mut DrawingOptionsState) {
    if kind == CanvasKind::BuildingPreview {
        options.set_ingame();
        options.show_monsters = false;
        options.show_npcs = false;
    }
}

/// What `OnFloorChanged` does per subclass: the base hook
/// (main and Lua preview — the Lua canvas does not override
/// it) updates the floor menu and the minimap immediately;
/// the building preview's override is empty, so showing a
/// floor there touches neither.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FloorChangedEffects {
    pub update_floor_menu: bool,
    pub update_minimap_immediate: bool,
}

pub fn canvas_on_floor_changed(kind: CanvasKind) -> FloorChangedEffects {
    match kind {
        CanvasKind::BuildingPreview => FloorChangedEffects {
            update_floor_menu: false,
            update_minimap_immediate: false,
        },
        CanvasKind::Main | CanvasKind::LuaPreview => FloorChangedEffects {
            update_floor_menu: true,
            update_minimap_immediate: true,
        },
    }
}

/// Whether the subclass writes the status bar
/// (`UpdatePositionStatus` / `UpdateZoomStatus`): both
/// previews override them as no-ops.
pub fn canvas_updates_status_bar(kind: CanvasKind) -> bool {
    kind == CanvasKind::Main
}

/// Outcome of `BuildingPreviewCanvas::fitTiles`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BuildingFit {
    /// Empty tile set: nothing happens, any pending fit stays.
    Empty,
    /// The canvas has no client size yet (dialog not laid
    /// out): the tiles are remembered for `OnSize`.
    Pending,
    /// Zoom and centre installed; the caller refreshes.
    Fitted {
        zoom_divisor: f64,
        center: (i32, i32),
    },
}

/// `BuildingPreviewCanvas` view/mouse state
/// (`replace_building_walls_window.cpp`): a `MapCanvas`
/// decoupled from the map window's scrollbars — its own
/// `viewX`/`viewY` in map pixels, client size and content
/// scale, the pending fit, and the press/drag tracking for
/// wall clicks. It never takes keyboard focus
/// (`AcceptsFocusFromKeyboard` is false) and its key, enter,
/// leave and double-click handlers swallow the event without
/// skipping, so the base canvas cannot edit the map behind
/// the dialog.
#[derive(Debug, Clone, PartialEq)]
pub struct BuildingPreviewCanvasState {
    pub floor: i32,
    pub zoom_divisor: f64,
    pub view: (i32, i32),
    pub client_size: (i32, i32),
    pub content_scale: f64,
    pub preview: CanvasPreviewState,
    pub pending_fit: std::collections::BTreeSet<crate::Position>,
    pub press_point: (i32, i32),
    pub last_point: (i32, i32),
    pub dragged: bool,
}

impl BuildingPreviewCanvasState {
    /// The constructor: preview map installed, centred on the
    /// origin (at the constructor's ground floor — the centre
    /// arithmetic uses the origin's own floor), then the
    /// floor changed to the origin's.
    pub fn new(origin: crate::Position, client_size: (i32, i32), content_scale: f64) -> Self {
        let mut canvas = Self {
            floor: crate::common::MAP_GROUND_LAYER,
            zoom_divisor: 1.0,
            view: (0, 0),
            client_size,
            content_scale,
            preview: CanvasPreviewState::default(),
            pending_fit: Default::default(),
            press_point: (0, 0),
            last_point: (0, 0),
            dragged: false,
        };
        canvas.preview.set_preview_map(true);
        canvas.center_view_on_position(origin);
        canvas.floor = origin.z;
        canvas
    }

    /// `setComparing`: comparing shows the editor map
    /// (`SetPreviewMap(nullptr)`); the focus set stays.
    pub fn set_comparing(&mut self, comparing: bool) {
        self.preview.set_preview_map(!comparing);
    }

    /// `CenterViewOnPosition` override: centre the position
    /// in the client area, compensating the south-east floor
    /// offset above ground. Unlike the base hook it does not
    /// change the floor or show the position indicator.
    pub fn center_view_on_position(&mut self, position: crate::Position) {
        let floor_offset = if position.z <= crate::common::MAP_GROUND_LAYER {
            (crate::common::MAP_GROUND_LAYER - position.z) * crate::common::TILE_SIZE
        } else {
            0
        };
        self.view = (
            position.x * crate::common::TILE_SIZE
                - floor_offset
                - (f64::from(self.client_size.0) * self.content_scale * self.zoom_divisor / 2.0)
                    as i32,
            position.y * crate::common::TILE_SIZE
                - floor_offset
                - (f64::from(self.client_size.1) * self.content_scale * self.zoom_divisor / 2.0)
                    as i32,
        );
    }

    /// `ScreenToMap` override: the zoom applies to negative
    /// screen coordinates too (the base canvas skips it
    /// there), and the sum truncates before the tile
    /// division.
    pub fn screen_to_map(&self, screen_x: i32, screen_y: i32) -> (i32, i32) {
        let axis = |screen: i32, view: i32| {
            (f64::from(view) + f64::from(screen) * self.content_scale * self.zoom_divisor) as i32
                / crate::common::TILE_SIZE
        };
        let mut map = (axis(screen_x, self.view.0), axis(screen_y, self.view.1));
        if self.floor <= crate::common::MAP_GROUND_LAYER {
            let shift = crate::common::MAP_GROUND_LAYER - self.floor;
            map.0 += shift;
            map.1 += shift;
        }
        map
    }

    /// `GetScreenCenter` override: half the client size,
    /// integer-halved, through the override above (so no
    /// scale-squared centre like the base canvas).
    pub fn screen_center(&self) -> (i32, i32) {
        self.screen_to_map(self.client_size.0 / 2, self.client_size.1 / 2)
    }

    /// `GetViewBox` override: own view origin and the
    /// *unscaled* client size (the base returns the
    /// content-scaled view size).
    pub fn view_box(&self) -> (i32, i32, i32, i32) {
        (
            self.view.0,
            self.view.1,
            self.client_size.0,
            self.client_size.1,
        )
    }

    /// Base `SetZoom` through the overrides: clamp, and on a
    /// change recentre on the old screen centre (at the
    /// current floor). Returns whether anything changed.
    pub fn set_zoom(&mut self, value: f64) -> bool {
        let value = canvas_zoom_clamped(value);
        if self.zoom_divisor == value {
            return false;
        }
        let center = self.screen_center();
        self.zoom_divisor = value;
        self.center_view_on_position(crate::Position::new(center.0, center.1, self.floor));
        true
    }

    /// `fitTiles`: zoom out (never in past divisor 1, i.e.
    /// 32 px tiles) until the tile bounds plus
    /// `previewPadding` (4) tiles fit the client area, then
    /// centre on the bounds' integer midpoint. All tiles
    /// count, whatever their floor. Without a client size
    /// the fit is deferred to `on_size`.
    pub fn fit_tiles(
        &mut self,
        tiles: &std::collections::BTreeSet<crate::Position>,
    ) -> BuildingFit {
        if tiles.is_empty() {
            return BuildingFit::Empty;
        }
        if self.client_size.0 <= 0 || self.client_size.1 <= 0 {
            self.pending_fit = tiles.clone();
            return BuildingFit::Pending;
        }
        self.pending_fit.clear();
        let (mut min_x, mut min_y) = (i32::MAX, i32::MAX);
        let (mut max_x, mut max_y) = (i32::MIN, i32::MIN);
        for position in tiles {
            min_x = min_x.min(position.x);
            min_y = min_y.min(position.y);
            max_x = max_x.max(position.x);
            max_y = max_y.max(position.y);
        }
        const PREVIEW_PADDING: i32 = 4;
        let width_zoom = f64::from((max_x - min_x + PREVIEW_PADDING) * crate::common::TILE_SIZE)
            / (f64::from(self.client_size.0) * self.content_scale);
        let height_zoom = f64::from((max_y - min_y + PREVIEW_PADDING) * crate::common::TILE_SIZE)
            / (f64::from(self.client_size.1) * self.content_scale);
        self.set_zoom(1.0_f64.max(width_zoom.max(height_zoom)));
        let center = ((min_x + max_x) / 2, (min_y + max_y) / 2);
        self.center_view_on_position(crate::Position::new(center.0, center.1, self.floor));
        BuildingFit::Fitted {
            zoom_divisor: self.zoom_divisor,
            center,
        }
    }

    /// `OnSize`: a deferred fit runs once the dialog is laid
    /// out (and the event then skips to the base handler).
    pub fn on_size(&mut self, client_size: (i32, i32)) -> Option<BuildingFit> {
        self.client_size = client_size;
        if self.pending_fit.is_empty() {
            return None;
        }
        let pending = std::mem::take(&mut self.pending_fit);
        Some(self.fit_tiles(&pending))
    }

    /// `showFloor`: the screen centre is read on the old
    /// floor, then re-centred on the new one, so the same
    /// tiles stay centred despite the floor offset.
    pub fn show_floor(&mut self, floor: i32) {
        let center = self.screen_center();
        self.floor = floor;
        self.center_view_on_position(crate::Position::new(center.0, center.1, floor));
    }

    /// `OnMouseDown` (any button): remember the press, clear
    /// the dragged flag; the caller captures the mouse.
    pub fn mouse_down(&mut self, point: (i32, i32)) {
        self.press_point = point;
        self.last_point = point;
        self.dragged = false;
    }

    /// `OnPreviewDrag`: with any button down, pan by the
    /// pointer delta scaled by content scale and zoom
    /// (truncating per event); more than `dragThreshold`
    /// (3 px) from the press on either axis marks a drag.
    /// Returns whether the view panned (the caller
    /// refreshes).
    pub fn mouse_drag(&mut self, point: (i32, i32), any_button_down: bool) -> bool {
        if !any_button_down {
            return false;
        }
        let step = self.content_scale * self.zoom_divisor;
        self.view.0 -= (f64::from(point.0 - self.last_point.0) * step) as i32;
        self.view.1 -= (f64::from(point.1 - self.last_point.1) * step) as i32;
        self.last_point = point;
        if (point.0 - self.press_point.0).abs() > 3 || (point.1 - self.press_point.1).abs() > 3 {
            self.dragged = true;
        }
        true
    }

    /// `OnLeftUp`: a release that was not a drag clicks the
    /// wall at the release point on the current floor;
    /// middle/right releases (`OnMouseUp`) only release the
    /// capture. `OnCaptureLost` marks the press dragged, so
    /// the following release clicks nothing.
    pub fn left_up(&mut self, point: (i32, i32)) -> Option<crate::Position> {
        if self.dragged {
            return None;
        }
        let (x, y) = self.screen_to_map(point.0, point.1);
        Some(crate::Position::new(x, y, self.floor))
    }

    pub fn capture_lost(&mut self) {
        self.dragged = true;
    }

    /// `OnPreviewZoom`: wheel zoom anchored on the cursor —
    /// no Ctrl-floor or Alt-brush-size branches like the
    /// main canvas. The anchor is kept in map pixels across
    /// the clamped zoom change.
    pub fn wheel_zoom(&mut self, rotation: f64, cursor: (i32, i32), zoom_speed: f64) {
        let old_zoom = self.zoom_divisor;
        let anchor = (
            f64::from(self.view.0) + f64::from(cursor.0) * self.content_scale * old_zoom,
            f64::from(self.view.1) + f64::from(cursor.1) * self.content_scale * old_zoom,
        );
        self.zoom_divisor = canvas_zoom_clamped(old_zoom - rotation * zoom_speed / 640.0);
        self.view = (
            (anchor.0 - f64::from(cursor.0) * self.content_scale * self.zoom_divisor) as i32,
            (anchor.1 - f64::from(cursor.1) * self.content_scale * self.zoom_divisor) as i32,
        );
    }
}

/// `MapPreviewCanvas` state (`lua/lua_dialog.cpp`): the Lua
/// dialog `mapCanvas` widget. It overrides `SetZoom`,
/// `GetViewBox`, `ScreenToMap`, `GetScreenCenter`, the
/// status updates and `Refresh` (plain wx refresh, no scene
/// dirty marking), but *not* `ConfigureDrawingOptions`,
/// `CenterViewOnPosition` or `OnFloorChanged` — so a zoom
/// change runs the base `SetZoom`, whose recentre calls
/// `GetMapWindow()` on the dialog panel (an unchecked
/// `static_cast` to `MapWindow*`: undefined behaviour in the
/// original). The safe equivalent here keeps the view centre
/// anchored instead of corrupting memory.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LuaMapPreviewCanvasState {
    pub floor: i32,
    pub zoom_divisor: f64,
    pub view: (i32, i32),
    pub client_size: (i32, i32),
    pub content_scale: f64,
    pub client_w: i32,
    pub client_h: i32,
}

impl LuaMapPreviewCanvasState {
    /// The constructor plus `mapCanvas` creation: floor 7,
    /// zoom divisor 1, view at the origin, 25x25 client
    /// tiles, then `SetPosition(1000, 1000, 7)`.
    pub fn new(client_size: (i32, i32), content_scale: f64) -> Self {
        let mut canvas = Self {
            floor: crate::common::MAP_GROUND_LAYER,
            zoom_divisor: 1.0,
            view: (0, 0),
            client_size,
            content_scale,
            client_w: 25,
            client_h: 25,
        };
        canvas.set_position(1000, 1000, crate::common::MAP_GROUND_LAYER);
        canvas
    }

    /// `SetPosition`: centre the tile in the client area,
    /// defaulting an unlaid-out size to 400x300. No floor
    /// offset compensation (unlike the building preview), so
    /// above ground the drawn centre sits south-east of the
    /// requested tile.
    pub fn set_position(&mut self, x: i32, y: i32, z: i32) {
        let width = if self.client_size.0 <= 0 {
            400
        } else {
            self.client_size.0
        };
        let height = if self.client_size.1 <= 0 {
            300
        } else {
            self.client_size.1
        };
        self.view = (
            (f64::from(x * crate::common::TILE_SIZE) - f64::from(width) * self.zoom_divisor / 2.0)
                as i32,
            (f64::from(y * crate::common::TILE_SIZE) - f64::from(height) * self.zoom_divisor / 2.0)
                as i32,
        );
        self.floor = z;
    }

    /// `SetZoom` override: clamp, base recentre (see the
    /// struct docs for the original's undefined behaviour),
    /// then an unconditional refresh — reported as the
    /// return value's second half. The first half is
    /// whether the zoom actually changed.
    pub fn set_zoom(&mut self, value: f64) -> (bool, bool) {
        let value = canvas_zoom_clamped(value);
        let changed = self.zoom_divisor != value;
        if changed {
            // Keep the map pixel under the client centre fixed.
            let center = (
                f64::from(self.view.0)
                    + f64::from(self.client_size.0 / 2) * self.content_scale * self.zoom_divisor,
                f64::from(self.view.1)
                    + f64::from(self.client_size.1 / 2) * self.content_scale * self.zoom_divisor,
            );
            self.zoom_divisor = value;
            self.view = (
                (center.0
                    - f64::from(self.client_size.0 / 2) * self.content_scale * self.zoom_divisor)
                    as i32,
                (center.1
                    - f64::from(self.client_size.1 / 2) * self.content_scale * self.zoom_divisor)
                    as i32,
            );
        }
        (changed, true)
    }

    /// `ScreenToMap` override: the screen point is
    /// content-scaled into an int first; a negative
    /// coordinate then skips the zoom (like the base
    /// canvas), a non-negative one scales by it. Above
    /// ground the result shifts south-east.
    pub fn screen_to_map(&self, screen_x: i32, screen_y: i32) -> (i32, i32) {
        let axis = |screen: i32, view: i32| {
            let screen = (f64::from(screen) * self.content_scale) as i32;
            if screen < 0 {
                (view + screen) / crate::common::TILE_SIZE
            } else {
                (f64::from(view) + f64::from(screen) * self.zoom_divisor) as i32
                    / crate::common::TILE_SIZE
            }
        };
        let mut map = (axis(screen_x, self.view.0), axis(screen_y, self.view.1));
        if self.floor <= crate::common::MAP_GROUND_LAYER {
            let shift = crate::common::MAP_GROUND_LAYER - self.floor;
            map.0 += shift;
            map.1 += shift;
        }
        map
    }

    /// `GetScreenCenter` override.
    pub fn screen_center(&self) -> (i32, i32) {
        self.screen_to_map(self.client_size.0 / 2, self.client_size.1 / 2)
    }

    /// `GetViewBox` override: own view origin, unscaled
    /// client size.
    pub fn view_box(&self) -> (i32, i32, i32, i32) {
        (
            self.view.0,
            self.view.1,
            self.client_size.0,
            self.client_size.1,
        )
    }

    /// `GetMapX` / `GetMapY`: the centre tile `data`
    /// reports, from the view origin and half the client
    /// size (400x300 defaults when unlaid-out) — *without*
    /// the floor shift `ScreenToMap` applies, and truncating
    /// the double division, so it need not equal the tile
    /// last given to `SetPosition`.
    pub fn map_position(&self) -> (i32, i32) {
        let width = if self.client_size.0 <= 0 {
            400
        } else {
            self.client_size.0
        };
        let height = if self.client_size.1 <= 0 {
            300
        } else {
            self.client_size.1
        };
        (
            ((f64::from(self.view.0) + f64::from(width) * self.zoom_divisor / 2.0)
                / f64::from(crate::common::TILE_SIZE)) as i32,
            ((f64::from(self.view.1) + f64::from(height) * self.zoom_divisor / 2.0)
                / f64::from(crate::common::TILE_SIZE)) as i32,
        )
    }

    /// `SetViewSize`: remember the client tile size and
    /// return the minimum pixel size it asks for,
    /// `client * int(32 / zoom)` per axis (the dialog then
    /// fits itself around it).
    pub fn set_view_size(&mut self, client_w: i32, client_h: i32) -> (i32, i32) {
        self.client_w = client_w;
        self.client_h = client_h;
        let tile_pixel_size = (f64::from(crate::common::TILE_SIZE) / self.zoom_divisor) as i32;
        (client_w * tile_pixel_size, client_h * tile_pixel_size)
    }

    /// `SyncView`: adopt the main canvas's screen centre,
    /// floor and zoom divisor, in that order (position
    /// first, at the old zoom).
    pub fn sync_view(&mut self, center: (i32, i32), floor: i32, zoom_divisor: f64) {
        self.set_position(center.0, center.1, floor);
        self.set_zoom(zoom_divisor);
    }
}

/// What a mouse event does on the Lua preview canvas: motion
/// skips to the base handler, the wheel is swallowed (zoom
/// disabled "to prevent confusion"), enter/leave only
/// refresh, left-down takes focus, and every other button
/// event is a no-op. No key handler is installed, so keys
/// fall through to the base canvas in the original.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LuaPreviewMouse {
    MotionSkipToBase,
    WheelIgnored,
    RefreshOnly,
    TakeFocus,
    NoOp,
}

pub fn lua_preview_mouse(event: &str) -> LuaPreviewMouse {
    match event {
        "motion" => LuaPreviewMouse::MotionSkipToBase,
        "wheel" => LuaPreviewMouse::WheelIgnored,
        "enter" | "leave" => LuaPreviewMouse::RefreshOnly,
        "left_down" => LuaPreviewMouse::TakeFocus,
        _ => LuaPreviewMouse::NoOp,
    }
}

/// `MapTab::InternalReference`: several tabs can share one
/// editor; the last owner closes the live server and deletes
/// the editor on a detached thread.
#[derive(Debug)]
pub struct MapTabReference {
    editor_id: u64,
    owner_count: Rc<Cell<i32>>,
    live: bool,
}

/// What closing the last tab of an editor must do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LastOwnerClose {
    pub editor_id: u64,
    pub close_live_server: bool,
    /// `delete ed` runs on a detached thread (with
    /// `malloc_trim` on Linux).
    pub delete_editor_async: bool,
}

impl MapTabReference {
    pub fn new(editor_id: u64, live: bool) -> Self {
        Self {
            editor_id,
            owner_count: Rc::new(Cell::new(1)),
            live,
        }
    }

    /// The copy constructor: same reference, owner count +1.
    pub fn duplicate(&self) -> Self {
        self.owner_count.set(self.owner_count.get() + 1);
        Self {
            editor_id: self.editor_id,
            owner_count: Rc::clone(&self.owner_count),
            live: self.live,
        }
    }

    pub fn editor_id(&self) -> u64 {
        self.editor_id
    }

    pub fn owner_count(&self) -> i32 {
        self.owner_count.get()
    }

    pub fn is_unique_reference(&self) -> bool {
        self.owner_count.get() == 1
    }

    pub fn has_same_reference(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.owner_count, &other.owner_count)
    }

    /// `GetTitle`: map name, plus `*` when changed.
    pub fn title(map_name: &str, map_changed: bool) -> String {
        format!("{map_name}{}", if map_changed { "*" } else { "" })
    }

    /// `VisibilityCheck`: dialogs update only when the current
    /// tab is a map tab sharing this reference.
    pub fn visibility_check(&self, current: Option<&Self>) -> bool {
        current.is_some_and(|tab| self.has_same_reference(tab))
    }

    /// `OnSwitchEditorMode`: gem sprite plus whether the
    /// canvas enters selection mode. The two branches test
    /// different modes in the original (gem: drawing vs the
    /// rest; canvas: selection vs the rest), so a mode outside
    /// the enum shows the selection gem over a drawing canvas.
    pub fn on_switch_editor_mode(mode: i32) -> (EditorSprite, bool) {
        let gem = if mode == DRAWING_MODE {
            EditorSprite::DrawingGem
        } else {
            EditorSprite::SelectionGem
        };
        (gem, mode == SELECTION_MODE)
    }

    /// `~MapTab`: decrement; the last owner reports the
    /// teardown effects. Dropping without `close` also
    /// decrements, so counts stay honest either way.
    pub fn close(mut self) -> Option<LastOwnerClose> {
        let effects = self.release();
        // Prevent Drop from decrementing a second time.
        self.owner_count = Rc::new(Cell::new(0));
        effects
    }

    fn release(&self) -> Option<LastOwnerClose> {
        let remaining = self.owner_count.get() - 1;
        self.owner_count.set(remaining);
        if remaining <= 0 {
            Some(LastOwnerClose {
                editor_id: self.editor_id,
                close_live_server: self.live,
                delete_editor_async: true,
            })
        } else {
            None
        }
    }
}

impl Drop for MapTabReference {
    fn drop(&mut self) {
        if self.owner_count.get() > 0 {
            let _ = self.release();
        }
    }
}

/// A map tab's view state. A fresh tab's canvas starts at the
/// ground floor with zoom divisor 1.0 (`MapCanvas` constructor)
/// centred on the map by `FitToMap`; the copy constructor
/// re-centres on the source canvas's screen centre and floor,
/// but the zoom still resets to 1.0 and `previous_position`
/// becomes the `FitToMap` centre the new window started from
/// (`SetScreenCenterPosition` records it before scrolling).
#[derive(Debug)]
pub struct MapTabView {
    pub reference: MapTabReference,
    pub screen_center: (i32, i32),
    pub floor: i32,
    pub zoom_divisor: f64,
    pub previous_center: Option<(i32, i32, i32)>,
}

impl MapTabView {
    pub fn new(reference: MapTabReference) -> Self {
        Self {
            reference,
            screen_center: (0, 0),
            floor: 7,
            zoom_divisor: 1.0,
            previous_center: None,
        }
    }

    /// `FitToMap`: scrollbars sized to the map, thumb centred,
    /// so the screen centre is the map centre.
    pub fn fit_to_map(&mut self, map_width: i32, map_height: i32) {
        self.screen_center = (map_width / 2, map_height / 2);
    }

    pub fn duplicate(&self, map_width: i32, map_height: i32) -> Self {
        Self {
            reference: self.reference.duplicate(),
            screen_center: self.screen_center,
            floor: self.floor,
            zoom_divisor: 1.0,
            previous_center: Some((map_width / 2, map_height / 2, 7)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::common::SELECTION_MODE;

    #[test]
    fn command_line_map_needs_exactly_one_argument() {
        let argv = |args: &[&str]| args.iter().map(|arg| arg.to_string()).collect::<Vec<_>>();
        assert_eq!(parse_command_line_map(&argv(&["rme"])), None);
        assert_eq!(
            parse_command_line_map(&argv(&["rme", "a.otbm"])),
            Some("a.otbm")
        );
        assert_eq!(parse_command_line_map(&argv(&["rme", "a.otbm", "b"])), None);
        assert!(show_welcome_dialog(1, ""));
        assert!(!show_welcome_dialog(1, "a.otbm"));
        assert!(!show_welcome_dialog(0, ""));
        assert_eq!(
            welcome_status_text(),
            "Welcome to Canary's Map Editor 4.0.0"
        );
    }

    #[test]
    fn event_loop_entry_fires_once() {
        let mut app = Application {
            file_to_open: "a.otbm".to_owned(),
            ..Application::default()
        };
        // OnInit did not finish (crash recovery path): nothing.
        assert_eq!(
            app.on_event_loop_enter(false, true),
            EventLoopAction::Nothing
        );
        app.finish_init();
        assert_eq!(
            app.on_event_loop_enter(false, true),
            EventLoopAction::LoadMap("a.otbm".to_owned())
        );
        assert_eq!(
            app.on_event_loop_enter(false, true),
            EventLoopAction::Nothing
        );

        let mut app = Application::default();
        app.finish_init();
        assert_eq!(
            app.on_event_loop_enter(false, true),
            EventLoopAction::NewMapClearChanges
        );
        let mut app = Application::default();
        app.finish_init();
        assert_eq!(
            app.on_event_loop_enter(true, true),
            EventLoopAction::Nothing
        );
        assert_eq!(
            Application::mac_open_files(&["a.otbm".to_owned(), "b.otbm".to_owned()]),
            Some("a.otbm")
        );
        assert_eq!(Application::on_exit_code(), 1);
    }

    #[test]
    fn crash_recovery_marker_round_trip() {
        let dir = std::env::temp_dir().join(format!("rme-crash-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let marker = dir.join(".saving.txt");
        let backup = dir.join("map.otbm~");
        let target = dir.join("map.otbm");
        std::fs::write(&backup, b"recovered").expect("backup");
        std::fs::write(&target, b"partial").expect("target");
        std::fs::write(&marker, format!("{}\n\n\n\n", backup.display())).expect("marker");

        let recovery = take_crash_marker(&marker).expect("prompt due");
        assert!(!marker.exists(), "marker always removed");
        assert!(recovery.prompt_text().contains("CRASHED WHILE SAVING"));
        assert_eq!(recovery.recover_targets().len(), 1);
        let recovered = recovery.perform_recovery();
        assert_eq!(recovered, target);
        assert_eq!(std::fs::read(&target).expect("read"), b"recovered");

        // Empty OTBM line: marker consumed, no prompt.
        std::fs::write(&marker, "\n\n\n\n").expect("marker");
        assert_eq!(take_crash_marker(&marker), None);
        assert!(!marker.exists());
        assert_eq!(take_crash_marker(&marker), None);

        // `getline` keeps the `\r` of a CRLF marker in the path,
        // and the target cuts one byte, not one char.
        let crlf = CrashRecovery::parse("map.otbm~\r\nhouse.xml~\r\n");
        assert_eq!(crlf.backup_otbm, "map.otbm~\r");
        assert_eq!(crlf.recover_targets()[0].1, "map.otbm~");
        let multibyte = CrashRecovery {
            backup_otbm: "mapé".to_owned(),
            ..CrashRecovery::default()
        };
        assert_eq!(multibyte.recover_targets()[0].1, "map\u{fffd}");

        // A directory at the marker path is not a marker, and a
        // non-UTF-8 backup line still prompts (lossy).
        assert_eq!(take_crash_marker(&dir), None);
        std::fs::write(&marker, b"map\xff.otbm~\n\n\n\n").expect("marker");
        let recovery = take_crash_marker(&marker).expect("prompt due");
        assert!(recovery.backup_otbm.contains('\u{fffd}'));
        assert!(!marker.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn startup_log_lines_frame_title_and_update_notice_edges() {
        assert_eq!(STARTUP_LOG_LINES.len(), 5);
        assert!(STARTUP_LOG_LINES[0].starts_with("This is free software"));
        assert_eq!(STARTUP_LOG_LINES[4], "Application started sucessfull!\n");
        assert_eq!(main_frame_title(None), "Canary's Map Editor");
        assert_eq!(main_frame_title(Some("")), "Canary's Map Editor");
        assert_eq!(
            main_frame_title(Some("canary.otbm*")),
            "canary.otbm* - Canary's Map Editor"
        );
        // Empty version and empty URL still parse; only the
        // literal `yes` and both colons matter.
        assert_eq!(
            parse_update_notice("yes::"),
            Some((String::new(), String::new()))
        );
        assert_eq!(
            parse_update_notice("yes:4.1:"),
            Some(("4.1".to_owned(), String::new()))
        );
        assert_eq!(parse_update_notice("yes"), None);
        assert_eq!(parse_update_notice(":4.1:url"), None);
    }

    #[test]
    fn query_save_state_machine() {
        let base = QuerySaveInput {
            editor_open: true,
            check_tileset: true,
            tileset_result: Some(true),
            live: LiveKind::None,
            live_answer: None,
            should_save: true,
            map_name: "canary.otbm".to_owned(),
            map_has_file: true,
            save_answer: None,
            save_as_chosen: None,
            doclose: true,
        };
        assert_eq!(
            do_query_save(&base),
            QuerySave::AskSave("canary.otbm".to_owned())
        );
        let yes = QuerySaveInput {
            save_answer: Some(DialogAnswer::Yes),
            ..base.clone()
        };
        assert_eq!(do_query_save(&yes), QuerySave::SaveExisting);
        let cancel = QuerySaveInput {
            save_answer: Some(DialogAnswer::Cancel),
            ..base.clone()
        };
        assert_eq!(do_query_save(&cancel), QuerySave::Done(false));
        let no = QuerySaveInput {
            save_answer: Some(DialogAnswer::No),
            ..base.clone()
        };
        assert_eq!(do_query_save(&no), QuerySave::CloseEditor);
        let untitled = QuerySaveInput {
            map_has_file: false,
            save_answer: Some(DialogAnswer::Yes),
            ..base.clone()
        };
        assert_eq!(do_query_save(&untitled), QuerySave::SaveAs);
        let save_as_cancelled = QuerySaveInput {
            save_as_chosen: Some(false),
            ..untitled.clone()
        };
        assert_eq!(do_query_save(&save_as_cancelled), QuerySave::Done(false));

        // Tileset gate comes first; live asks before saving.
        let tileset = QuerySaveInput {
            tileset_result: None,
            ..base.clone()
        };
        assert_eq!(do_query_save(&tileset), QuerySave::AskTileset);
        let live = QuerySaveInput {
            live: LiveKind::Server,
            ..base.clone()
        };
        assert_eq!(do_query_save(&live), QuerySave::AskShutdown);
        let live_yes = QuerySaveInput {
            live_answer: Some(DialogAnswer::Yes),
            ..live.clone()
        };
        assert_eq!(do_query_save(&live_yes), QuerySave::CloseLiveAndRetry);
        let closed = QuerySaveInput {
            editor_open: false,
            ..base
        };
        assert_eq!(do_query_save(&closed), QuerySave::Done(true));
    }

    #[test]
    fn query_close_and_tileset() {
        assert_eq!(do_query_close(None, None), QueryClose::Proceed);
        assert_eq!(do_query_close(Some(false), None), QueryClose::Proceed);
        assert_eq!(
            do_query_close(Some(true), None),
            QueryClose::AskMustCloseServer
        );
        assert_eq!(
            do_query_close(Some(true), Some(DialogAnswer::Ok)),
            QueryClose::CloseLiveAndProceed
        );
        assert_eq!(
            do_query_close(Some(true), Some(DialogAnswer::Cancel)),
            QueryClose::Abort
        );

        assert_eq!(
            do_query_save_tileset(false, None, None),
            QuerySaveTileset::Proceed
        );
        assert_eq!(
            do_query_save_tileset(true, None, None),
            QuerySaveTileset::AskExportTileset
        );
        assert_eq!(
            do_query_save_tileset(true, Some(DialogAnswer::No), None),
            QuerySaveTileset::Proceed
        );
        assert_eq!(
            do_query_save_tileset(true, Some(DialogAnswer::Yes), None),
            QuerySaveTileset::OpenExportDialog
        );
        assert_eq!(
            do_query_save_tileset(true, Some(DialogAnswer::Yes), Some(true)),
            QuerySaveTileset::Abort
        );
    }

    #[test]
    fn exit_prompts_dedupe_shared_maps() {
        let tabs = [Some(1), Some(1), None, Some(2), Some(3)];
        let changed = [true, true, true, false, true];
        assert_eq!(exit_prompt_tabs(&tabs, &changed), vec![0, 4]);
        assert_eq!(
            missing_creatures_text("Missing Monsters", &["rat".to_owned()]),
            Some("Missing Monsters:\nrat".to_owned())
        );
        assert_eq!(missing_creatures_text("Missing NPCs", &[]), None);
        assert_eq!(
            import_creatures_plan(false, false, true, true),
            vec![CreatureLoadStep::RefreshPalettes]
        );
        assert_eq!(import_creatures_plan(true, false, false, true).len(), 6);
        assert_eq!(
            parse_update_notice("yes:4.1:https://example.invalid/a:b"),
            Some(("4.1".to_owned(), "https://example.invalid/a:b".to_owned()))
        );
        assert_eq!(parse_update_notice("no:4.1:url"), None);
        assert_eq!(parse_update_notice("yes:4.1"), None);
    }

    fn map_tab(window: u64, editor: u64, unique: bool, changed: bool) -> EditorTab {
        EditorTab::new(
            window,
            format!("map{window}"),
            TabKind::Map {
                editor_id: editor,
                map_id: Some(editor),
                unique_reference: unique,
                live: false,
                has_changes: changed,
            },
        )
    }

    #[test]
    fn tabbook_bookkeeping_and_cycle() {
        let mut book = MapTabbook::default();
        assert_eq!(book.current_tab(), None);
        book.cycle_tab(true); // no pages: no divide-by-zero
        book.add_tab(map_tab(1, 10, true, false), true);
        book.add_tab(map_tab(2, 10, false, true), false);
        book.add_tab(
            EditorTab::new(3, "Live Log", TabKind::LiveLog { connected: true }),
            false,
        );
        assert_eq!(book.tab_count(), 3);
        assert_eq!(book.selection(), 0);
        assert_eq!(book.tab_index(2), 1);
        assert_eq!(book.tab_index(99), -1);
        book.cycle_tab(true);
        assert_eq!(book.selection(), 1);
        book.cycle_tab(false);
        book.cycle_tab(false);
        assert_eq!(book.selection(), 2, "wraps backwards");
        book.set_tab_label(0, "canary.otbm*");
        assert_eq!(book.tab(0).expect("tab").title, "canary.otbm*");
        book.on_switch_editor_mode(SELECTION_MODE);
        assert!(book
            .tabs
            .iter()
            .all(|tab| tab.editor_mode == SELECTION_MODE));
        book.delete_tab(2);
        assert_eq!(book.selection(), 1);
        assert_eq!(book.current_page(), Some(2));

        // Drag-reorder: the selection follows its page, dragged
        // or crossed; same-index and out-of-range moves no-op.
        book.add_tab(map_tab(4, 20, true, false), false);
        assert!(book.move_tab(0, 2));
        assert_eq!(
            (0..3)
                .map(|i| book.tab(i).unwrap().window_id)
                .collect::<Vec<_>>(),
            vec![2, 4, 1]
        );
        assert_eq!(book.selection(), 0, "crossed selection shifts");
        assert_eq!(book.current_page(), Some(2));
        assert!(book.move_tab(0, 1));
        assert_eq!(book.selection(), 1, "dragged selection follows");
        assert!(!book.move_tab(1, 1));
        assert!(!book.move_tab(1, 3));
        assert!(!book.move_tab(9, 0));
        assert_eq!(moved_tab_index(2, 2, 0), 0);
        assert_eq!(moved_tab_index(0, 2, 0), 1);
        assert_eq!(moved_tab_index(1, 0, 2), 0);

        // Deleting a page before the selection keeps the same
        // page selected; deleting the selected page selects
        // the next, clamped at the end.
        let mut book = MapTabbook::default();
        for window in 1..=4 {
            book.add_tab(map_tab(window, window * 10, true, false), window == 1);
        }
        book.set_focused_tab(2);
        book.delete_tab(0);
        assert_eq!(book.selection(), 1);
        assert_eq!(book.current_page(), Some(3), "same page stays selected");
        book.delete_tab(1);
        assert_eq!(book.current_page(), Some(4), "next page selected");
        book.delete_tab(1);
        assert_eq!(book.current_page(), Some(2), "clamped to the last page");
        book.delete_tab(0);
        assert_eq!(book.selection(), -1);
        assert_eq!(book.current_page(), None);

        // Without a notebook every wrapper is inert (the
        // original dereferences null in several of them) and
        // the count/index/selection getters return 0.
        let mut empty = MapTabbook::without_notebook();
        empty.add_tab(map_tab(1, 10, true, false), true);
        empty.set_focused_tab(0);
        empty.on_switch_editor_mode(SELECTION_MODE);
        empty.cycle_tab(true);
        assert_eq!(empty.tab_count(), 0);
        assert_eq!(empty.selection(), 0, "null-notebook quirk");
        assert_eq!(empty.tab_index(1), 0);
        assert_eq!(empty.current_tab(), None);
    }

    #[test]
    fn page_close_and_changed_decisions() {
        let mut book = MapTabbook::default();
        book.add_tab(map_tab(1, 10, true, true), true);
        book.add_tab(map_tab(2, 10, false, true), false);
        book.add_tab(map_tab(3, 20, true, false), false);
        book.add_tab(
            EditorTab::new(4, "Live Log", TabKind::LiveLog { connected: true }),
            false,
        );
        // Unique + changed asks; veto keeps the tab.
        assert_eq!(book.on_page_close(0, None), PageClose::AskQuerySave);
        assert_eq!(book.on_page_close(0, Some(false)), PageClose::Veto);
        assert_eq!(
            book.on_page_close(0, Some(true)),
            PageClose::Allow { refresh: true }
        );
        // Shared reference closes silently; unchanged unique
        // refreshes; connected live tab is never vetoed (the
        // original returns before that check).
        assert_eq!(
            book.on_page_close(1, None),
            PageClose::Allow { refresh: false }
        );
        assert_eq!(
            book.on_page_close(2, None),
            PageClose::Allow { refresh: true }
        );
        assert_eq!(
            book.on_page_close(3, None),
            PageClose::Allow { refresh: false }
        );

        // Same editor: no palette refresh, both visibility checks.
        let changed = book.on_page_changed(0, 1);
        assert_eq!(changed.refresh_palettes, None);
        assert_eq!(changed.visibility_checks, vec![0, 1]);
        // Different editor: refresh with the new map + menus.
        let changed = book.on_page_changed(1, 2);
        assert_eq!(changed.refresh_palettes, Some(Some(20)));
        assert!(changed.update_menus);
        // To a non-map tab: refresh with a null map.
        let changed = book.on_page_changed(2, 3);
        assert_eq!(changed.refresh_palettes, Some(None));
        assert_eq!(changed.visibility_checks, vec![2]);
    }

    #[test]
    fn map_tab_reference_counting() {
        let first = MapTabReference::new(10, true);
        assert!(first.is_unique_reference());
        let second = first.duplicate();
        assert!(!first.is_unique_reference());
        assert!(first.has_same_reference(&second));
        assert!(first.visibility_check(Some(&second)));
        assert!(!first.visibility_check(None));
        assert_eq!(MapTabReference::title("canary.otbm", true), "canary.otbm*");
        assert_eq!(MapTabReference::title("canary.otbm", false), "canary.otbm");
        assert_eq!(
            MapTabReference::on_switch_editor_mode(DRAWING_MODE),
            (EditorSprite::DrawingGem, false)
        );
        assert_eq!(
            MapTabReference::on_switch_editor_mode(SELECTION_MODE),
            (EditorSprite::SelectionGem, true)
        );
        // A mode outside the enum: selection gem, drawing canvas.
        assert_eq!(
            MapTabReference::on_switch_editor_mode(99),
            (EditorSprite::SelectionGem, false)
        );
        assert_eq!(second.close(), None, "not the last owner");
        let last = first.close().expect("last owner");
        assert!(last.close_live_server);
        assert!(last.delete_editor_async);

        let mut view = MapTabView::new(MapTabReference::new(11, false));
        view.fit_to_map(1024, 1024);
        assert_eq!(view.screen_center, (512, 512));
        view.screen_center = (1000, 1000);
        view.floor = 5;
        view.zoom_divisor = 2.0;
        let copy = view.duplicate(1024, 1024);
        assert_eq!(copy.screen_center, (1000, 1000));
        assert_eq!(copy.floor, 5);
        // The new canvas resets the zoom and remembers the
        // FitToMap centre as its previous position.
        assert_eq!(copy.zoom_divisor, 1.0);
        assert_eq!(copy.previous_center, Some((512, 512, 7)));
        assert_eq!(copy.reference.owner_count(), 2);
    }

    #[test]
    fn editor_mode_switching_and_secondary_map() {
        // Starts in selection mode with the selection gem.
        let mut state = EditorModeState::default();
        assert!(state.is_selection_mode());
        assert_eq!(state.gem_sprite(), EditorSprite::SelectionGem);
        assert_eq!(state.set_selection_mode(false), None, "no-op in own mode");

        // Drawing with a plain brush clears selections, no
        // secondary map, drawing gem.
        let switch = state.switch_mode(false);
        assert_eq!(
            switch,
            ModeSwitch {
                mode: DRAWING_MODE,
                clear_selections: true,
                secondary_map: SecondaryMap::None,
            }
        );
        assert_eq!(state.gem_sprite(), EditorSprite::DrawingGem);
        assert_eq!(state.set_drawing_mode(true), None, "no-op in own mode");

        // Back to selection, then drawing with a doodad brush
        // shows its preview buffer; selection drops it again.
        assert!(!state.switch_mode(true).clear_selections);
        assert_eq!(
            state.switch_mode(true).secondary_map,
            SecondaryMap::DoodadBuffer
        );
        assert_eq!(state.switch_mode(true).secondary_map, SecondaryMap::None);

        // Pasting needs an editor and owns the secondary map;
        // switching to drawing ends the paste and clears the
        // secondary map even for a doodad brush (the broadcast
        // runs after the buffer is installed).
        state.start_pasting(false);
        assert!(!state.is_pasting());
        state.start_pasting(true);
        assert!(state.is_pasting());
        assert_eq!(state.secondary_map(), SecondaryMap::CopyBuffer);
        let switch = state.switch_mode(true);
        assert!(switch.clear_selections);
        assert_eq!(switch.secondary_map, SecondaryMap::None);
        assert!(!state.is_pasting());

        // Ending a paste that never started keeps a doodad
        // buffer; a real paste end clears it.
        state.switch_mode(true);
        state.switch_mode(true);
        assert_eq!(state.secondary_map(), SecondaryMap::DoodadBuffer);
        state.end_pasting();
        assert_eq!(state.secondary_map(), SecondaryMap::DoodadBuffer);
    }

    #[test]
    fn brush_selection_tracks_previous_like_select_brush_internal() {
        let mut brushes = BrushSelection::<&str>::default();
        assert_eq!(brushes.current(), None);
        assert_eq!(brushes.previous(), None);

        // The first brush has no previous (B is a no-op), and
        // reselecting it does not invent one.
        assert!(brushes.select(Some("grass")));
        assert_eq!(brushes.current(), Some(&"grass"));
        assert_eq!(brushes.previous(), None);
        assert!(brushes.select(Some("grass")));
        assert_eq!(brushes.previous(), None);

        // A different brush pushes the old current into
        // previous; reselecting previous (B) toggles back and
        // forth through the same path.
        assert!(brushes.select(Some("earth")));
        assert_eq!(brushes.previous(), Some(&"grass"));
        let previous = *brushes.previous().expect("previous set");
        assert!(brushes.select(Some(previous)));
        assert_eq!(brushes.current(), Some(&"grass"));
        assert_eq!(brushes.previous(), Some(&"earth"));

        // Selecting nothing clears current but keeps previous,
        // and the next real brush overwrites previous with the
        // null current, as the original pointer assignment does.
        assert!(!brushes.select(None));
        assert_eq!(brushes.current(), None);
        assert_eq!(brushes.previous(), Some(&"earth"));
        assert!(brushes.select(Some("sand")));
        assert_eq!(brushes.previous(), None);

        // unloadMapWindow drops both.
        assert!(brushes.select(Some("grass")));
        brushes.clear();
        assert_eq!(brushes.current(), None);
        assert_eq!(brushes.previous(), None);
    }

    #[test]
    fn numeric_hotkeys_roundtrip_through_the_setting_string() {
        use crate::Position;

        // The shipped default is ten unassigned slots.
        let default = "none:{}\n".repeat(10);
        let hotkeys = NumericHotkeys::from_setting(&default);
        assert_eq!(hotkeys.to_setting(), default);
        assert_eq!(hotkeys.get(0), &NumericHotkey::None);

        let mut hotkeys = NumericHotkeys::default();
        hotkeys.set(1, NumericHotkey::Brush("grass".to_owned()));
        hotkeys.set(2, NumericHotkey::Position(Position::new(1000, 1000, 7)));
        hotkeys.set(3, NumericHotkey::Brush("4526 - grass".to_owned()));
        let text = hotkeys.to_setting();
        assert!(text.starts_with("none:{}\nbrush:{grass}\npos:{1000:1000:7}\n"));
        assert_eq!(NumericHotkeys::from_setting(&text), hotkeys);

        // Original quirks: a brush name with a brace serialises
        // to an empty line (which loads back unassigned), the
        // character after the colon is skipped whatever it is,
        // unknown types and malformed positions stay
        // unassigned, whitespace around the position tokens is
        // stream-skipped, and lines past the tenth are dropped
        // instead of writing out of bounds.
        let mut braced = NumericHotkeys::default();
        braced.set(0, NumericHotkey::Brush("a{b".to_owned()));
        assert!(braced.to_setting().starts_with('\n'));
        let loaded = NumericHotkeys::from_setting(
            "brush:Xgrass}\npos:{ 10 : -20 : 7 } trailing\nbogus:{x}\npos:{1:2}\nnone:{}\n",
        );
        assert_eq!(loaded.get(0), &NumericHotkey::Brush("grass".to_owned()));
        assert_eq!(
            loaded.get(1),
            &NumericHotkey::Position(Position::new(10, -20, 7))
        );
        assert_eq!(loaded.get(2), &NumericHotkey::None);
        assert_eq!(loaded.get(3), &NumericHotkey::None);
        let extra = NumericHotkeys::from_setting(&"brush:{x}\n".repeat(12));
        assert_eq!(extra.get(9), &NumericHotkey::Brush("x".to_owned()));
        assert_eq!(extra.to_setting().lines().count(), 10);
    }

    #[test]
    fn gui_list_popup_and_recent_position_helpers() {
        use crate::Position;
        // ListDialog splits entries at newlines, trailing
        // newline yields a final empty row, empty list is empty.
        assert_eq!(
            list_dialog_lines(&["a\nb".to_owned(), "c\n".to_owned(), String::new()]),
            vec!["a", "b", "c", "", ""]
        );
        assert!(list_dialog_lines(&[]).is_empty());
        // PopupDialog: empty text shows nothing.
        assert!(!popup_dialog_shows(""));
        assert!(popup_dialog_shows("Error!"));
        // Recent-edited position roundtrip, stream quirks.
        assert_eq!(format_position_setting(Position::new(33, 44, 6)), "33:44:6");
        assert_eq!(
            parse_position_setting(" 33 : 44 : 6 trailing"),
            Some(Position::new(33, 44, 6))
        );
        assert_eq!(parse_position_setting(""), None);
        assert_eq!(parse_position_setting("1:2"), None);
    }

    #[test]
    fn canvas_z_dispatch_and_variation_steps() {
        // 'z': selection mode rotates the selection even with
        // a raw brush held, drawing mode rotates a raw brush,
        // anything else shifts the variation. 'x' has no
        // dispatch at all (always the variation step below).
        assert_eq!(
            canvas_z_action(true, true),
            CanvasZAction::RotateSelectedItems
        );
        assert_eq!(
            canvas_z_action(true, false),
            CanvasZAction::RotateSelectedItems
        );
        assert_eq!(
            canvas_z_action(false, true),
            CanvasZAction::RotateCurrentRawBrush
        );
        assert_eq!(canvas_z_action(false, false), CanvasZAction::ShiftVariation);

        // Doodad with three alternatives: x steps up and wraps
        // at the maximum, z steps down and wraps below 0 to
        // maximum - 1; a variation clamped onto the maximum
        // itself steps down without wrapping, and x from
        // there wraps to 0.
        assert_eq!(brush_variation_after_x(0, Some(3), true), 1);
        assert_eq!(brush_variation_after_x(2, Some(3), true), 0);
        assert_eq!(brush_variation_after_x(3, Some(3), true), 0);
        assert_eq!(brush_variation_after_z(2, Some(3), true), 1);
        assert_eq!(brush_variation_after_z(0, Some(3), true), 2);
        assert_eq!(brush_variation_after_z(3, Some(3), true), 2);

        // One alternative (or none): both keys stay at 0, as
        // the computed value equals the current one and
        // SetBrushVariation no-ops.
        assert_eq!(brush_variation_after_x(0, Some(1), true), 0);
        assert_eq!(brush_variation_after_z(0, Some(1), true), 0);
        assert_eq!(brush_variation_after_x(0, Some(0), true), 0);
        assert_eq!(brush_variation_after_z(0, Some(0), true), 0);

        // Non-doodad brush (max variation 0) and no brush: the
        // setter gate keeps whatever variation is current,
        // even a leftover nonzero one.
        assert_eq!(brush_variation_after_x(0, Some(0), false), 0);
        assert_eq!(brush_variation_after_z(0, Some(0), false), 0);
        assert_eq!(brush_variation_after_x(2, Some(0), false), 2);
        assert_eq!(brush_variation_after_z(2, None, false), 2);
        assert_eq!(brush_variation_after_x(0, None, false), 0);
        assert_eq!(brush_variation_after_z(0, None, false), 0);
    }

    #[test]
    fn canvas_size_floor_scroll_and_zoom_keys() {
        // The brush-size ladder and its intermediate snaps,
        // both directions; the ends stay without wrap and
        // wrap only when asked (no canvas caller does).
        let ladder = [0, 1, 2, 4, 6, 8, 11];
        for pair in ladder.windows(2) {
            assert_eq!(brush_size_after_increase(pair[0], false), pair[1]);
            assert_eq!(brush_size_after_decrease(pair[1], false), pair[0]);
        }
        for (from, up, down) in [(3, 4, 1), (5, 6, 2), (7, 8, 4), (9, 11, 6), (10, 11, 6)] {
            assert_eq!(brush_size_after_increase(from, false), up);
            assert_eq!(brush_size_after_decrease(from, false), down);
        }
        assert_eq!(brush_size_after_increase(11, false), 11);
        assert_eq!(brush_size_after_increase(11, true), 0);
        assert_eq!(brush_size_after_decrease(0, false), 0);
        assert_eq!(brush_size_after_decrease(0, true), 11);
        // The switch defaults: increase leaves out-of-ladder
        // sizes alone (or wraps), decrease drops them to 8.
        assert_eq!(brush_size_after_increase(12, false), 12);
        assert_eq!(brush_size_after_increase(-1, false), -1);
        assert_eq!(brush_size_after_increase(12, true), 0);
        assert_eq!(brush_size_after_decrease(12, false), 8);
        assert_eq!(brush_size_after_decrease(-1, false), 8);

        // Floor keys reject out-of-range targets outright.
        assert_eq!(floor_after_change(7, -1), 6);
        assert_eq!(floor_after_change(7, 1), 8);
        assert_eq!(floor_after_change(0, -1), 0);
        assert_eq!(floor_after_change(15, 1), 15);

        // Arrow scroll: 1 tile at exactly 100%, 3 * zoom
        // otherwise, 10 * zoom with Ctrl (Ctrl wins over the
        // 100% case too).
        assert_eq!(canvas_arrow_scroll_tiles(false, 1.0), 1.0);
        assert_eq!(canvas_arrow_scroll_tiles(false, 2.0), 6.0);
        assert_eq!(canvas_arrow_scroll_tiles(false, 0.5), 1.5);
        assert_eq!(canvas_arrow_scroll_tiles(true, 1.0), 10.0);
        assert_eq!(canvas_arrow_scroll_tiles(true, 2.0), 20.0);

        // Numpad zoom: '*' subtracts (in), '/' adds (out),
        // each clamping only its own bound.
        assert!((zoom_after_numpad_key(1.0, true) - 0.7).abs() < 1e-9);
        assert!((zoom_after_numpad_key(1.0, false) - 1.3).abs() < 1e-9);
        assert_eq!(zoom_after_numpad_key(0.2, true), 0.125);
        assert_eq!(zoom_after_numpad_key(24.9, false), 25.0);
        assert!((zoom_after_numpad_key(30.0, true) - 29.7).abs() < 1e-9);
        assert!((zoom_after_numpad_key(0.1, false) - 0.4).abs() < 1e-9);
    }

    #[test]
    fn canvas_wheel_left_click_and_camera_click_dispatch() {
        // Ctrl+wheel: negative rotation a floor up, positive
        // (and zero, through the always-true accumulator
        // condition) a floor down; Ctrl wins over Alt.
        assert_eq!(
            canvas_wheel_action(true, false, -120.0, 1.0, 1.4),
            CanvasWheelAction::ChangeFloor(-1)
        );
        assert_eq!(
            canvas_wheel_action(true, true, 120.0, 1.0, 1.4),
            CanvasWheelAction::ChangeFloor(1)
        );
        assert_eq!(
            canvas_wheel_action(true, false, 0.0, 1.0, 1.4),
            CanvasWheelAction::ChangeFloor(1)
        );
        // Alt+wheel: rolling down increases the brush size,
        // rolling up (or a zero event) decreases it.
        assert_eq!(
            canvas_wheel_action(false, true, -120.0, 1.0, 1.4),
            CanvasWheelAction::IncreaseBrushSize
        );
        assert_eq!(
            canvas_wheel_action(false, true, 120.0, 1.0, 1.4),
            CanvasWheelAction::DecreaseBrushSize
        );
        assert_eq!(
            canvas_wheel_action(false, true, 0.0, 1.0, 1.4),
            CanvasWheelAction::DecreaseBrushSize
        );
        // Plain wheel: one notch up at the default
        // ZOOM_SPEED 1.4 moves the divisor by -120*1.4/640,
        // down by the same the other way; both bounds clamp.
        let CanvasWheelAction::Zoom(up) = canvas_wheel_action(false, false, 120.0, 1.0, 1.4) else {
            panic!("plain wheel zooms");
        };
        assert!((up - (1.0 - 0.2625)).abs() < 1e-9, "{up}");
        let CanvasWheelAction::Zoom(down) = canvas_wheel_action(false, false, -120.0, 1.0, 1.4)
        else {
            panic!("plain wheel zooms");
        };
        assert!((down - (1.0 + 0.2625)).abs() < 1e-9, "{down}");
        assert_eq!(
            canvas_wheel_action(false, false, 120.0, 0.2, 1.4),
            CanvasWheelAction::Zoom(0.125)
        );
        assert_eq!(
            canvas_wheel_action(false, false, -120.0, 24.9, 1.4),
            CanvasWheelAction::Zoom(25.0)
        );

        // Left click: Ctrl+Alt is Select RAW, Alt alone the
        // camera, Ctrl alone (undraw / entity toggle) and
        // plain clicks are normal.
        assert_eq!(
            canvas_left_click_action(true, true),
            CanvasLeftClickAction::SelectRawBrush
        );
        assert_eq!(
            canvas_left_click_action(false, true),
            CanvasLeftClickAction::Camera
        );
        assert_eq!(
            canvas_left_click_action(true, false),
            CanvasLeftClickAction::Normal
        );
        assert_eq!(
            canvas_left_click_action(false, false),
            CanvasLeftClickAction::Normal
        );

        // Camera release: strictly within 3 px on both axes
        // is a click; exactly 3 px, or Ctrl held, is not.
        assert!(camera_release_is_click(false, 100.0, 50.0, 102.0, 48.0));
        assert!(camera_release_is_click(false, 100.0, 50.0, 100.0, 50.0));
        assert!(!camera_release_is_click(false, 100.0, 50.0, 103.0, 50.0));
        assert!(!camera_release_is_click(false, 100.0, 50.0, 100.0, 47.0));
        assert!(!camera_release_is_click(true, 100.0, 50.0, 100.0, 50.0));
    }

    #[test]
    fn dispatch_menu_shortcut_table_and_fallback() {
        use rme_data::{Hotkey, HotkeyKey, NamedHotkeyKey};
        let bindings: Vec<(Hotkey, String)> = [
            ("Ctrl+Z", "SAVE"),
            ("Ctrl+N", "NEW"),
            ("Ctrl+Delete", "CLOSE"),
            ("F13", "ABOUT"),
            ("Shift+F13", "GOTO_WEBSITE"),
            ("D", "SELECT_DOODAD"),
            ("G", "GHOST_ITEMS"),
            ("Shift+Q", "SHOW_SHADE"),
            ("Ctrl++", "ZOOM_IN"),
            ("Ctrl+Shift+N", "NEW_VIEW"),
            ("Ctrl+N", "OPEN"),
        ]
        .into_iter()
        .map(|(text, action)| (Hotkey::parse(text).unwrap(), action.to_owned()))
        .collect();
        let dispatch = |key, ctrl, alt, shift, enabled: &dyn Fn(&str) -> bool| {
            dispatch_menu_shortcut(key, ctrl, alt, shift, &bindings, enabled)
                .map(|d| (d.action.to_owned(), d.hardcoded))
        };
        let all = |_: &str| true;
        let none = |_: &str| false;
        // Hardcoded table wins over a remapped menubar.xml and
        // fires while disabled; Alt is ignored in its branches.
        assert_eq!(
            dispatch(HotkeyKey::Char('Z'), true, false, false, &all),
            Some(("UNDO".into(), true))
        );
        assert_eq!(
            dispatch(HotkeyKey::Char('a'), false, true, false, &none),
            Some(("AUTOMAGIC".into(), true))
        );
        assert_eq!(
            dispatch(HotkeyKey::Char('Z'), true, true, true, &none),
            Some(("REDO".into(), true))
        );
        assert_eq!(
            dispatch(HotkeyKey::Char('='), true, false, false, &none),
            Some(("ZOOM_IN".into(), true))
        );
        // Plain/Shift-only custom bindings never dispatch from
        // the canvas: D/G/Q fall through to the canvas switch.
        assert_eq!(
            dispatch(HotkeyKey::Char('D'), false, false, false, &all),
            None
        );
        assert_eq!(
            dispatch(HotkeyKey::Char('G'), false, false, false, &all),
            None
        );
        assert_eq!(
            dispatch(HotkeyKey::Char('Q'), false, false, true, &all),
            None
        );
        // Ctrl+Shift outside the table goes to the fallback
        // with both flags, not to the Ctrl branch.
        assert_eq!(
            dispatch(HotkeyKey::Char('N'), true, false, true, &all),
            Some(("NEW_VIEW".into(), false))
        );
        // Fallback: exact flags, enabled only, menu order — a
        // disabled first Ctrl+N yields to the enabled second.
        assert_eq!(
            dispatch(HotkeyKey::Char('N'), true, false, false, &all),
            Some(("NEW".into(), false))
        );
        assert_eq!(
            dispatch(HotkeyKey::Char('N'), true, false, false, &|a| a != "NEW"),
            Some(("OPEN".into(), false))
        );
        assert_eq!(
            dispatch(HotkeyKey::Char('N'), true, false, false, &none),
            None
        );
        // Named and F13+ keys dispatch through the fallback;
        // Shift+Delete does not (no Ctrl/Alt, not a function
        // key), so the canvas Delete case still sees it.
        assert_eq!(
            dispatch(
                HotkeyKey::Named(NamedHotkeyKey::Delete),
                true,
                false,
                false,
                &all
            ),
            Some(("CLOSE".into(), false))
        );
        assert_eq!(
            dispatch(
                HotkeyKey::Named(NamedHotkeyKey::Delete),
                false,
                false,
                true,
                &all
            ),
            None
        );
        assert_eq!(
            dispatch(HotkeyKey::Function(13), false, false, false, &all),
            Some(("ABOUT".into(), false))
        );
        assert_eq!(
            dispatch(HotkeyKey::Function(13), false, false, true, &all),
            Some(("GOTO_WEBSITE".into(), false))
        );
        // `Ctrl++` in menubar.xml is the '+' key code with
        // Ctrl only: Ctrl+Shift+= (the '+' key) does not match
        // it, and Ctrl+= took the hardcoded path above.
        assert_eq!(
            dispatch(HotkeyKey::Char('+'), true, false, true, &all),
            None
        );
        // Numpad '+' (WXK_NUMPAD_ADD) is not the '+' key code.
        assert_eq!(dispatch(HotkeyKey::Plus, true, false, false, &all), None);
    }

    #[test]
    fn key_focus_owner_routes_canvas_and_frame_keys() {
        use rme_data::{Hotkey, HotkeyKey};
        // Canvas and the forwarding controls reach
        // MapCanvas::OnKeyDown; the MapTab-forwarding lists
        // and panels, other controls and text do not, and
        // only the non-text ones keep the frame accelerator.
        for owner in [
            KeyFocusOwner::Canvas,
            KeyFocusOwner::BrushButton,
            KeyFocusOwner::BrushIconBox,
            KeyFocusOwner::MapScrollBar,
        ] {
            assert!(owner.canvas_keys_reach(), "{owner:?}");
            assert!(!owner.frame_accelerator_applies(), "{owner:?}");
        }
        for owner in [
            KeyFocusOwner::BrushListBox,
            KeyFocusOwner::MonsterListBox,
            KeyFocusOwner::PaletteWindow,
            KeyFocusOwner::Minimap,
            KeyFocusOwner::OtherControl,
        ] {
            assert!(!owner.canvas_keys_reach(), "{owner:?}");
            assert!(owner.frame_accelerator_applies(), "{owner:?}");
        }
        assert!(!KeyFocusOwner::TextControl.canvas_keys_reach());
        assert!(!KeyFocusOwner::TextControl.frame_accelerator_applies());
        // Floating AUI panes are separate top-level frames
        // without the main frame's accelerator table: the
        // MapTab-forwarding lists/panels and other controls
        // there reach neither the canvas nor a menubar
        // binding, while the canvas-forwarding controls
        // (no floating variant) keep reaching the canvas.
        for owner in [
            KeyFocusOwner::FloatingBrushListBox,
            KeyFocusOwner::FloatingMonsterListBox,
            KeyFocusOwner::FloatingPaletteWindow,
            KeyFocusOwner::FloatingMinimap,
            KeyFocusOwner::FloatingOtherControl,
            KeyFocusOwner::FloatingTextControl,
        ] {
            assert!(!owner.canvas_keys_reach(), "{owner:?}");
            assert!(!owner.frame_accelerator_applies(), "{owner:?}");
            assert!(owner.in_floating_pane(), "{owner:?}");
        }
        for owner in [
            KeyFocusOwner::Canvas,
            KeyFocusOwner::BrushButton,
            KeyFocusOwner::BrushIconBox,
            KeyFocusOwner::BrushListBox,
            KeyFocusOwner::PaletteWindow,
            KeyFocusOwner::Minimap,
            KeyFocusOwner::OtherControl,
            KeyFocusOwner::TextControl,
            KeyFocusOwner::ModalTextControl,
        ] {
            assert!(!owner.in_floating_pane(), "{owner:?}");
        }
        // Only a main-window text entry lets the non-typing
        // frame accelerators through; a floating pane's or
        // a modal dialog's field is in a separate top-level
        // window without the main frame's table. Where the
        // GUI found the field decides the owner: a modal
        // stand-in panel wins over the main layer it is
        // drawn in, a recorded floating layer over the
        // generic above-main-window modal reading.
        assert!(KeyFocusOwner::TextControl.text_accelerator_applies());
        assert!(!KeyFocusOwner::FloatingTextControl.text_accelerator_applies());
        assert!(!KeyFocusOwner::ModalTextControl.text_accelerator_applies());
        assert!(!KeyFocusOwner::Canvas.text_accelerator_applies());
        assert_eq!(
            text_focus_owner(true, false, false),
            KeyFocusOwner::TextControl
        );
        assert_eq!(
            text_focus_owner(true, false, true),
            KeyFocusOwner::ModalTextControl
        );
        assert_eq!(
            text_focus_owner(false, true, false),
            KeyFocusOwner::FloatingTextControl
        );
        assert_eq!(
            text_focus_owner(false, false, false),
            KeyFocusOwner::ModalTextControl
        );
        // A floating pane's title bar only activates its
        // frame: the generic floating owner, not the
        // pane background's forwarding owner; a press in
        // the pane body lands on the background owner.
        assert_eq!(
            floating_pane_press_owner(KeyFocusOwner::FloatingPaletteWindow, true),
            KeyFocusOwner::FloatingOtherControl
        );
        assert_eq!(
            floating_pane_press_owner(KeyFocusOwner::FloatingMinimap, true),
            KeyFocusOwner::FloatingOtherControl
        );
        assert_eq!(
            floating_pane_press_owner(KeyFocusOwner::FloatingPaletteWindow, false),
            KeyFocusOwner::FloatingPaletteWindow
        );
        assert_eq!(
            floating_pane_press_owner(KeyFocusOwner::FloatingOtherControl, true),
            KeyFocusOwner::FloatingOtherControl
        );
        // A canvas press and scrollbar focus both land on
        // the canvas whatever held focus before.
        assert_eq!(
            KeyFocusOwner::BrushListBox.after_canvas_press(),
            KeyFocusOwner::Canvas
        );
        assert_eq!(
            KeyFocusOwner::OtherControl.after_scrollbar_focus(),
            KeyFocusOwner::Canvas
        );
        // Menu/toolbar/status presses and menu/modal input
        // never move the main window's focus: the owner
        // that had it keeps it, canvas and list alike, so
        // canvas keys survive a menu trip and a modal
        // dialog without a canvas click.
        for owner in [
            KeyFocusOwner::Canvas,
            KeyFocusOwner::BrushIconBox,
            KeyFocusOwner::BrushListBox,
            KeyFocusOwner::OtherControl,
            KeyFocusOwner::TextControl,
        ] {
            assert_eq!(owner.after_chrome_press(), owner, "{owner:?}");
            assert_eq!(owner.after_menu_or_modal_press(), owner, "{owner:?}");
        }

        // Off-canvas, the frame table fires the bindings as
        // written: plain D/G and Shift+Z, which the canvas
        // dispatch never forwards, and a remapped Ctrl+Z
        // fires its binding instead of the hardcoded UNDO.
        let bindings: Vec<(Hotkey, String)> = [
            ("D", "SELECT_DOODAD"),
            ("G", "GHOST_ITEMS"),
            ("Shift+Z", "SELECT_ZONES"),
            ("Ctrl+Z", "SAVE"),
            ("Ctrl+N", "NEW"),
            ("Ctrl+N", "OPEN"),
            ("Ctrl++", "ZOOM_IN"),
        ]
        .into_iter()
        .map(|(text, action)| (Hotkey::parse(text).unwrap(), action.to_owned()))
        .collect();
        let frame = |key, ctrl, alt, shift, enabled: &dyn Fn(&str) -> bool| {
            frame_accelerator_shortcut(key, ctrl, alt, shift, &bindings, enabled).map(str::to_owned)
        };
        let all = |_: &str| true;
        assert_eq!(
            frame(HotkeyKey::Char('d'), false, false, false, &all),
            Some("SELECT_DOODAD".into())
        );
        assert_eq!(
            frame(HotkeyKey::Char('G'), false, false, false, &all),
            Some("GHOST_ITEMS".into())
        );
        assert_eq!(
            frame(HotkeyKey::Char('Z'), false, false, true, &all),
            Some("SELECT_ZONES".into())
        );
        assert_eq!(
            frame(HotkeyKey::Char('Z'), true, false, false, &all),
            Some("SAVE".into())
        );
        // Exact flags, enabled only, menu order.
        assert_eq!(
            frame(HotkeyKey::Char('N'), true, false, false, &all),
            Some("NEW".into())
        );
        assert_eq!(
            frame(HotkeyKey::Char('N'), true, false, false, &|a| a != "NEW"),
            Some("OPEN".into())
        );
        assert_eq!(frame(HotkeyKey::Char('N'), false, false, false, &all), None);
        assert_eq!(frame(HotkeyKey::Char('D'), false, true, false, &all), None);
        // Ctrl++ is Ctrl with the '+' key code; numpad '+'
        // is a different key and fires nothing.
        assert_eq!(
            frame(HotkeyKey::Char('+'), true, false, false, &all),
            Some("ZOOM_IN".into())
        );
        assert_eq!(frame(HotkeyKey::Plus, true, false, false, &all), None);

        // A text control keeps typing and text editing, but
        // the accelerators that cannot be typing still fire:
        // Ctrl/Alt chords and function keys, exact flags and
        // enabled-only as in the frame table.
        let bindings: Vec<(Hotkey, String)> = [
            ("D", "SELECT_DOODAD"),
            ("Shift+G", "SHOW_GRID"),
            ("Ctrl+S", "SAVE"),
            ("Ctrl+Alt+S", "SAVE_AS"),
            ("Ctrl+C", "COPY"),
            ("Ctrl+Alt+C", "COPY_ALT"),
            ("Ctrl+Z", "UNDO"),
            ("Ctrl+Shift+Z", "REDO"),
            ("Ctrl+A", "SELECT_ALL"),
            ("Ctrl++", "ZOOM_IN"),
            ("F5", "RELOAD_DATA"),
            ("Shift+F5", "RELOAD_SHIFT"),
            ("Delete", "DELETE_BINDING"),
            ("Ctrl+Delete", "DELETE_WORD_BINDING"),
            ("Ctrl+W", "SHOW_ALL_FLOORS"),
            ("Ctrl+W", "SECOND_CTRL_W"),
        ]
        .into_iter()
        .map(|(text, action)| (Hotkey::parse(text).unwrap(), action.to_owned()))
        .collect();
        let text = |key, ctrl, alt, shift, enabled: &dyn Fn(&str) -> bool| {
            text_control_accelerator_shortcut(key, ctrl, alt, shift, &bindings, enabled)
                .map(str::to_owned)
        };
        // Plain and Shift-only letters are typing.
        assert_eq!(text(HotkeyKey::Char('D'), false, false, false, &all), None);
        assert_eq!(text(HotkeyKey::Char('G'), false, false, true, &all), None);
        // Ctrl/Alt chords and function keys fire.
        assert_eq!(
            text(HotkeyKey::Char('S'), true, false, false, &all),
            Some("SAVE".into())
        );
        assert_eq!(
            text(HotkeyKey::Char('S'), true, true, false, &all),
            Some("SAVE_AS".into())
        );
        assert_eq!(
            text(HotkeyKey::Char('+'), true, false, false, &all),
            Some("ZOOM_IN".into())
        );
        assert_eq!(
            text(HotkeyKey::Function(5), false, false, false, &all),
            Some("RELOAD_DATA".into())
        );
        assert_eq!(
            text(HotkeyKey::Function(5), false, false, true, &all),
            Some("RELOAD_SHIFT".into())
        );
        // Text-editing chords stay with the control, an Alt
        // chord does not.
        assert_eq!(text(HotkeyKey::Char('C'), true, false, false, &all), None);
        assert_eq!(
            text(HotkeyKey::Char('C'), true, true, false, &all),
            Some("COPY_ALT".into())
        );
        assert_eq!(text(HotkeyKey::Char('Z'), true, false, false, &all), None);
        assert_eq!(text(HotkeyKey::Char('Z'), true, false, true, &all), None);
        assert_eq!(text(HotkeyKey::Char('A'), true, false, false, &all), None);
        // Named keys stay with the control, Ctrl included.
        assert_eq!(
            text(
                HotkeyKey::Named(rme_data::NamedHotkeyKey::Delete),
                false,
                false,
                false,
                &all
            ),
            None
        );
        assert_eq!(
            text(
                HotkeyKey::Named(rme_data::NamedHotkeyKey::Delete),
                true,
                false,
                false,
                &all
            ),
            None
        );
        // Exact flags, enabled only, menu order.
        assert_eq!(text(HotkeyKey::Char('S'), false, false, false, &all), None);
        assert_eq!(
            text(HotkeyKey::Char('W'), true, false, false, &all),
            Some("SHOW_ALL_FLOORS".into())
        );
        assert_eq!(
            text(HotkeyKey::Char('W'), true, false, false, &|a| {
                a != "SHOW_ALL_FLOORS"
            }),
            Some("SECOND_CTRL_W".into())
        );
        // The same chord from a modal dialog's or floating
        // pane's text field fires nothing: that top-level
        // window has no main-frame accelerator table, so
        // Ctrl+S there is the dialog's own key, not Save.
        for owner in [
            KeyFocusOwner::ModalTextControl,
            KeyFocusOwner::FloatingTextControl,
        ] {
            assert_eq!(
                text_focus_accelerator_shortcut(
                    owner,
                    HotkeyKey::Char('S'),
                    true,
                    false,
                    false,
                    &bindings,
                    all
                ),
                None,
                "{owner:?}"
            );
            assert_eq!(
                text_focus_accelerator_shortcut(
                    owner,
                    HotkeyKey::Function(5),
                    false,
                    false,
                    false,
                    &bindings,
                    all
                ),
                None,
                "{owner:?}"
            );
        }
        assert_eq!(
            text_focus_accelerator_shortcut(
                KeyFocusOwner::TextControl,
                HotkeyKey::Char('S'),
                true,
                false,
                false,
                &bindings,
                all
            ),
            Some("SAVE")
        );
    }

    #[test]
    fn canvas_key_state_and_gain_lose_mouse() {
        // keyCode starts WXK_NONE; 'd' arms the fill and its
        // release does not clear it (OnKeyUp is bound to
        // EVT_KEY_DOWN), nor do handled canvas/menubar keys;
        // only an unhandled key down, skipping through to the
        // mis-bound OnKeyUp, clears it.
        let mut keys = CanvasKeyState::new();
        assert!(!keys.fill_armed());
        keys.on_key_down(CanvasKeyDown::Handled);
        assert!(!keys.fill_armed());
        keys.on_key_down(CanvasKeyDown::FillKey);
        assert!(keys.fill_armed());
        keys.on_key_up();
        assert!(keys.fill_armed(), "release never clears keyCode");
        keys.on_key_down(CanvasKeyDown::Handled);
        assert!(keys.fill_armed());
        keys.on_key_down(CanvasKeyDown::Unhandled);
        assert!(!keys.fill_armed());
        // Re-arming after a clear works the same way.
        keys.on_key_down(CanvasKeyDown::FillKey);
        keys.on_key_down(CanvasKeyDown::FillKey);
        assert!(keys.fill_armed());

        // OnLoseMouse only refreshes: every flag survives.
        let mut drag = CanvasDragState {
            dragging: true,
            boundbox_selection: true,
            drawing: true,
            screendragging: true,
            dragging_draw: true,
            replace_dragging: true,
        };
        drag.on_lose_mouse();
        assert_eq!(
            drag,
            CanvasDragState {
                dragging: true,
                boundbox_selection: true,
                drawing: true,
                screendragging: true,
                dragging_draw: true,
                replace_dragging: true,
            }
        );
        // Re-entering with both buttons held keeps the drags.
        drag.on_gain_mouse(true, true);
        assert!(drag.dragging && drag.boundbox_selection && drag.drawing);
        assert!(drag.screendragging);
        // Left up abandons dragging/boundbox/drawing but not
        // the camera pan while the middle button is held;
        // dragging_draw/replace_dragging are never cleared.
        drag.on_gain_mouse(false, true);
        assert!(!drag.dragging && !drag.boundbox_selection && !drag.drawing);
        assert!(drag.screendragging);
        assert!(drag.dragging_draw && drag.replace_dragging);
        // Middle up abandons the pan even with the left
        // button held (the Alt+left / switched-right quirk).
        drag.dragging = true;
        drag.on_gain_mouse(true, false);
        assert!(drag.dragging);
        assert!(!drag.screendragging);
        assert!(drag.dragging_draw && drag.replace_dragging);
    }

    #[test]
    fn scene_cache_dirty_inputs_and_snapshot() {
        let base = SceneCacheInputs {
            view_scroll_x: 320,
            view_scroll_y: 640,
            zoom: 1.0,
            floor: 7,
            start_z: 7,
            screen_width: 800,
            screen_height: 600,
            dragging: false,
            dragging_draw: false,
            show_preview: false,
        };
        // A fresh drawer renders, then reuses the scene
        // while nothing the cache keys on moves.
        let mut cache = SceneCacheState::new();
        assert!(cache.is_marked_dirty());
        assert!(cache.begin_draw(&base));
        assert!(!cache.is_marked_dirty());
        assert!(!cache.begin_draw(&base));
        // Every snapshotted input re-renders on its own.
        for changed in [
            SceneCacheInputs {
                view_scroll_x: 321,
                ..base
            },
            SceneCacheInputs {
                view_scroll_y: 641,
                ..base
            },
            SceneCacheInputs { zoom: 1.5, ..base },
            SceneCacheInputs { floor: 6, ..base },
            SceneCacheInputs { start_z: 8, ..base },
            SceneCacheInputs {
                screen_width: 801,
                ..base
            },
            SceneCacheInputs {
                screen_height: 601,
                ..base
            },
        ] {
            let mut cache = SceneCacheState::new();
            assert!(cache.begin_draw(&base));
            assert!(cache.begin_draw(&changed), "{changed:?}");
            assert!(!cache.begin_draw(&changed));
        }
        // markDirty (QueueRefresh(true)) forces one
        // re-render even with identical inputs.
        cache.mark_dirty();
        assert!(cache.begin_draw(&base));
        assert!(!cache.begin_draw(&base));
        // Drags keep the scene dirty every frame, and the
        // snapshot they leave is reused once they end.
        let dragging = SceneCacheInputs {
            dragging: true,
            ..base
        };
        assert!(cache.begin_draw(&dragging));
        assert!(cache.begin_draw(&dragging));
        assert!(!cache.begin_draw(&base));
        let dragging_draw = SceneCacheInputs {
            dragging_draw: true,
            ..base
        };
        assert!(cache.begin_draw(&dragging_draw));
        assert!(cache.begin_draw(&dragging_draw));
        assert!(!cache.begin_draw(&base));
        // Sprite preview animates the scene only at
        // divisor zoom <= 2.0.
        let preview = SceneCacheInputs {
            show_preview: true,
            zoom: 2.0,
            ..base
        };
        assert!(cache.begin_draw(&preview));
        assert!(cache.begin_draw(&preview));
        let preview_far = SceneCacheInputs {
            show_preview: true,
            zoom: 2.5,
            ..base
        };
        assert!(cache.begin_draw(&preview_far), "zoom changed");
        assert!(!cache.begin_draw(&preview_far));
    }

    #[test]
    fn canvas_refresh_timer_indicator_and_reset() {
        // QueueRefresh: soft always, hard only strictly past
        // HARD_REFRESH_RATE on the watch, and only a hard
        // update restarts the watch.
        let mut refresh = CanvasRefreshState::new(1000);
        assert_eq!(
            refresh.queue_refresh(1100, 200, false),
            CanvasRefresh {
                mark_scene_dirty: false,
                hard_update: false
            }
        );
        assert_eq!(
            refresh.refresh(1200, 200),
            CanvasRefresh {
                mark_scene_dirty: true,
                hard_update: false
            },
            "exactly the rate does not hard-update"
        );
        assert!(refresh.refresh(1201, 200).hard_update);
        assert!(!refresh.refresh(1401, 200).hard_update);
        assert!(refresh.refresh(1402, 200).hard_update);

        // AnimationTimer: StartRefresh with the same
        // interval/flag is a no-op, Stop clears everything.
        let mut timer = AnimationTimerState::new();
        assert!(!timer.is_running());
        assert_eq!(timer.notify(), None);
        assert!(timer.start_refresh(250, true));
        assert!(!timer.start_refresh(250, true));
        assert!(timer.start_refresh(250, false), "flag change restarts");
        assert!(timer.start_refresh(16, false), "interval change restarts");
        assert_eq!(timer.notify(), Some(false));
        assert!(timer.stop());
        assert_eq!(timer, AnimationTimerState::new());
        assert!(!timer.stop());

        // OnPaint priority: indicator 16 ms dirty, preview
        // 250 ms dirty only at divisor zoom <= 2, perf stats
        // 500 ms clean, else stop.
        assert_eq!(canvas_animation_timer(1, true, 1.0, true), Some((16, true)));
        assert_eq!(
            canvas_animation_timer(0, true, 2.0, true),
            Some((250, true))
        );
        assert_eq!(
            canvas_animation_timer(0, true, 2.5, true),
            Some((500, false))
        );
        assert_eq!(
            canvas_animation_timer(0, false, 1.0, true),
            Some((500, false))
        );
        assert_eq!(canvas_animation_timer(0, false, 1.0, false), None);

        // Position indicator: live under 5000 ms, 0 at and
        // past it (and at 0 itself); rects pulse 25 -> 9.
        assert_eq!(position_indicator_time(0), 0);
        assert_eq!(position_indicator_time(4999), 4999);
        assert_eq!(position_indicator_time(5000), 0);
        assert_eq!(position_indicator_rects(0), None);
        assert_eq!(position_indicator_rects(1000), Some([(5, 21), (4, 23)]));
        assert_eq!(position_indicator_rects(1500), Some([(13, 5), (12, 7)]));
        assert_eq!(position_indicator_rects(1250), Some([(9, 13), (8, 15)]));

        // EnterDrawing/SelectionMode clear only their own
        // gestures.
        let mut drag = CanvasDragState {
            dragging: true,
            boundbox_selection: true,
            drawing: true,
            screendragging: true,
            dragging_draw: true,
            replace_dragging: true,
        };
        drag.enter_drawing_mode();
        assert!(!drag.dragging && !drag.boundbox_selection);
        assert!(drag.drawing && drag.screendragging);
        assert!(drag.dragging_draw && drag.replace_dragging);
        drag.enter_selection_mode();
        assert!(!drag.drawing && !drag.dragging_draw && !drag.replace_dragging);
        assert!(drag.screendragging);

        // Reset (dead in the original): cursor (0, 0), zoom
        // 1, ground floor, flags/positions cleared,
        // selection and actions cleared.
        let reset = canvas_reset();
        assert_eq!(reset.cursor, (0, 0));
        assert_eq!(reset.zoom_divisor, 1.0);
        assert_eq!(reset.floor, 7);
        assert_eq!(reset.drag, CanvasDragState::default());
        assert_eq!(reset.drag_start, (-1, -1, -1));
        assert_eq!(reset.last_click_map, (-1, -1, -1));
        assert_eq!(reset.last_mmb_click, (-1, -1));
        assert!(reset.clear_selection && reset.clear_actions);
    }

    #[test]
    fn canvas_view_and_preview_state() {
        let mut view = CanvasViewState {
            floor: 7,
            zoom_divisor: 1.0,
            view_start: (3200, 3200),
            view_size: (800, 600),
            content_scale: 1.0,
        };
        // SetZoom clamps, and the clamped current value is a
        // no-op.
        assert!(!view.set_zoom(1.0));
        assert!(view.set_zoom(0.01));
        assert_eq!(view.zoom_divisor, 0.125);
        assert!(!view.set_zoom(0.05), "clamps to current");
        assert!(view.set_zoom(100.0));
        assert_eq!(view.zoom_divisor, 25.0);
        assert!(view.set_zoom(2.0));

        // ChangeFloor accepts anything (the || assert) and
        // reports only real changes.
        assert!(!view.change_floor(7));
        assert!(view.change_floor(99));
        assert_eq!(view.floor, 99);
        assert!(view.change_floor(7));

        assert_eq!(view.view_box(), (3200, 3200, 800, 600));
        // ScreenToMap at zoom 2: (3200 + 64*2)/32 = 104.
        assert_eq!(view.screen_to_map(64, 32), (104, 102));
        assert_eq!(view.mouse_to_map((64, 32)), (104, 102));
        // Negative screen coordinates skip the zoom:
        // (3200 - 64)/32 = 98, not (3200 - 128)/32 = 96.
        assert_eq!(view.screen_to_map(-64, -1), (98, 99));
        // Truncating division toward zero.
        view.view_start = (0, 0);
        assert_eq!(view.screen_to_map(-33, -33), (-1, -1));
        view.view_start = (3200, 3200);
        // Above ground shifts south-east, below ground not.
        view.change_floor(5);
        assert_eq!(view.screen_to_map(64, 32), (106, 104));
        view.change_floor(10);
        assert_eq!(view.screen_to_map(64, 32), (104, 102));
        view.change_floor(7);
        // Screen centre halves the (already scaled) view size;
        // with a content scale it is applied twice.
        assert_eq!(view.screen_center(), (125, 118));
        view.content_scale = 2.0;
        view.view_size = (1600, 1200);
        assert_eq!(view.screen_center(), (200, 175));
        view.content_scale = 1.0;
        assert_eq!(
            view.cursor_position((104, 102)),
            crate::Position::new(104, 102, 7)
        );

        // Preview map/focus.
        let pos = crate::Position::new(100, 100, 7);
        let other = crate::Position::new(101, 100, 7);
        let mut preview = CanvasPreviewState::default();
        assert!(!preview.has_preview_map);
        assert!(!preview.is_dimmed(pos), "no focus lights all");
        preview.set_preview_map(true);
        assert!(preview.has_preview_map);
        preview.set_preview_focus(Some([pos].into_iter().collect()));
        assert!(!preview.is_dimmed(pos));
        assert!(preview.is_dimmed(other));
        preview.set_preview_focus(Some(Default::default()));
        assert!(preview.is_dimmed(pos), "empty focus dims all");
        preview.set_preview_focus(None);
        assert!(!preview.is_dimmed(pos));
        preview.set_preview_map(false);
        assert!(!preview.has_preview_map);

        let tiles = [(pos, 300u16)];
        assert_eq!(preview_tile(Some(&tiles), pos), Some(&300));
        assert_eq!(preview_tile(Some(&tiles), other), None);
        assert_eq!(preview_tile::<u16>(None, pos), None);
        assert_eq!(preview_dimmed_tint(true), (96, 96, 96));
        assert_eq!(preview_dimmed_tint(false), (255, 255, 255));
    }

    #[test]
    fn canvas_hooks_and_preview_subclasses() {
        // DrawingOptions presets, incl. SetDefault leaving
        // show_performance_stats untouched.
        let mut options = DrawingOptionsState::default();
        assert!(options.show_light_strength && options.show_monsters);
        assert_eq!(options.show_performance_stats, None);
        options.show_performance_stats = Some(true);
        options.set_default();
        assert_eq!(options.show_performance_stats, Some(true));
        options.dragging = true;
        configure_drawing_options(CanvasKind::Main, &mut options);
        assert!(options.dragging && !options.ingame, "base hook is a no-op");
        configure_drawing_options(CanvasKind::LuaPreview, &mut options);
        assert!(
            options.dragging && !options.ingame,
            "lua does not override it"
        );
        configure_drawing_options(CanvasKind::BuildingPreview, &mut options);
        assert!(
            options.ingame && !options.dragging,
            "SetIngame clears dragging"
        );
        assert!(!options.show_monsters && !options.show_npcs);
        assert!(options.show_all_floors && options.show_items);
        assert!(!options.show_spawns_monster && !options.show_houses);
        assert_eq!(options.show_performance_stats, Some(false));
        assert!(!options.is_only_colors() && !options.is_tile_indicators());
        assert!(!options.is_tooltips());
        options.show_as_minimap = true;
        options.show_tooltips = true;
        options.show_pickupables = true;
        assert!(options.is_only_colors() && !options.is_tooltips());
        assert!(
            !options.is_tile_indicators(),
            "only-colors hides indicators"
        );

        // Floor-changed and status hooks per subclass.
        assert!(canvas_on_floor_changed(CanvasKind::Main).update_minimap_immediate);
        assert!(canvas_on_floor_changed(CanvasKind::LuaPreview).update_floor_menu);
        assert!(!canvas_on_floor_changed(CanvasKind::BuildingPreview).update_floor_menu);
        assert!(canvas_updates_status_bar(CanvasKind::Main));
        assert!(!canvas_updates_status_bar(CanvasKind::BuildingPreview));
        assert!(!canvas_updates_status_bar(CanvasKind::LuaPreview));

        // Building preview: centred on the origin, preview
        // map installed, compare toggles it.
        let origin = crate::Position::new(100, 100, 5);
        let mut canvas = BuildingPreviewCanvasState::new(origin, (320, 320), 1.0);
        assert_eq!(canvas.floor, 5);
        assert!(canvas.preview.has_preview_map);
        // view = 100*32 - (7-5)*32 - 320/2 = 2976.
        assert_eq!(canvas.view, (2976, 2976));
        assert_eq!(canvas.view_box(), (2976, 2976, 320, 320));
        assert_eq!(canvas.screen_center(), (100, 100));
        canvas.set_comparing(true);
        assert!(!canvas.preview.has_preview_map);
        canvas.set_comparing(false);
        assert!(canvas.preview.has_preview_map);
        // Negative screen coordinates still zoom here.
        canvas.set_zoom(2.0);
        assert_eq!(canvas.screen_to_map(-32, -32), (88, 88));
        canvas.set_zoom(1.0);

        // fitTiles: padding 4, never zoom in past divisor 1,
        // integer midpoint, all floors count.
        let tiles: std::collections::BTreeSet<_> = [
            crate::Position::new(100, 100, 8),
            crate::Position::new(104, 103, 8),
            crate::Position::new(102, 101, 9),
        ]
        .into_iter()
        .collect();
        let mut small = BuildingPreviewCanvasState::new(origin, (256, 256), 1.0);
        assert_eq!(
            small.fit_tiles(&tiles),
            BuildingFit::Fitted {
                zoom_divisor: 1.0,
                center: (102, 101)
            },
            "span 4+4 tiles * 32 = 256 fits exactly at divisor 1"
        );
        let mut tiny = BuildingPreviewCanvasState::new(origin, (128, 256), 1.0);
        assert_eq!(
            tiny.fit_tiles(&tiles),
            BuildingFit::Fitted {
                zoom_divisor: 2.0,
                center: (102, 101)
            }
        );
        assert_eq!(tiny.fit_tiles(&Default::default()), BuildingFit::Empty);
        // No client size yet: deferred until OnSize.
        let mut unlaid = BuildingPreviewCanvasState::new(origin, (0, 0), 1.0);
        assert_eq!(unlaid.fit_tiles(&tiles), BuildingFit::Pending);
        assert_eq!(unlaid.pending_fit.len(), 3);
        assert!(matches!(
            unlaid.on_size((256, 256)),
            Some(BuildingFit::Fitted { .. })
        ));
        assert!(unlaid.pending_fit.is_empty());
        assert_eq!(unlaid.on_size((256, 256)), None);

        // showFloor keeps the same tiles centred.
        let mut shown = BuildingPreviewCanvasState::new(origin, (320, 320), 1.0);
        shown.show_floor(7);
        assert_eq!(shown.floor, 7);
        assert_eq!(shown.screen_center(), (100, 100));
        shown.show_floor(10);
        assert_eq!(shown.screen_center(), (100, 100));

        // Drag pan + click threshold + capture loss.
        let mut drag = BuildingPreviewCanvasState::new(origin, (320, 320), 1.0);
        drag.mouse_down((100, 100));
        assert!(drag.mouse_drag((90, 104), true));
        assert_eq!(drag.view, (2986, 2972));
        assert!(drag.dragged, "10 px past the 3 px threshold");
        assert_eq!(drag.left_up((90, 104)), None);
        drag.mouse_down((160, 160));
        assert!(drag.mouse_drag((162, 161), true));
        assert!(!drag.dragged);
        assert_eq!(
            drag.left_up((162, 161)),
            Some(crate::Position::new(100, 99, 5))
        );
        drag.mouse_down((10, 10));
        drag.capture_lost();
        assert_eq!(drag.left_up((10, 10)), None);
        assert!(!drag.mouse_drag((20, 20), false), "no button, no pan");

        // Wheel zoom anchors on the cursor, clamped.
        let mut wheel = BuildingPreviewCanvasState::new(origin, (320, 320), 1.0);
        let before = wheel.screen_to_map(160, 160);
        wheel.wheel_zoom(-120.0, (160, 160), 0.5);
        assert!((wheel.zoom_divisor - 1.09375).abs() < 1e-9);
        assert_eq!(wheel.screen_to_map(160, 160), before);
        wheel.wheel_zoom(120_000.0, (160, 160), 0.5);
        assert_eq!(wheel.zoom_divisor, 0.125);

        // Lua preview: SetPosition(1000, 1000, 7) at creation,
        // unlaid-out size defaults, no floor offset.
        let mut lua = LuaMapPreviewCanvasState::new((0, 0), 1.0);
        assert_eq!(lua.floor, 7);
        assert_eq!(lua.view, (1000 * 32 - 200, 1000 * 32 - 150));
        assert_eq!(lua.map_position(), (1000, 1000));
        assert_eq!((lua.client_w, lua.client_h), (25, 25));
        lua.client_size = (200, 150);
        assert_eq!(lua.map_position(), (996, 997), "smaller window, same view");
        assert_eq!(lua.view_box(), (lua.view.0, lua.view.1, 200, 150));
        // Negative screen skips zoom; above ground shifts.
        lua.set_zoom(2.0);
        let view = lua.view;
        assert_eq!(lua.screen_to_map(-64, 0), ((view.0 - 64) / 32, view.1 / 32));
        lua.floor = 5;
        assert_eq!(lua.screen_to_map(0, 0).0, view.0 / 32 + 2);
        lua.floor = 7;
        // SetViewSize pixel request and sync order.
        assert_eq!(lua.set_view_size(15, 11), (15 * 16, 11 * 16));
        lua.sync_view((500, 600), 8, 0.5);
        assert_eq!(lua.floor, 8);
        assert_eq!(lua.zoom_divisor, 0.5);
        assert_eq!(lua.set_zoom(0.5), (false, true), "refresh even unchanged");
        assert_eq!(lua.set_zoom(100.0), (true, true));
        assert_eq!(lua.zoom_divisor, 25.0);
        assert_eq!(lua_preview_mouse("wheel"), LuaPreviewMouse::WheelIgnored);
        assert_eq!(
            lua_preview_mouse("motion"),
            LuaPreviewMouse::MotionSkipToBase
        );
        assert_eq!(lua_preview_mouse("left_down"), LuaPreviewMouse::TakeFocus);
        assert_eq!(lua_preview_mouse("right_down"), LuaPreviewMouse::NoOp);
        assert_eq!(lua_preview_mouse("leave"), LuaPreviewMouse::RefreshOnly);
    }

    #[test]
    fn threads_execute_joinable_and_detached() {
        let (tx, rx) = std::sync::mpsc::channel();
        let handle = execute_thread(ThreadKind::Joinable, move || {
            let _ = tx.send(1);
        })
        .expect("joinable handle");
        handle.join().expect("join");
        assert_eq!(rx.recv().expect("ran"), 1);
        assert!(execute_thread(ThreadKind::Detached, || {}).is_none());
        assert_eq!(from_dip(32), 32);
        // main.h macros/typedefs.
        assert_eq!(WX_ANY_ID, -1);
        assert!(!msg("setName attempted on nameless brush!"));
        // ASSERT(_MSG(...)) fires when reached in debug builds
        // and is compiled out in release, like the original.
        #[cfg(debug_assertions)]
        assert!(std::panic::catch_unwind(|| crate::rme_assert!(msg("x"))).is_err());
        assert_eq!(*newd(41) + 1, 42);
        let names: StringVector = vec!["a".to_string()];
        assert_eq!(names.len(), 1);
        let file: FileName = PathBuf::from("map.otbm");
        assert_eq!(file.extension().and_then(|e| e.to_str()), Some("otbm"));
        assert_eq!(prepare_dc().logical_origin, (0, 0));
    }

    #[test]
    fn performance_stats_overlay() {
        // Fresh drawer: zeroes, sampler untouched before
        // 500 ms, frames counted.
        let mut stats = PerformanceStatsState::new(1000);
        assert_eq!(stats.format(), "FPS: 0.0 | CPU: 0.0% | RAM: 0 MB");
        for now in [1000, 1200, 1499] {
            let text = stats.draw_frame(now, || panic!("sampled early"));
            assert_eq!(text, "FPS: 0.0 | CPU: 0.0% | RAM: 0 MB");
        }
        assert_eq!(stats.frame_count(), 3);
        // At exactly 500 ms: 4 frames -> 8.0 FPS, RAM taken,
        // first CPU sample only stores the baseline.
        let text = stats.draw_frame(1500, || (Some(123), Some((50, 1000))));
        assert_eq!(text, "FPS: 8.0 | CPU: 0.0% | RAM: 123 MB");
        assert_eq!(stats.frame_count(), 0);
        // Next window: 2 frames over 1000 ms -> 2.0 FPS;
        // CPU (70-50)/(1200-1000) = 10%; unreadable RAM
        // keeps the old figure.
        stats.draw_frame(1900, || panic!("sampled early"));
        let text = stats.draw_frame(2500, || (None, Some((70, 1200))));
        assert_eq!(text, "FPS: 2.0 | CPU: 10.0% | RAM: 123 MB");
        // Failed CPU read: percentage and baseline both stay,
        // so the next good sample diffs against (70, 1200).
        let text = stats.draw_frame(3000, || (Some(200), None));
        assert_eq!(text, "FPS: 2.0 | CPU: 10.0% | RAM: 200 MB");
        let text = stats.draw_frame(3500, || (None, Some((90, 1400))));
        assert_eq!(text, "FPS: 2.0 | CPU: 10.0% | RAM: 200 MB");
        // Zero total delta keeps the percentage, baseline
        // still advances.
        stats.update_cpu(95, 1400);
        assert_eq!(stats.current_cpu(), 10.0);
        stats.update_cpu(105, 1500);
        assert_eq!(stats.current_cpu(), 10.0);

        // /proc parsers, with the original's quirks.
        assert_eq!(
            proc_statm_ram_mb("100000 25600 100 0 0 0 0", 4096),
            Some(100)
        );
        assert_eq!(proc_statm_ram_mb("100000", 4096), None);
        assert_eq!(proc_statm_ram_mb("x y", 4096), None);
        // utime=30 stime=12 cutime=5: the off-by-one reads
        // stime + cutime.
        let stat = "1234 (rme) S 1 1234 1234 0 -1 4194304 100 0 0 0 30 12 5 0 20 0 1 0";
        assert_eq!(proc_self_stat_process_time(stat), Some(17));
        // First ')' wins: a comm with one breaks the parse.
        let quirky = "1234 (r)me) S 1 1234 1234 0 -1 4194304 100 0 0 0 30 12";
        assert_eq!(proc_self_stat_process_time(quirky), None);
        assert_eq!(proc_self_stat_process_time("no paren"), None);
        assert_eq!(
            proc_stat_total_time("cpu  100 0 100 800 0 0 0 0 50 0\ncpu0 1 2 3"),
            Some(1000)
        );
        assert_eq!(proc_stat_total_time("cpu0 1 2 3 4 5 6 7 8"), None);
        assert_eq!(proc_stat_total_time("cpu 1 2 3"), None);

        // Windows arithmetic: MiB truncation, core division,
        // 100 clamp, non-positive delta keeps the old value.
        assert_eq!(windows_ram_mb(150 * 1024 * 1024 + 999), 150);
        assert_eq!(windows_cpu_percent(50.0, 100.0, 4), Some(12.5));
        assert_eq!(windows_cpu_percent(500.0, 100.0, 0), Some(100.0));
        assert_eq!(windows_cpu_percent(50.0, 0.0, 4), None);

        // Live sampler on this machine: /proc exists here,
        // so both figures come back (values not asserted).
        let (ram, cpu) = sample_performance_stats();
        assert!(ram.is_some_and(|mb| mb > 0));
        assert!(cpu.is_some());
    }
}
