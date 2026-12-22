//! Port of `sqlite_materials_inspector.cpp/h`: the read-only
//! "SQLite Materials Inspector" dialog over the brush database.
//! The formatting helpers and the reload/selection state machine
//! live here headlessly; `rme-app` draws the notebook (Summary /
//! Brushes / Tilesets) around them.
//!
//! Like the original, the inspector opens its own read-only
//! connection to the main database path (`g_brush_database`'s
//! path, set when the background bootstrap initializes it), so it
//! never writes. With no main database open the app passes no
//! path and the dialog shows the original "not open" summary.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use crate::brush_database::{
    BrushDatabase, BrushRecord, BrushStorageRecord, MaterialsDatabaseAuditReport,
    TilesetStorageRecord,
};

/// Dialog title (`wxDialog` caption).
pub const INSPECTOR_TITLE: &str = "SQLite Materials Inspector";

/// Dialog size in the original (`wxSize(1000, 700)`, resizable).
pub const INSPECTOR_DEFAULT_SIZE: [f32; 2] = [1000.0, 700.0];

/// Splitter position in both list/details panes
/// (`SplitVertically(..., FromDIP(280))`).
pub const INSPECTOR_LIST_PANE_WIDTH: f32 = 280.0;

/// Minimum splitter pane size (`SetMinimumPaneSize(FromDIP(180))`).
pub const INSPECTOR_MIN_PANE_WIDTH: f32 = 180.0;

/// Brush types in the dialog's choice control, in original order.
pub const INSPECTOR_BRUSH_TYPES: [&str; 5] = ["ground", "wall", "doodad", "carpet", "table"];

/// Shown in all three panes while the background bootstrap import
/// runs (`ReloadData`'s first branch).
pub const BOOTSTRAP_RUNNING_MESSAGE: &str = "SQLite materials database is currently being built in background. Please reopen or reload this inspector when the bootstrap import finishes.";

/// Summary when the main brush database is not open.
pub const DATABASE_NOT_OPEN_MESSAGE: &str = "SQLite brush database is not open.";

fn bool_to_text(value: bool) -> &'static str {
    if value {
        "yes"
    } else {
        "no"
    }
}

/// `FormatAuditReport`: the Summary tab text.
pub fn format_audit_report(
    database_path: &Path,
    schema_version: i32,
    report: &MaterialsDatabaseAuditReport,
) -> String {
    let mut text = String::new();
    let _ = writeln!(text, "Database: {}", database_path.display());
    let _ = writeln!(text, "Schema version: {schema_version}");
    text.push('\n');
    let _ = writeln!(text, "Brushes: {}", report.brush_count);
    let _ = writeln!(text, "Border sets: {}", report.border_set_count);
    let _ = writeln!(text, "Tilesets: {}", report.tileset_count);
    let _ = writeln!(text, "Tileset sections: {}", report.tileset_section_count);
    let _ = writeln!(text, "Tileset entries: {}", report.tileset_entry_count);
    text.push('\n');
    let _ = writeln!(
        text,
        "Unresolved ground targets: {}",
        report.unresolved_ground_targets
    );
    let _ = writeln!(
        text,
        "Unresolved brush links: {}",
        report.unresolved_brush_links
    );
    let _ = writeln!(
        text,
        "Unresolved tileset entries: {}",
        report.unresolved_tileset_entries
    );
    text.push('\n');
    text.push_str("Brush counts by type:\n");
    for type_count in &report.brush_type_counts {
        let _ = writeln!(text, "  - {}: {}", type_count.brush_type, type_count.count);
    }
    text
}

/// `FormatBrushDetails`: the Brushes tab detail text.
pub fn format_brush_details(storage: &BrushStorageRecord) -> String {
    let brush = &storage.brush;
    let mut text = String::new();
    let _ = writeln!(text, "Name: {}", brush.name);
    let _ = writeln!(text, "Type: {}", brush.brush_type);
    let _ = writeln!(text, "ID: {}", brush.id);
    let _ = writeln!(text, "Source: {}", brush.source_file);
    text.push('\n');
    let _ = writeln!(text, "lookId: {}", brush.look_id);
    let _ = writeln!(text, "serverLookId: {}", brush.server_look_id);
    let _ = writeln!(text, "zOrder: {}", brush.z_order);
    let _ = writeln!(text, "thickness: {}", brush.thickness);
    let _ = writeln!(text, "thicknessCeiling: {}", brush.thickness_ceiling);
    text.push('\n');
    text.push_str("Flags:\n");
    let _ = writeln!(text, "  draggable: {}", bool_to_text(brush.draggable));
    let _ = writeln!(text, "  onBlocking: {}", bool_to_text(brush.on_blocking));
    let _ = writeln!(text, "  onDuplicate: {}", bool_to_text(brush.on_duplicate));
    let _ = writeln!(text, "  redoBorders: {}", bool_to_text(brush.redo_borders));
    let _ = writeln!(text, "  randomize: {}", bool_to_text(brush.randomize));
    let _ = writeln!(text, "  oneSize: {}", bool_to_text(brush.one_size));
    let _ = writeln!(
        text,
        "  soloOptional: {}",
        bool_to_text(brush.solo_optional)
    );
    text.push('\n');

    let _ = writeln!(text, "Brush items: {}", storage.items.len());
    for item in &storage.items {
        let _ = writeln!(
            text,
            "  - item={} chance={} sort={}",
            item.item_id, item.chance, item.sort_order
        );
    }
    let _ = writeln!(text, "\nGround borders: {}", storage.borders.len());
    for border in &storage.borders {
        let _ = writeln!(
            text,
            "  - role={} align={} targetMode={} targetBrush={} borderSetId={} cases={}",
            border.border_role,
            border.align,
            border.target_mode,
            border.target_brush_name,
            border.border_set_id,
            border.cases.len()
        );
    }
    let _ = writeln!(text, "\nLinks: {}", storage.links.len());
    for link in &storage.links {
        let _ = writeln!(
            text,
            "  - {} -> {} (id={})",
            link.relation_type, link.target_brush_name, link.target_brush_id
        );
    }
    let _ = writeln!(text, "\nWall parts: {}", storage.wall_parts.len());
    for part in &storage.wall_parts {
        let _ = writeln!(
            text,
            "  - {} items={} doors={}",
            part.part_type,
            part.items.len(),
            part.doors.len()
        );
    }
    let _ = writeln!(text, "\nCarpet nodes: {}", storage.carpet_nodes.len());
    for node in &storage.carpet_nodes {
        let _ = writeln!(text, "  - align={} items={}", node.align, node.items.len());
    }
    let _ = writeln!(text, "\nTable nodes: {}", storage.table_nodes.len());
    for node in &storage.table_nodes {
        let _ = writeln!(text, "  - align={} items={}", node.align, node.items.len());
    }
    let _ = writeln!(
        text,
        "\nDoodad alternatives: {}",
        storage.doodad_alternatives.len()
    );
    for alternative in &storage.doodad_alternatives {
        let _ = writeln!(
            text,
            "  - singleItems={} composites={}",
            alternative.single_items.len(),
            alternative.composites.len()
        );
    }
    text
}

/// `FormatTilesetDetails`: the Tilesets tab detail text.
pub fn format_tileset_details(tileset: &TilesetStorageRecord) -> String {
    let mut text = String::new();
    let _ = writeln!(text, "Name: {}", tileset.name);
    let _ = writeln!(text, "Source: {}", tileset.source_file);
    let _ = writeln!(text, "Sections: {}", tileset.sections.len());
    text.push('\n');
    for section in &tileset.sections {
        let _ = writeln!(
            text,
            "[{}] entries={}",
            section.section_type,
            section.entries.len()
        );
        for entry in &section.entries {
            let _ = write!(text, "  - kind={}", entry.entry_kind);
            if !entry.brush_name.is_empty() {
                let _ = write!(text, " brush={}", entry.brush_name);
            }
            if entry.item_id > 0 {
                let _ = write!(text, " item={}", entry.item_id);
            }
            if entry.from_item_id > 0 || entry.to_item_id > 0 {
                let _ = write!(text, " range={}-{}", entry.from_item_id, entry.to_item_id);
            }
            if !entry.after_brush_name.is_empty() {
                let _ = write!(text, " after={}", entry.after_brush_name);
            }
            if entry.after_item_id > 0 {
                let _ = write!(text, " afterItem={}", entry.after_item_id);
            }
            text.push('\n');
        }
        text.push('\n');
    }
    text
}

/// The dialog's state (`SQLiteMaterialsInspectorDialog` members):
/// its own read-only database connection plus the three panes'
/// contents. `reload` mirrors `ReloadData`; the `select_*` /
/// `set_brush_type` methods mirror the `Refresh*` handlers.
#[derive(Default)]
pub struct SqliteMaterialsInspector {
    database: BrushDatabase,
    audit_report: MaterialsDatabaseAuditReport,
    pub summary: String,
    /// Index into [`INSPECTOR_BRUSH_TYPES`]; the choice starts on
    /// "ground" as in the original.
    pub brush_type_index: usize,
    pub current_brushes: Vec<BrushRecord>,
    pub selected_brush: Option<usize>,
    pub brush_details: String,
    pub tilesets: Vec<TilesetStorageRecord>,
    pub selected_tileset: Option<usize>,
    pub tileset_details: String,
}

impl SqliteMaterialsInspector {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn brush_type(&self) -> &'static str {
        INSPECTOR_BRUSH_TYPES[self.brush_type_index.min(INSPECTOR_BRUSH_TYPES.len() - 1)]
    }

    /// `ReloadData`. `main_database_path` is the main brush
    /// database's path (`g_brush_database.getDatabasePath()`), or
    /// `None` when it is not open.
    pub fn reload(&mut self, bootstrap_running: bool, main_database_path: Option<&Path>) {
        if bootstrap_running {
            self.reset(
                BOOTSTRAP_RUNNING_MESSAGE,
                BOOTSTRAP_RUNNING_MESSAGE,
                BOOTSTRAP_RUNNING_MESSAGE,
            );
            return;
        }
        let Some(path) = main_database_path else {
            self.reset(DATABASE_NOT_OPEN_MESSAGE, "", "");
            self.database.close();
            return;
        };
        if let Err(error) = self.database.open_read_only(path) {
            self.reset(&error.clone(), &error.clone(), &error);
            return;
        }
        match self.database.generate_audit_report() {
            Ok(report) => self.audit_report = report,
            Err(error) => {
                self.reset(&error.clone(), &error.clone(), &error);
                return;
            }
        }
        match self.database.get_all_tilesets() {
            Ok(tilesets) => self.tilesets = tilesets,
            Err(error) => {
                self.reset(&error.clone(), &error.clone(), &error);
                return;
            }
        }
        self.refresh_summary();
        self.refresh_brush_list();
        self.refresh_tileset_list();
    }

    fn reset(&mut self, summary: &str, brush_details: &str, tileset_details: &str) {
        self.current_brushes.clear();
        self.tilesets.clear();
        self.selected_brush = None;
        self.selected_tileset = None;
        self.brush_details = brush_details.to_owned();
        self.tileset_details = tileset_details.to_owned();
        self.summary = summary.to_owned();
    }

    fn refresh_summary(&mut self) {
        let path: PathBuf = self.database.database_path().to_owned();
        let version = self.database.expected_schema_version();
        self.summary = format_audit_report(&path, version, &self.audit_report);
    }

    /// `RefreshBrushList`: list brushes of the chosen type and
    /// select the first, showing its details.
    pub fn refresh_brush_list(&mut self) {
        self.current_brushes.clear();
        self.selected_brush = None;
        self.brush_details.clear();
        match self.database.list_brushes_by_type(self.brush_type()) {
            Ok(brushes) => self.current_brushes = brushes,
            Err(error) => {
                self.brush_details = error;
                return;
            }
        }
        if !self.current_brushes.is_empty() {
            self.selected_brush = Some(0);
            self.refresh_brush_details();
        }
    }

    /// The brush-type choice handler.
    pub fn set_brush_type(&mut self, index: usize) {
        self.brush_type_index = index.min(INSPECTOR_BRUSH_TYPES.len() - 1);
        self.refresh_brush_list();
    }

    /// The brush list selection handler (`RefreshBrushDetails`).
    pub fn select_brush(&mut self, index: usize) {
        // `RefreshBrushDetails` with `wxNOT_FOUND` / an index past
        // the list clears the details and shows nothing.
        self.selected_brush = (index < self.current_brushes.len()).then_some(index);
        self.refresh_brush_details();
    }

    fn refresh_brush_details(&mut self) {
        self.brush_details.clear();
        let Some(brush) = self
            .selected_brush
            .and_then(|index| self.current_brushes.get(index))
        else {
            return;
        };
        let brush_id = brush.id;
        match self.database.get_complete_brush_by_id(brush_id) {
            Ok(storage) => self.brush_details = format_brush_details(&storage),
            Err(error) => self.brush_details = error,
        }
    }

    /// `RefreshTilesetList`: select the first tileset, showing its
    /// details.
    pub fn refresh_tileset_list(&mut self) {
        self.selected_tileset = None;
        self.tileset_details.clear();
        if !self.tilesets.is_empty() {
            self.selected_tileset = Some(0);
            self.refresh_tileset_details();
        }
    }

    /// The tileset list selection handler
    /// (`RefreshTilesetDetails`).
    pub fn select_tileset(&mut self, index: usize) {
        self.selected_tileset = (index < self.tilesets.len()).then_some(index);
        self.refresh_tileset_details();
    }

    fn refresh_tileset_details(&mut self) {
        self.tileset_details.clear();
        if let Some(tileset) = self
            .selected_tileset
            .and_then(|index| self.tilesets.get(index))
        {
            self.tileset_details = format_tileset_details(tileset);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::brush_database::{
        BrushItemRecord, BrushLinkRecord, TilesetEntryRecord, TilesetSectionRecord,
    };
    use std::sync::atomic::{AtomicUsize, Ordering};

    static COUNTER: AtomicUsize = AtomicUsize::new(0);

    fn temp_db_path(name: &str) -> PathBuf {
        let unique = COUNTER.fetch_add(1, Ordering::SeqCst);
        std::env::temp_dir().join(format!(
            "rme-sqlite-inspector-{name}-{}-{unique}.db",
            std::process::id()
        ))
    }

    fn cleanup(path: &Path) {
        for suffix in ["", "-wal", "-shm"] {
            let mut candidate = path.as_os_str().to_owned();
            candidate.push(suffix);
            let _ = std::fs::remove_file(PathBuf::from(candidate));
        }
    }

    /// A database with one ground brush (items + a friend link),
    /// one wall brush and one tileset, built through the same
    /// repositories the import will use.
    fn populated(name: &str) -> PathBuf {
        let path = temp_db_path(name);
        cleanup(&path);
        let mut db = BrushDatabase::new();
        db.initialize(&path).unwrap();
        let grass = BrushRecord {
            name: "grass".into(),
            brush_type: "ground".into(),
            look_id: 4526,
            source_file: "grounds.xml".into(),
            draggable: true,
            ..BrushRecord::default()
        };
        let grass_id = db.upsert_brush(&grass).unwrap();
        db.replace_brush_items(
            grass_id,
            &[
                BrushItemRecord {
                    brush_id: grass_id,
                    item_id: 4526,
                    chance: 100,
                    sort_order: 0,
                },
                BrushItemRecord {
                    brush_id: grass_id,
                    item_id: 4527,
                    chance: 50,
                    sort_order: 1,
                },
            ],
        )
        .unwrap();
        db.replace_brush_links(
            grass_id,
            &[BrushLinkRecord {
                brush_id: grass_id,
                target_brush_id: 0,
                target_brush_name: "dirt".into(),
                relation_type: "friend".into(),
                sort_order: 0,
            }],
        )
        .unwrap();
        let wall = BrushRecord {
            name: "brick wall".into(),
            brush_type: "wall".into(),
            ..BrushRecord::default()
        };
        db.upsert_brush(&wall).unwrap();
        db.replace_all_tilesets(&[TilesetStorageRecord {
            name: "Terrain".into(),
            source_file: "tilesets.xml".into(),
            sections: vec![TilesetSectionRecord {
                section_type: "terrain".into(),
                sort_order: 0,
                entries: vec![
                    TilesetEntryRecord {
                        entry_kind: "brush".into(),
                        brush_name: "grass".into(),
                        ..TilesetEntryRecord::default()
                    },
                    TilesetEntryRecord {
                        entry_kind: "item".into(),
                        item_id: 4526,
                        after_brush_name: "grass".into(),
                        ..TilesetEntryRecord::default()
                    },
                    TilesetEntryRecord {
                        entry_kind: "range".into(),
                        from_item_id: 100,
                        to_item_id: 110,
                        after_item_id: 99,
                        ..TilesetEntryRecord::default()
                    },
                ],
            }],
        }])
        .unwrap();
        db.close();
        path
    }

    #[test]
    fn reload_populates_summary_brushes_and_tilesets() {
        let path = populated("reload");
        let mut inspector = SqliteMaterialsInspector::new();
        inspector.reload(false, Some(&path));

        assert!(inspector.summary.starts_with(&format!(
            "Database: {}\nSchema version: 6\n\n",
            path.display()
        )));
        assert!(inspector.summary.contains("Brushes: 2\n"));
        assert!(inspector.summary.contains("Tilesets: 1\n"));
        assert!(inspector.summary.contains("Tileset entries: 3\n"));
        assert!(inspector.summary.contains("  - ground: 1\n"));
        assert!(inspector.summary.contains("  - wall: 1\n"));

        // Ground is the default type; the first brush is selected
        // with its details shown.
        assert_eq!(inspector.brush_type(), "ground");
        assert_eq!(inspector.current_brushes.len(), 1);
        assert_eq!(inspector.selected_brush, Some(0));
        assert!(inspector
            .brush_details
            .starts_with("Name: grass\nType: ground\n"));
        assert!(inspector.brush_details.contains("Source: grounds.xml\n"));
        assert!(inspector.brush_details.contains("  draggable: yes\n"));
        assert!(inspector.brush_details.contains("  randomize: no\n"));
        assert!(inspector.brush_details.contains("Brush items: 2\n"));
        assert!(inspector
            .brush_details
            .contains("  - item=4526 chance=100 sort=0\n"));
        assert!(inspector.brush_details.contains("Links: 1\n"));
        assert!(inspector.brush_details.contains("  - friend -> dirt (id="));

        assert_eq!(inspector.tilesets.len(), 1);
        assert_eq!(inspector.selected_tileset, Some(0));
        assert!(inspector
            .tileset_details
            .starts_with("Name: Terrain\nSource: tilesets.xml\nSections: 1\n\n"));
        assert!(inspector
            .tileset_details
            .contains("[terrain] entries=3\n  - kind=brush brush=grass\n"));
        assert!(inspector
            .tileset_details
            .contains("  - kind=item item=4526 after=grass\n"));
        assert!(inspector
            .tileset_details
            .contains("  - kind=range range=100-110 afterItem=99\n"));

        // Switching type re-lists and re-selects.
        inspector.set_brush_type(1);
        assert_eq!(inspector.brush_type(), "wall");
        assert_eq!(inspector.current_brushes.len(), 1);
        assert!(inspector.brush_details.contains("Name: brick wall\n"));
        // A type with no brushes leaves the details empty.
        inspector.set_brush_type(2);
        assert!(inspector.current_brushes.is_empty());
        assert_eq!(inspector.selected_brush, None);
        assert!(inspector.brush_details.is_empty());
        cleanup(&path);
    }

    #[test]
    fn reload_branches_bootstrap_not_open_and_error() {
        let path = populated("branches");
        let mut inspector = SqliteMaterialsInspector::new();
        inspector.reload(false, Some(&path));
        assert!(!inspector.current_brushes.is_empty());

        // Bootstrap running: the message fills all three panes and
        // the lists clear.
        inspector.reload(true, Some(&path));
        assert_eq!(inspector.summary, BOOTSTRAP_RUNNING_MESSAGE);
        assert_eq!(inspector.brush_details, BOOTSTRAP_RUNNING_MESSAGE);
        assert_eq!(inspector.tileset_details, BOOTSTRAP_RUNNING_MESSAGE);
        assert!(inspector.current_brushes.is_empty());
        assert!(inspector.tilesets.is_empty());

        // Main database not open: summary only, details empty.
        inspector.reload(false, None);
        assert_eq!(inspector.summary, DATABASE_NOT_OPEN_MESSAGE);
        assert!(inspector.brush_details.is_empty());
        assert!(inspector.tileset_details.is_empty());

        // A missing file fails the read-only open; the error fills
        // all three panes.
        let missing = temp_db_path("missing");
        cleanup(&missing);
        inspector.reload(false, Some(&missing));
        assert!(!inspector.summary.is_empty());
        assert_eq!(inspector.summary, inspector.brush_details);
        assert_eq!(inspector.summary, inspector.tileset_details);
        cleanup(&path);
    }

    #[test]
    fn format_helpers_match_original_shape() {
        let report = MaterialsDatabaseAuditReport::default();
        assert_eq!(
            format_audit_report(Path::new("/data/materials.db"), 6, &report),
            "Database: /data/materials.db\nSchema version: 6\n\n\
             Brushes: 0\nBorder sets: 0\nTilesets: 0\nTileset sections: 0\n\
             Tileset entries: 0\n\nUnresolved ground targets: 0\n\
             Unresolved brush links: 0\nUnresolved tileset entries: 0\n\n\
             Brush counts by type:\n"
        );
        let storage = BrushStorageRecord::default();
        let details = format_brush_details(&storage);
        assert!(details.ends_with(
            "Brush items: 0\n\nGround borders: 0\n\nLinks: 0\n\nWall parts: 0\n\n\
             Carpet nodes: 0\n\nTable nodes: 0\n\nDoodad alternatives: 0\n"
        ));
        assert_eq!(
            format_tileset_details(&TilesetStorageRecord::default()),
            "Name: \nSource: \nSections: 0\n\n"
        );
    }

    #[test]
    fn reload_preserves_brush_type_and_selection_errors_surface() {
        let path = populated("preserve");
        let mut inspector = SqliteMaterialsInspector::new();
        inspector.reload(false, Some(&path));
        inspector.set_brush_type(1);
        assert!(inspector.brush_details.contains("Name: brick wall\n"));
        // `ReloadData` re-lists the choice's current type; only a
        // fresh dialog starts back on "ground".
        inspector.reload(false, Some(&path));
        assert_eq!(inspector.brush_type(), "wall");
        assert!(inspector.brush_details.contains("Name: brick wall\n"));
        let summary = inspector.summary.clone();
        let tileset_details = inspector.tileset_details.clone();

        // Out-of-range selections clear the details, like
        // `wxNOT_FOUND` in the original handlers.
        inspector.select_brush(99);
        assert_eq!(inspector.selected_brush, None);
        assert!(inspector.brush_details.is_empty());
        inspector.select_tileset(99);
        assert_eq!(inspector.selected_tileset, None);
        assert!(inspector.tileset_details.is_empty());
        inspector.select_tileset(0);
        assert_eq!(inspector.tileset_details, tileset_details);

        // The brush vanishing under the dialog makes
        // `getCompleteBrushById` fail into the details pane only.
        let connection = rusqlite::Connection::open(&path).unwrap();
        connection
            .execute("DELETE FROM brushes WHERE type = 'wall'", [])
            .unwrap();
        drop(connection);
        inspector.select_brush(0);
        assert!(!inspector.brush_details.is_empty());
        assert!(!inspector.brush_details.contains("Name:"));
        assert_eq!(inspector.summary, summary);

        // A failing `listBrushesByType` likewise leaves the
        // summary and tilesets standing, list empty.
        let connection = rusqlite::Connection::open(&path).unwrap();
        connection.execute("DROP TABLE brushes", []).unwrap();
        drop(connection);
        inspector.set_brush_type(0);
        assert!(inspector.current_brushes.is_empty());
        assert_eq!(inspector.selected_brush, None);
        assert!(!inspector.brush_details.is_empty());
        assert_eq!(inspector.summary, summary);
        assert_eq!(inspector.tileset_details, tileset_details);
        cleanup(&path);
    }

    #[test]
    fn corrupt_database_fails_audit_into_all_panes() {
        let path = temp_db_path("corrupt");
        cleanup(&path);
        std::fs::write(&path, b"this is not a sqlite database").unwrap();
        let mut inspector = SqliteMaterialsInspector::new();
        inspector.reload(false, Some(&path));
        assert!(!inspector.summary.is_empty());
        assert_ne!(inspector.summary, DATABASE_NOT_OPEN_MESSAGE);
        assert_eq!(inspector.summary, inspector.brush_details);
        assert_eq!(inspector.summary, inspector.tileset_details);
        assert!(inspector.current_brushes.is_empty());
        assert!(inspector.tilesets.is_empty());
        cleanup(&path);
    }
}
