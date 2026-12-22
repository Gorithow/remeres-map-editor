//! Script Manager window behaviour (`lua_scripts_window.cpp`, pane
//! created by `GUI::ShowScriptManagerWindow`): the button bar, the
//! Status/Title/Description/Author/Version/Shortcut list and the
//! dark monospace console, as headless state the GUI drives.
//!
//! Quirks kept from the original:
//! - The window is created once (right AUI pane, caption
//!   "Script Manager", close button, min 300x200, best 400x300);
//!   closing hides the pane, showing again re-runs
//!   `RefreshScriptList`. The output callback is installed in the
//!   constructor and cleared only in the destructor, so script
//!   output before the first show is dropped (`logOutput` with no
//!   callback) and output keeps landing in the console while the
//!   pane is hidden.
//! - `RefreshScriptList` deletes every row, so the selection is
//!   lost, but it never touches the Run button: its enabled state
//!   goes stale until the next selection event. The menu's
//!   "Reload Scripts" does not refresh the list at all, so rows
//!   stay stale until the pane is shown again.
//! - `LogMessage` appends `[HH:MM:SS] ` + the message verbatim
//!   (local time there, UTC in the GUI here), adding one `\n`
//!   only when the message does not already end with one; a
//!   multi-line message gets a single timestamp.
//! - `OnScriptCheckToggle` has no event-table entry, so the
//!   original cannot toggle a script from the list; the GUI's
//!   status-cell click is a documented extra driving
//!   [`LuaScriptsWindowState::toggle`].
//! - Column widths start at 40/70/150/70/40/50; a refresh with at
//!   least one script autosizes every column except Status (40)
//!   and Description (150, fixed).

/// AUI pane caption (`ShowScriptManagerWindow`).
pub const PANE_CAPTION: &str = "Script Manager";
/// AUI pane `MinSize(300, 200)`.
pub const PANE_MIN_SIZE: (i32, i32) = (300, 200);
/// AUI pane `BestSize(400, 300)`.
pub const PANE_BEST_SIZE: (i32, i32) = (400, 300);
/// Script list initial height (`wxSize(-1, 150)`); it then takes
/// half the spare vertical space (sizer proportion 1).
pub const LIST_INITIAL_HEIGHT: i32 = 150;
/// Console initial height (`wxSize(-1, 100)`), also proportion 1.
pub const CONSOLE_INITIAL_HEIGHT: i32 = 100;
/// Console font size (9 pt teletype).
pub const CONSOLE_FONT_SIZE: f32 = 9.0;
/// Console background `wxColour(30, 30, 30)`.
pub const CONSOLE_BACKGROUND: (u8, u8, u8) = (30, 30, 30);
/// Console normal text / disabled-row grey is separate:
/// normal text is `wxColour(200, 200, 200)`.
pub const CONSOLE_TEXT: (u8, u8, u8) = (200, 200, 200);
/// Console error text `wxColour(255, 100, 100)`.
pub const CONSOLE_ERROR_TEXT: (u8, u8, u8) = (255, 100, 100);
/// Disabled script row text `wxColour(128, 128, 128)`.
pub const DISABLED_ROW_TEXT: (u8, u8, u8) = (128, 128, 128);

/// One list column: header label, centred header/cells (Status
/// only) and the initial width from `InsertColumn`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScriptColumn {
    pub label: &'static str,
    pub centred: bool,
    pub initial_width: i32,
    /// `SetColumnWidth(wxLIST_AUTOSIZE)` on refresh when the list
    /// is non-empty (Title, Author, Version, Shortcut).
    pub autosize: bool,
}

/// The six `InsertColumn` calls, in order.
pub const SCRIPT_COLUMNS: [ScriptColumn; 6] = [
    ScriptColumn {
        label: "Status",
        centred: true,
        initial_width: 40,
        autosize: false,
    },
    ScriptColumn {
        label: "Title",
        centred: false,
        initial_width: 70,
        autosize: true,
    },
    ScriptColumn {
        label: "Description",
        centred: false,
        initial_width: 150,
        autosize: false,
    },
    ScriptColumn {
        label: "Author",
        centred: false,
        initial_width: 70,
        autosize: true,
    },
    ScriptColumn {
        label: "Version",
        centred: false,
        initial_width: 40,
        autosize: true,
    },
    ScriptColumn {
        label: "Shortcut",
        centred: false,
        initial_width: 50,
        autosize: true,
    },
];

/// Button bar, left to right; `Clear` sits after the stretch
/// spacer, at the right edge. `(label, tooltip)`.
pub const SCRIPT_BUTTONS: [(&str, &str); 4] = [
    ("Reload All", "Reload all scripts from disk"),
    ("Open Folder", "Open scripts folder in file explorer"),
    ("Run", "Run selected script"),
    ("Clear", "Clear console output"),
];

/// One script row as `RefreshScriptList` fills it from a
/// `LuaScript` (display name, description, author, version,
/// shortcut, enabled flag). The row's item data is its index.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScriptRow {
    pub enabled: bool,
    pub title: String,
    pub description: String,
    pub author: String,
    pub version: String,
    pub shortcut: String,
}

impl ScriptRow {
    /// The six cell texts; Status is `On`/`Off`.
    pub fn cells(&self) -> [&str; 6] {
        [
            if self.enabled { "On" } else { "Off" },
            &self.title,
            &self.description,
            &self.author,
            &self.version,
            &self.shortcut,
        ]
    }
}

/// What a run request (double-click / Run button) decides, before
/// the GUI logs and executes: `OnScriptActivated` and
/// `OnRunScript` share the shape.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScriptRunDecision {
    /// Log `Running: <name>` and execute this script index.
    Run(usize),
    /// Log `Script is disabled: <name>` as an error, run nothing.
    Disabled(String),
    /// No selection, or the row index is out of range: the
    /// original returns silently.
    Nothing,
}

/// `LuaScriptsWindow` state: whether the pane exists yet (the
/// constructor ran, so the output callback is installed), whether
/// it is currently shown, the snapshot rows from the last
/// `RefreshScriptList`, the single selection, the Run button's
/// enabled flag and the console segments `(text, is_error)` as
/// appended by `LogMessage`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LuaScriptsWindowState {
    pub created: bool,
    pub shown: bool,
    pub rows: Vec<ScriptRow>,
    pub selected: Option<usize>,
    pub run_enabled: bool,
    pub console: Vec<(String, bool)>,
}

impl LuaScriptsWindowState {
    pub fn new() -> Self {
        Self::default()
    }

    /// `GUI::ShowScriptManagerWindow`: create on first show
    /// (installing the output callback), re-show afterwards;
    /// either way the list refreshes. Returns whether this call
    /// created the window, so the GUI installs the callback (and
    /// drops output collected before it existed) exactly then.
    pub fn show(&mut self, rows: Vec<ScriptRow>) -> bool {
        let created_now = !self.created;
        self.created = true;
        self.shown = true;
        self.refresh(rows);
        created_now
    }

    /// The AUI close button hides the pane; the window, its
    /// console and the output callback all survive.
    pub fn hide(&mut self) {
        self.shown = false;
    }

    /// `RefreshScriptList`: replace every row and lose the
    /// selection; the Run button keeps its stale enabled state.
    pub fn refresh(&mut self, rows: Vec<ScriptRow>) {
        self.rows = rows;
        self.selected = None;
    }

    /// Column widths after the last refresh, given the measured
    /// text width of each cell/header the GUI can supply:
    /// `measure(column, text) -> px`. Autosize columns take the
    /// widest of header and cells (only when rows exist, as the
    /// original guards on `!scripts.empty()`); Status and
    /// Description keep their fixed widths. Padding is the
    /// caller's, folded into `measure`.
    pub fn column_widths(&self, measure: impl Fn(usize, &str) -> i32) -> [i32; 6] {
        let mut widths = [0; 6];
        for (column, spec) in SCRIPT_COLUMNS.iter().enumerate() {
            widths[column] = spec.initial_width;
            if spec.autosize && !self.rows.is_empty() {
                let mut widest = measure(column, spec.label);
                for row in &self.rows {
                    widest = widest.max(measure(column, row.cells()[column]));
                }
                widths[column] = widest;
            }
        }
        widths
    }

    /// `OnScriptSelected`: a negative index disables Run; a valid
    /// row enables Run exactly when its script is enabled (an
    /// out-of-range script index disables it). Selection itself
    /// is the list control's, recorded here.
    pub fn select(&mut self, index: Option<usize>) {
        self.selected = index;
        self.run_enabled = index
            .and_then(|index| self.rows.get(index))
            .is_some_and(|row| row.enabled);
    }

    /// Deselection has no event-table entry, so Run keeps its
    /// state while the selection clears.
    pub fn deselect(&mut self) {
        self.selected = None;
    }

    /// `UpdateScriptState`: rewrite one row's Status cell and
    /// colour from its enabled flag; out-of-range is ignored.
    pub fn update_script_state(&mut self, index: usize, enabled: bool) {
        if let Some(row) = self.rows.get_mut(index) {
            row.enabled = enabled;
        }
    }

    /// `OnScriptCheckToggle` (unwired in the original; the GUI's
    /// status-cell extra): flip the row, update its state, and
    /// return the new enabled flag for `setScriptEnabled`.
    /// Out-of-range returns `None`.
    pub fn toggle(&mut self, index: usize) -> Option<bool> {
        let row = self.rows.get_mut(index)?;
        row.enabled = !row.enabled;
        Some(row.enabled)
    }

    /// `OnScriptActivated` (double-click on a row).
    pub fn activated(&self, index: usize) -> ScriptRunDecision {
        match self.rows.get(index) {
            Some(row) if row.enabled => ScriptRunDecision::Run(index),
            Some(row) => ScriptRunDecision::Disabled(row.title.clone()),
            None => ScriptRunDecision::Nothing,
        }
    }

    /// `OnRunScript` (Run button): the selected row, if any.
    pub fn run_selected(&self) -> ScriptRunDecision {
        match self.selected {
            Some(index) => self.activated(index),
            None => ScriptRunDecision::Nothing,
        }
    }

    /// `LogMessage` at an explicit clock reading: append
    /// `[HH:MM:SS] ` + message verbatim, plus one `\n` when the
    /// message does not end with one. No-op before the window
    /// exists (there is no console to append to).
    pub fn log_message_at(&mut self, message: &str, is_error: bool, clock: (u64, u64, u64)) {
        if !self.created {
            return;
        }
        let (h, m, s) = clock;
        let mut text = format!("[{h:02}:{m:02}:{s:02}] {message}");
        if !message.ends_with('\n') {
            text.push('\n');
        }
        self.console.push((text, is_error));
    }

    /// `ClearConsole`.
    pub fn clear_console(&mut self) {
        self.console.clear();
    }

    /// The console as the text control holds it: every appended
    /// segment concatenated.
    pub fn console_text(&self) -> String {
        self.console.iter().map(|(text, _)| text.as_str()).collect()
    }
}

/// `OnReloadScripts` log lines around the reload itself:
/// `Reloading scripts...` before, and
/// `Scripts reloaded. Found <n> scripts.` after (the original's
/// `%zu` wording, singular included).
pub fn reload_log_lines(found: usize) -> (String, String) {
    (
        "Reloading scripts...".to_owned(),
        format!("Scripts reloaded. Found {found} scripts."),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(enabled: bool, title: &str) -> ScriptRow {
        ScriptRow {
            enabled,
            title: title.to_owned(),
            description: "does things".to_owned(),
            author: "Filip".to_owned(),
            version: "1.0".to_owned(),
            shortcut: "Ctrl+1".to_owned(),
        }
    }

    #[test]
    fn show_creates_once_and_refresh_loses_selection_not_run_state() {
        let mut window = LuaScriptsWindowState::new();
        assert!(window.show(vec![row(true, "A"), row(false, "B")]));
        window.select(Some(0));
        assert!(window.run_enabled);
        window.hide();
        assert!(!window.shown);
        // Re-show refreshes: selection gone, Run stays enabled
        // (stale), the window is not recreated.
        assert!(!window.show(vec![row(false, "A")]));
        assert_eq!(window.selected, None);
        assert!(window.run_enabled);
        assert_eq!(window.rows.len(), 1);
    }

    #[test]
    fn selection_drives_run_button_and_deselect_is_silent() {
        let mut window = LuaScriptsWindowState::new();
        window.show(vec![row(true, "A"), row(false, "B")]);
        assert!(!window.run_enabled, "Run starts disabled");
        window.select(Some(1));
        assert!(!window.run_enabled, "disabled script cannot run");
        window.select(Some(0));
        assert!(window.run_enabled);
        window.deselect();
        assert_eq!(window.selected, None);
        assert!(window.run_enabled, "no deselect handler in original");
        window.select(None);
        assert!(!window.run_enabled, "negative index disables Run");
        window.select(Some(9));
        assert!(!window.run_enabled, "out-of-range disables Run");
    }

    #[test]
    fn run_decisions_match_activated_and_run_button() {
        let mut window = LuaScriptsWindowState::new();
        window.show(vec![row(true, "A"), row(false, "B")]);
        assert_eq!(window.run_selected(), ScriptRunDecision::Nothing);
        assert_eq!(window.activated(0), ScriptRunDecision::Run(0));
        assert_eq!(
            window.activated(1),
            ScriptRunDecision::Disabled("B".to_owned())
        );
        assert_eq!(window.activated(2), ScriptRunDecision::Nothing);
        window.select(Some(1));
        assert_eq!(
            window.run_selected(),
            ScriptRunDecision::Disabled("B".to_owned())
        );
    }

    #[test]
    fn log_message_appends_verbatim_with_one_timestamp() {
        let mut window = LuaScriptsWindowState::new();
        window.log_message_at("before creation", false, (1, 2, 3));
        assert!(window.console.is_empty(), "no console before creation");
        window.show(Vec::new());
        window.log_message_at("hello", false, (1, 2, 3));
        window.log_message_at("multi\nline\n", true, (23, 59, 58));
        window.log_message_at("trailing\n\n", false, (0, 0, 0));
        window.log_message_at("", false, (0, 0, 1));
        assert_eq!(
            window.console_text(),
            "[01:02:03] hello\n[23:59:58] multi\nline\n[00:00:00] trailing\n\n[00:00:01] \n"
        );
        assert_eq!(
            window.console.iter().map(|(_, e)| *e).collect::<Vec<_>>(),
            vec![false, true, false, false]
        );
        window.clear_console();
        assert!(window.console_text().is_empty());
    }

    #[test]
    fn column_widths_autosize_except_status_and_description() {
        let mut window = LuaScriptsWindowState::new();
        let measure = |_: usize, text: &str| text.len() as i32 * 10;
        window.show(Vec::new());
        assert_eq!(
            window.column_widths(measure),
            [40, 70, 150, 70, 40, 50],
            "empty list keeps initial widths"
        );
        window.refresh(vec![row(true, "Longer Title")]);
        // Title 12 chars, Author "Filip" vs header 6, Version
        // header 7, Shortcut header 8; Status/Description fixed.
        assert_eq!(window.column_widths(measure), [40, 120, 150, 60, 70, 80]);
    }

    #[test]
    fn toggle_and_update_script_state_bounds() {
        let mut window = LuaScriptsWindowState::new();
        window.show(vec![row(true, "A")]);
        assert_eq!(window.rows[0].cells()[0], "On");
        assert_eq!(window.toggle(0), Some(false));
        assert_eq!(window.rows[0].cells()[0], "Off");
        assert_eq!(window.toggle(3), None);
        window.update_script_state(0, true);
        assert!(window.rows[0].enabled);
        window.update_script_state(3, false);
        assert!(window.rows[0].enabled);
    }

    #[test]
    fn reload_log_lines_original_wording() {
        assert_eq!(
            reload_log_lines(1),
            (
                "Reloading scripts...".to_owned(),
                "Scripts reloaded. Found 1 scripts.".to_owned()
            )
        );
    }
}
