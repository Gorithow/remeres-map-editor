//! Headless core of `LuaScriptManager`: initialize the engine,
//! register the APIs ported so far (standalone + editor-bound over
//! a shared [`LuaEditorContext`], empty until the caller installs a
//! map), discover scripts in a directory and run the enabled
//! autorun ones. Reload re-discovers (clearing registered
//! callbacks first, as `discoverScripts` does) and re-runs autorun;
//! script `print` and manager log lines share one output log with
//! an error flag, or go to the installed output callback
//! (`setOutputCallback`, which the scripts window installs).
//! Scripts run on a Lua thread: a modal `Dialog:show()` suspends
//! the script (see [`ScriptManager::pending_dialog`]) until the
//! host renders the dialog, closes it and calls
//! [`ScriptManager::resume_pending_script`]; autorun scripts
//! queue behind a suspended one, and reload is a no-op while a
//! script waits (the original's modal loop blocked both).

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use std::collections::VecDeque;

use mlua::{Lua, MultiValue, Thread};
use rme_core::Position;

use crate::dialog::{dialog_for_yield, SharedDialog};
use crate::editor_api::{
    alert_for_yield, is_yield_marker, LuaAlert, LuaEditorContext, SharedLuaEditorContext,
};
use crate::engine::LuaEngine;
use crate::overlay::{
    click_context_menu, collect_overlay_commands, emit_event, emit_event_cancellable,
    set_overlay_show_enabled, update_overlay_hover, MapViewInfo, OverlayCommand, OverlayHover,
};
use crate::script::{discover_scripts, LuaScript};

/// `LuaOutputCallback`: `(message, is_error)` per log line.
pub type LuaOutputCallback = Box<dyn FnMut(&str, bool)>;

type SharedOutputLog = Rc<RefCell<Vec<(String, bool)>>>;
type SharedOutputCallback = Rc<RefCell<Option<LuaOutputCallback>>>;

/// A script suspended at a modal `Dialog:show()` or
/// `app.alert`.
struct PendingScript {
    thread: Thread,
    dialog: Option<SharedDialog>,
    alert: Option<LuaAlert>,
    /// Suspended at `app.yield`: the host resumes it on the
    /// next frame (`wxYield` processing pending events).
    yielded: bool,
    filepath: String,
    /// Display name when the script came from autorun (its
    /// error is logged like other autorun errors on resume).
    autorun_name: Option<String>,
}

pub struct ScriptManager {
    engine: LuaEngine,
    pending: Option<PendingScript>,
    autorun_queue: VecDeque<usize>,
    editor_context: SharedLuaEditorContext,
    scripts: Vec<LuaScript>,
    scripts_directory: PathBuf,
    output_log: SharedOutputLog,
    output_callback: SharedOutputCallback,
    initialized: bool,
    last_error: String,
}

impl Default for ScriptManager {
    fn default() -> Self {
        Self::new()
    }
}

impl ScriptManager {
    pub fn new() -> Self {
        let mut manager = Self {
            engine: LuaEngine::new(),
            pending: None,
            autorun_queue: VecDeque::new(),
            editor_context: LuaEditorContext::empty().shared(),
            scripts: Vec::new(),
            // `getScriptsDirectory` derives `<exe>/scripts`
            // whether or not `initialize` ran; `initialize`
            // overrides it with the caller's directory.
            scripts_directory: std::env::current_exe()
                .ok()
                .and_then(|exe| exe.parent().map(|dir| dir.join("scripts")))
                .unwrap_or_default(),
            output_log: Rc::new(RefCell::new(Vec::new())),
            output_callback: Rc::new(RefCell::new(None)),
            initialized: false,
            last_error: String::new(),
        };
        manager.wire_print_output();
        manager
    }

    /// Route engine `print` into the shared output log/callback
    /// (the original wires it in `setOutputCallback`; wiring from
    /// the start keeps headless `take_print_output` complete).
    fn wire_print_output(&mut self) {
        let log = Rc::clone(&self.output_log);
        let callback = Rc::clone(&self.output_callback);
        self.engine.set_print_callback(move |message| {
            if let Some(callback) = callback.borrow_mut().as_mut() {
                callback(message, false);
            } else {
                log.borrow_mut().push((message.to_owned(), false));
            }
        });
    }

    /// `logOutput`: to the output callback when one is installed,
    /// otherwise collected for `take_output_log`.
    pub fn log_output(&self, message: &str, is_error: bool) {
        if let Some(callback) = self.output_callback.borrow_mut().as_mut() {
            callback(message, is_error);
        } else {
            self.output_log
                .borrow_mut()
                .push((message.to_owned(), is_error));
        }
    }

    /// `setOutputCallback`; `None` clears it (the scripts window
    /// does so on destruction), after which lines collect again.
    pub fn set_output_callback(&mut self, callback: Option<LuaOutputCallback>) {
        *self.output_callback.borrow_mut() = callback;
    }

    /// Original `initialize()` discovers in `<exe>/scripts`; the
    /// directory is explicit here so headless callers choose it.
    pub fn initialize(&mut self, scripts_directory: &Path) -> bool {
        if self.initialized {
            return true;
        }
        // Set before the failure paths: `getScriptsDirectory`
        // (and a panel reload after a failed initialize, which
        // rescans it) does not depend on initialization.
        self.scripts_directory = scripts_directory.to_path_buf();
        self.editor_context.borrow_mut().scripts_directory =
            scripts_directory.to_string_lossy().into_owned();
        if !self.engine.initialize() {
            self.last_error = format!(
                "Failed to initialize Lua engine: {}",
                self.engine.last_error()
            );
            return false;
        }
        let state = self.engine.state().expect("initialized");
        if let Err(error) = crate::register_all_apis(state, &self.editor_context) {
            // The original's catch block: scripts and callbacks
            // cleared, engine shut down, not initialized.
            self.last_error = format!("Exception during Lua initialization: {error}");
            self.scripts.clear();
            self.editor_context.borrow_mut().clear_callbacks();
            self.engine.shutdown();
            self.wire_print_output();
            return false;
        }
        self.initialized = true;
        self.discover_scripts();
        true
    }

    /// `discoverScripts`: clear registered callbacks, rescan the
    /// scripts directory, run enabled autorun scripts.
    fn discover_scripts(&mut self) {
        self.editor_context.borrow_mut().clear_callbacks();
        self.editor_context
            .borrow_mut()
            .dialogs
            .retain(|dialog| dialog.borrow().showing);
        self.scripts = discover_scripts(&self.scripts_directory);
        self.run_auto_scripts();
    }

    /// `reloadScripts` (Scripts menu / scripts window Reload All).
    /// A no-op while a script waits on its dialog. Like the
    /// original it rescans even when not initialized (the panel
    /// is reachable after a failed initialize): the script list
    /// repopulates and each autorun attempt fails with
    /// "Script manager not initialized", logged per script.
    pub fn reload_scripts(&mut self) {
        if self.pending.is_none() {
            self.discover_scripts();
        }
    }

    /// The Lua state, for dialog callback dispatch by the host.
    pub fn lua_state(&self) -> Option<&Lua> {
        self.engine.state()
    }

    /// The dialog a suspended script is waiting on, if any.
    pub fn pending_dialog(&self) -> Option<SharedDialog> {
        self.pending
            .as_ref()
            .and_then(|pending| pending.dialog.clone())
    }

    /// The alert a suspended script is waiting on, if any.
    /// Whether the suspended script waits at `app.yield`.
    pub fn pending_yield(&self) -> bool {
        self.pending.as_ref().is_some_and(|pending| pending.yielded)
    }

    pub fn pending_alert(&self) -> Option<LuaAlert> {
        self.pending
            .as_ref()
            .and_then(|pending| pending.alert.clone())
    }

    pub fn has_pending_script(&self) -> bool {
        self.pending.is_some()
    }

    /// Resume the suspended script after its dialog closed. It
    /// may suspend again on another dialog (the generator/chat
    /// loop shape), finish, or fail (`last_error` set, `false`
    /// returned; autorun failures are logged instead and report
    /// `true`, like the synchronous autorun path). Queued
    /// autorun scripts continue after a suspended one ends.
    pub fn resume_pending_script(&mut self) -> bool {
        self.resume_pending_with(mlua::Value::Nil)
    }

    /// Resume a script suspended at `app.alert` with the
    /// dialog result (`mapDialogResult`).
    pub fn resume_pending_alert(&mut self, result: i32) -> bool {
        self.resume_pending_with(mlua::Value::Integer(i64::from(result)))
    }

    fn resume_pending_with(&mut self, value: mlua::Value) -> bool {
        let Some(pending) = self.pending.take() else {
            return true;
        };
        let ok = match self
            .engine
            .resume_thread_with(&pending.thread, &pending.filepath, value)
        {
            Ok(None) => true,
            Ok(Some(yielded)) => self.park_yielded(
                pending.thread,
                yielded,
                pending.filepath,
                pending.autorun_name,
            ),
            Err(error) => {
                self.last_error = error;
                if let Some(name) = &pending.autorun_name {
                    let line = format!("AutoRun '{name}' error: {}", self.last_error);
                    self.log_output(&line, true);
                    true
                } else {
                    false
                }
            }
        };
        if self.pending.is_none() {
            self.drain_autorun_queue();
        }
        ok
    }

    /// Park a yielded thread as pending, or fail it when the
    /// yield was not a dialog `show` (a bare `coroutine.yield`
    /// in script code, which errored in the original's main
    /// thread).
    fn park_yielded(
        &mut self,
        thread: Thread,
        yielded: mlua::Value,
        filepath: String,
        autorun_name: Option<String>,
    ) -> bool {
        let dialog = dialog_for_yield(&self.editor_context, &yielded);
        let alert = if dialog.is_none() {
            alert_for_yield(&yielded)
        } else {
            None
        };
        let yielded = dialog.is_none() && alert.is_none() && is_yield_marker(&yielded);
        match (dialog, alert) {
            (dialog, alert) if dialog.is_some() || alert.is_some() || yielded => {
                self.pending = Some(PendingScript {
                    thread,
                    dialog,
                    alert,
                    yielded,
                    filepath,
                    autorun_name,
                });
                true
            }
            _ => {
                self.last_error = format!(
                    "Error executing script '{filepath}': attempt to yield outside Dialog:show()"
                );
                if let Some(name) = &autorun_name {
                    let line = format!("AutoRun '{name}' error: {}", self.last_error);
                    self.log_output(&line, true);
                    true
                } else {
                    false
                }
            }
        }
    }

    /// `getScriptsDirectory`: the directory given to `initialize`
    /// (the original derives `<exe>/scripts`).
    pub fn scripts_directory(&self) -> &Path {
        &self.scripts_directory
    }

    /// The create half of `openScriptsFolder`
    /// (`wxFileName::Mkdir(..., wxPATH_MKDIR_FULL)`).
    pub fn ensure_scripts_directory(&self) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.scripts_directory)
    }

    /// `openScriptsFolder`: create the directory if needed and
    /// open it in the platform file explorer. Launch failure is
    /// reported as `false` (the original ignores it).
    pub fn open_scripts_folder(&self) -> bool {
        if self.ensure_scripts_directory().is_err() {
            return false;
        }
        #[cfg(target_os = "windows")]
        let program = "explorer";
        #[cfg(target_os = "macos")]
        let program = "open";
        #[cfg(not(any(target_os = "windows", target_os = "macos")))]
        let program = "xdg-open";
        std::process::Command::new(program)
            .arg(&self.scripts_directory)
            .spawn()
            .is_ok()
    }

    /// The shared editor state scripts see as `app.map` etc. The
    /// GUI installs its live map/databases here before initialize;
    /// headless callers get an empty context (`app.hasMap()` false,
    /// as with no editor open in the original).
    /// `LuaOverlayManager::collectMapOverlayCommands` for the
    /// host canvas; callback errors go to the output log. Empty
    /// before `initialize` or while a script waits on a dialog
    /// (its thread owns the state, as the modal loop did).
    pub fn collect_overlay_commands(&self, view: &MapViewInfo) -> Vec<OverlayCommand> {
        if self.pending.is_some() {
            return Vec::new();
        }
        let Some(lua) = self.lua_state() else {
            return Vec::new();
        };
        let (commands, errors) = collect_overlay_commands(lua, &self.editor_context, view);
        for error in errors {
            self.log_output(&error, true);
        }
        commands
    }

    /// `LuaOverlayManager::updateMapOverlayHover` for the tile
    /// under the cursor; same gating as
    /// [`Self::collect_overlay_commands`].
    pub fn update_overlay_hover(&self, position: Position, screen: (i32, i32)) -> OverlayHover {
        if self.pending.is_some() {
            return OverlayHover::default();
        }
        let Some(lua) = self.lua_state() else {
            return OverlayHover::default();
        };
        let (hover, errors) = update_overlay_hover(lua, &self.editor_context, position, screen);
        for error in errors {
            self.log_output(&error, true);
        }
        hover
    }

    /// View-menu overlay toggles (`getMapOverlayShows`):
    /// `(label, overlay_id, enabled)` in registration order.
    pub fn overlay_shows(&self) -> Vec<(String, String, bool)> {
        self.editor_context
            .borrow()
            .overlay_shows
            .iter()
            .map(|show| (show.label.clone(), show.overlay_id.clone(), show.enabled))
            .collect()
    }

    /// `setMapOverlayShowEnabled` (View-menu toggle): fires the
    /// show's `ontoggle`, errors to the output log.
    pub fn set_overlay_show_enabled(&self, overlay_id: &str, enabled: bool) -> bool {
        let (updated, errors) = set_overlay_show_enabled(&self.editor_context, overlay_id, enabled);
        for error in errors {
            self.log_output(&error, true);
        }
        updated
    }

    /// Dynamic context-menu labels (`getContextMenuItems`), in
    /// registration order.
    pub fn context_menu_labels(&self) -> Vec<String> {
        self.editor_context
            .borrow()
            .context_menus
            .iter()
            .map(|(label, _)| label.clone())
            .collect()
    }

    /// Fire one dynamic context-menu item; errors to the log.
    pub fn click_context_menu(&self, index: usize, args: MultiValue) -> bool {
        let (clicked, errors) = click_context_menu(&self.editor_context, index, args);
        for error in errors {
            self.log_output(&error, true);
        }
        clicked
    }

    /// `LuaScriptManager::emit`; errors to the output log. No-op
    /// before `initialize`, as in the original.
    pub fn emit_event(&self, name: &str, args: MultiValue) {
        if !self.initialized {
            return;
        }
        for error in emit_event(&self.editor_context, name, args) {
            self.log_output(&error, true);
        }
    }

    /// `LuaScriptManager::emitCancellable`.
    pub fn emit_event_cancellable(&self, name: &str, args: MultiValue) -> bool {
        if !self.initialized {
            return false;
        }
        let (consumed, errors) = emit_event_cancellable(&self.editor_context, name, args);
        for error in errors {
            self.log_output(&error, true);
        }
        consumed
    }

    pub fn editor_context(&self) -> &SharedLuaEditorContext {
        &self.editor_context
    }

    pub fn set_editor_context(&mut self, context: SharedLuaEditorContext) {
        self.editor_context = context;
    }

    pub fn shutdown(&mut self) {
        if !self.initialized {
            return;
        }
        self.pending = None;
        self.autorun_queue.clear();
        self.scripts.clear();
        self.editor_context.borrow_mut().clear_callbacks();
        self.engine.shutdown();
        self.wire_print_output();
        self.initialized = false;
    }

    pub fn is_initialized(&self) -> bool {
        self.initialized
    }

    pub fn last_error(&self) -> &str {
        &self.last_error
    }

    pub fn scripts(&self) -> &[LuaScript] {
        &self.scripts
    }

    /// `getScript(filepath)`: index of the script with that path.
    pub fn script_index(&self, filepath: &str) -> Option<usize> {
        self.scripts.iter().position(|s| s.file_path() == filepath)
    }

    /// Output lines since the last drain, messages only.
    pub fn take_print_output(&self) -> Vec<String> {
        self.take_output_log()
            .into_iter()
            .map(|(message, _)| message)
            .collect()
    }

    /// Output lines since the last drain, with the error flag the
    /// scripts-window console colours by. Empty while an output
    /// callback is installed (lines go straight to it).
    pub fn take_output_log(&self) -> Vec<(String, bool)> {
        std::mem::take(&mut self.output_log.borrow_mut())
    }

    fn run_auto_scripts(&mut self) {
        self.autorun_queue = (0..self.scripts.len())
            .filter(|&index| {
                self.scripts[index].is_enabled() && self.scripts[index].should_auto_run()
            })
            .collect();
        self.drain_autorun_queue();
    }

    fn drain_autorun_queue(&mut self) {
        while self.pending.is_none() {
            let Some(index) = self.autorun_queue.pop_front() else {
                break;
            };
            let name = self.scripts[index].display_name().to_owned();
            let filepath = self.scripts[index].file_path().to_owned();
            if !self.execute_script_path_as(&filepath, Some(name.clone())) {
                let line = format!("AutoRun '{name}' error: {}", self.last_error);
                self.log_output(&line, true);
            }
        }
    }

    pub fn execute_script_path(&mut self, filepath: &str) -> bool {
        self.execute_script_path_as(filepath, None)
    }

    fn execute_script_path_as(&mut self, filepath: &str, autorun_name: Option<String>) -> bool {
        if !self.initialized {
            self.last_error = "Script manager not initialized".to_owned();
            return false;
        }
        if self.pending.is_some() {
            self.last_error = "A script is waiting for its dialog to close".to_owned();
            return false;
        }
        match self.engine.start_file_thread(filepath) {
            Ok(None) => true,
            Ok(Some((thread, yielded))) => {
                self.park_yielded(thread, yielded, filepath.to_owned(), autorun_name)
            }
            Err(error) => {
                self.last_error = error;
                false
            }
        }
    }

    /// `executeScript(index, errorOut)`: an invalid index or a
    /// disabled script reports through the returned error only
    /// and leaves `last_error` untouched (stale, as in the
    /// original); a failure inside the script sets both.
    pub fn execute_script_index(&mut self, index: usize) -> Result<(), String> {
        let Some(script) = self.scripts.get(index) else {
            return Err("Invalid script index".to_owned());
        };
        if !script.is_enabled() {
            return Err("Script is disabled".to_owned());
        }
        let filepath = script.file_path().to_owned();
        if self.execute_script_path(&filepath) {
            Ok(())
        } else {
            Err(self.last_error.clone())
        }
    }

    pub fn execute_script(&mut self, index: usize) -> bool {
        self.execute_script_index(index).is_ok()
    }

    pub fn set_script_enabled(&mut self, index: usize, enabled: bool) {
        if let Some(script) = self.scripts.get_mut(index) {
            script.set_enabled(enabled);
        }
    }

    pub fn is_script_enabled(&self, index: usize) -> bool {
        self.scripts.get(index).is_some_and(LuaScript::is_enabled)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discover_and_autorun() {
        let dir = std::env::temp_dir().join(format!("rme-lua-manager-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("hello.lua"),
            "-- @Autorun: true\nprint('Hello World!')\n",
        )
        .unwrap();
        std::fs::write(dir.join("manual.lua"), "print('manual')\n").unwrap();
        let mut manager = ScriptManager::new();
        // Invalid index reports through errorOut only;
        // `getLastError` stays stale (empty here).
        assert_eq!(
            manager.execute_script_index(0),
            Err("Invalid script index".to_owned())
        );
        assert_eq!(manager.last_error(), "");
        assert!(manager.initialize(&dir));
        assert_eq!(manager.scripts().len(), 2);
        assert_eq!(manager.take_print_output(), ["Hello World!"]);
        let manual = manager
            .scripts()
            .iter()
            .position(|s| s.display_name() == "manual")
            .unwrap();
        manager.set_script_enabled(manual, false);
        assert!(!manager.is_script_enabled(manual));
        assert_eq!(
            manager.execute_script_index(manual),
            Err("Script is disabled".to_owned())
        );
        assert_eq!(manager.last_error(), "");
        manager.set_script_enabled(manual, true);
        assert!(manager.execute_script(manual));
        assert_eq!(manager.take_print_output(), ["manual"]);
        manager.shutdown();
        assert!(!manager.is_initialized());
    }

    #[test]
    fn modal_dialog_suspends_and_resumes() {
        let dir = std::env::temp_dir().join(format!("rme-lua-dialog-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("gen.lua"),
            "local dlg = Dialog({title = 'Gen'})\n\
             dlg:number({id = 'n', value = 3})\n\
             dlg:button({id = 'go', onclick = function(d) d:close() end})\n\
             dlg:show()\n\
             print('n=' .. dlg.data.n)\n\
             local dlg2 = Dialog({title = 'Again'})\n\
             dlg2:button({id = 'ok', text = 'OK'})\n\
             dlg2:show()\n\
             print('done')\n",
        )
        .unwrap();
        std::fs::write(dir.join("other.lua"), "print('other')\n").unwrap();
        let mut manager = ScriptManager::new();
        assert!(manager.initialize(&dir));
        let gen = manager
            .scripts()
            .iter()
            .position(|s| s.display_name() == "gen")
            .unwrap();
        assert!(manager.execute_script(gen));
        assert!(manager.has_pending_script());
        // Another script cannot run while one waits.
        let other = 1 - gen;
        assert!(!manager.execute_script(other));
        assert!(manager.last_error().contains("waiting for its dialog"));
        // Host edits, clicks Go, resumes into the second dialog.
        let dialog = manager.pending_dialog().unwrap();
        assert_eq!(dialog.borrow().title, "Gen");
        {
            let mut state = dialog.borrow_mut();
            if let crate::dialog::DialogWidgetKind::Number { value, .. } =
                &mut state.widgets[0].kind
            {
                *value = 9.0;
            }
        }
        let lua = manager.lua_state().unwrap();
        crate::dialog::dialog_button_clicked(lua, &dialog, "go");
        assert!(manager.resume_pending_script());
        assert!(manager.has_pending_script());
        assert_eq!(manager.pending_dialog().unwrap().borrow().title, "Again");
        let dialog2 = manager.pending_dialog().unwrap();
        let lua = manager.lua_state().unwrap();
        crate::dialog::dialog_button_clicked(lua, &dialog2, "ok");
        assert!(manager.resume_pending_script());
        assert!(!manager.has_pending_script());
        assert_eq!(manager.take_print_output(), ["n=9.0", "done"]);
        manager.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn modal_dialog_yields_across_dofile() {
        let dir = std::env::temp_dir().join(format!("rme-lua-dofile-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("helper.lua"),
            "local dlg = Dialog({title = 'Helper'})\n\
             dlg:button({id = 'ok', text = 'OK'})\n\
             dlg:show()\n\
             print('helper done')\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("gen.lua"),
            "assert(dofile('helper.lua'))\nprint('gen done')\n",
        )
        .unwrap();
        let mut manager = ScriptManager::new();
        assert!(manager.initialize(&dir));
        let gen = manager
            .scripts()
            .iter()
            .position(|s| s.display_name() == "gen")
            .unwrap();
        assert!(manager.execute_script(gen));
        assert!(manager.has_pending_script(), "show in dofile suspends");
        let dialog = manager.pending_dialog().unwrap();
        assert_eq!(dialog.borrow().title, "Helper");
        let lua = manager.lua_state().unwrap();
        crate::dialog::dialog_button_clicked(lua, &dialog, "ok");
        assert!(manager.resume_pending_script());
        assert!(!manager.has_pending_script());
        assert_eq!(manager.take_print_output(), ["helper done", "gen done"]);
        manager.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn modal_alert_suspends_and_resumes_with_result() {
        let dir = std::env::temp_dir().join(format!("rme-lua-alert-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("ask.lua"),
            "local r = app.alert({title = 'Sure?', text = 'Go on?', buttons = {'No', 'Yes'}})\nprint('result=' .. r)\n",
        )
        .unwrap();
        let mut manager = ScriptManager::new();
        // A GUI host shows alerts modally.
        manager.editor_context().borrow_mut().alert_host = true;
        assert!(manager.initialize(&dir));
        assert!(manager.execute_script(0));
        assert!(manager.has_pending_script());
        let alert = manager.pending_alert().unwrap();
        assert_eq!(alert.title, "Sure?");
        // wx buttons are fixed labels; No maps to 2 wherever
        // it sits in the custom list.
        assert_eq!(alert.dialog_buttons(), [("Yes", 1), ("No", 2)]);
        assert!(manager.resume_pending_alert(2));
        assert!(!manager.has_pending_script());
        assert_eq!(manager.take_print_output(), ["result=2"]);
        manager.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn reload_rediscovers_clears_callbacks_and_logs_errors() {
        let dir = std::env::temp_dir().join(format!("rme-lua-reload-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("auto.lua"),
            "-- @Autorun: true\napp.addContextMenu('X', function() end)\n\
             app.events:on('tileChanged', function() end)\nprint('auto ran')\n",
        )
        .unwrap();
        std::fs::write(dir.join("broken.lua"), "-- @Autorun: true\nerror('boom')\n").unwrap();
        let mut manager = ScriptManager::new();
        assert!(manager.initialize(&dir));
        assert_eq!(manager.scripts_directory(), dir.as_path());
        assert_eq!(manager.editor_context().borrow().context_menus.len(), 1);
        assert_eq!(manager.editor_context().borrow().events.len(), 1);
        let log = manager.take_output_log();
        assert!(log.contains(&("auto ran".to_owned(), false)), "{log:?}");
        assert!(
            log.iter()
                .any(|(line, is_error)| *is_error && line.starts_with("AutoRun 'broken' error:")),
            "{log:?}"
        );
        // A script added on disk appears after reload; autorun
        // re-registers exactly once (callbacks cleared first).
        std::fs::write(dir.join("later.lua"), "print('later')\n").unwrap();
        manager.reload_scripts();
        assert_eq!(manager.scripts().len(), 3);
        assert_eq!(manager.editor_context().borrow().context_menus.len(), 1);
        assert_eq!(manager.editor_context().borrow().events.len(), 1);
        let later = manager
            .script_index(&dir.join("later.lua").to_string_lossy())
            .unwrap();
        assert!(manager.execute_script(later));
        // Output callback receives print + log lines directly.
        let seen: Rc<RefCell<Vec<(String, bool)>>> = Rc::new(RefCell::new(Vec::new()));
        let sink = Rc::clone(&seen);
        manager.set_output_callback(Some(Box::new(move |message, is_error| {
            sink.borrow_mut().push((message.to_owned(), is_error));
        })));
        assert!(manager.execute_script(later));
        manager.log_output("oops", true);
        manager.set_output_callback(None);
        assert_eq!(
            seen.borrow().as_slice(),
            [("later".to_owned(), false), ("oops".to_owned(), true)]
        );
        // ensure_scripts_directory creates a missing directory.
        let nested = dir.join("sub/scripts");
        let mut fresh = ScriptManager::new();
        assert!(fresh.initialize(&nested));
        assert!(nested.is_dir() || fresh.ensure_scripts_directory().is_ok());
        assert!(nested.is_dir());
        // Reload after shutdown still rescans (the panel is
        // reachable after a failed initialize): the list
        // repopulates, autorun attempts fail as not
        // initialized, and a disabled script still reports
        // "Script is disabled" before that check.
        manager.shutdown();
        assert!(manager.scripts().is_empty());
        manager.reload_scripts();
        assert_eq!(manager.scripts().len(), 3);
        let log = manager.take_output_log();
        assert!(
            log.iter().any(|(line, is_error)| *is_error
                && line == "AutoRun 'auto' error: Script manager not initialized"),
            "{log:?}"
        );
        assert_eq!(
            manager.execute_script_index(later),
            Err("Script manager not initialized".to_owned())
        );
        assert_eq!(manager.last_error(), "Script manager not initialized");
        manager.set_script_enabled(later, false);
        assert_eq!(
            manager.execute_script_index(later),
            Err("Script is disabled".to_owned())
        );
        // Reloading re-creates the scripts, so the disable
        // does not survive it.
        manager.reload_scripts();
        assert!(manager.is_script_enabled(later));
        let _ = manager.take_output_log();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
