//! `iomap.h`/`iomap.cpp`: the map IO base contract shared by the
//! OTBM, OTGZ and legacy OTMM loaders.
//!
//! The original is an abstract class: a `MapVersion`, a warnings list
//! (`warning()` appends), a single error string (`error()` overwrites,
//! so only the last error survives), a yes/no `queryUser` popup, and
//! pure-virtual `loadMap`/`saveMap`. `VirtualIOMap` is the null
//! implementation that only carries a version (used for the live
//! session's map version) and always fails load/save.
//!
//! Quirks preserved:
//!
//! * `MapVersion`'s own default is `MAP_OTBM_5`, but the `IOMap`
//!   constructor overrides it to `MAP_OTBM_1` ("earliest version
//!   possible"); a loader constructed with an explicit version keeps
//!   that instead (`IOMapOTBM(MapVersion)`).
//! * `ImportType` discriminants follow declaration order:
//!   `IMPORT_DONT=0`, `IMPORT_MERGE=1`, `IMPORT_SMART_MERGE=2`,
//!   `IMPORT_INSERT=3`.
//! * Extension dispatch: `.otmm` and `.otgz` (case-insensitive) pick
//!   their loaders, everything else falls through to the OTBM loader,
//!   exactly as `Map::open` always constructs an `IOMapOTBM` (the
//!   OTGZ archive handling lives inside that path upstream).
//!
//! Divergences: `queryUser` is a caller-supplied callback instead of
//! a wx popup (the OTMM items.otb mismatch prompt is modelled
//! headlessly by `OtmmLoadOptions::allow_newer_items`, the OTBM
//! unsupported-version prompt by
//! `LoadOptions::allow_unsupported_version`, both answered by the
//! GUI's Yes/No dialog), and load/save return the
//! map/bytes instead of mutating through a reference plus `bool`;
//! the warnings/error/version state mirrors the original accessors
//! (`getWarnings`/`getError`/`version`).

use std::path::Path;

use rme_core::otmm::{OtmmItemClassification, OtmmLoadOptions};
use rme_core::Map;

/// `MapVersionID` from `client_assets.h` (included by `iomap.h`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[repr(i32)]
pub enum MapVersionId {
    Unknown = -1,
    Otbm1 = 0,
    Otbm2 = 1,
    Otbm3 = 2,
    Otbm4 = 3,
    Otbm5 = 4,
    Otbm6 = 5,
}

impl MapVersionId {
    /// `MAP_OTBM_LAST_VERSION`.
    pub const LAST: Self = Self::Otbm6;

    pub fn raw(self) -> i32 {
        self as i32
    }

    /// The original casts the file's u32 straight to the enum, so an
    /// out-of-range value stays representable there; here it maps to
    /// [`MapVersionId::Unknown`].
    pub fn from_raw(raw: i32) -> Self {
        match raw {
            0 => Self::Otbm1,
            1 => Self::Otbm2,
            2 => Self::Otbm3,
            3 => Self::Otbm4,
            4 => Self::Otbm5,
            5 => Self::Otbm6,
            _ => Self::Unknown,
        }
    }
}

/// `MapVersion`: the composed OTBM version. Its own default is
/// `MAP_OTBM_5`; [`IoMap::new`] overrides it to `MAP_OTBM_1`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MapVersion {
    pub otbm: MapVersionId,
}

impl Default for MapVersion {
    fn default() -> Self {
        Self {
            otbm: MapVersionId::Otbm5,
        }
    }
}

impl MapVersion {
    pub fn new(otbm: MapVersionId) -> Self {
        Self { otbm }
    }
}

/// `ImportType` from `iomap.h`, in declaration order.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[repr(i32)]
pub enum ImportType {
    #[default]
    Dont = 0,
    Merge = 1,
    SmartMerge = 2,
    Insert = 3,
}

impl ImportType {
    pub fn raw(self) -> i32 {
        self as i32
    }
}

/// Which loader a path dispatches to, by extension.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MapFormat {
    Otbm,
    Otgz,
    Otmm,
}

impl MapFormat {
    pub fn from_path(path: &Path) -> Self {
        if rme_core::otmm::is_otmm_path(path) {
            Self::Otmm
        } else if crate::is_otgz_path(path) {
            Self::Otgz
        } else {
            Self::Otbm
        }
    }
}

/// The `IOMap` base state plus the extension-dispatched load/save.
#[derive(Debug, Clone, Default)]
pub struct IoMap {
    pub version: MapVersion,
    warnings: Vec<String>,
    error: String,
    /// Item-database classification for the legacy OTMM loader/
    /// writer, which consulted `g_items` in the original.
    otmm_classification: Option<OtmmItemClassification>,
    /// Item-database classification for OTBM/OTGZ load/save.
    /// `None` keeps the preservational load/save; `Some` mirrors
    /// the original's classified load and canonical save.
    otbm_classification: Option<rme_core::OtbmItemClassification>,
    /// `Config::SAVE_WITH_OTB_MAGIC_NUMBER` for canonical OTBM
    /// saves (default off).
    save_with_otb_magic_number: bool,
    /// The GUI's answer to the unsupported-OTBM-version prompt;
    /// `None` (headless) loads with the warning.
    allow_unsupported_version: Option<bool>,
}

impl IoMap {
    /// `IOMap()`: version forced to `MAP_OTBM_1`, overriding the
    /// `MapVersion` default of `MAP_OTBM_5`.
    pub fn new() -> Self {
        Self {
            version: MapVersion::new(MapVersionId::Otbm1),
            warnings: Vec::new(),
            error: String::new(),
            otmm_classification: None,
            otbm_classification: None,
            save_with_otb_magic_number: false,
            allow_unsupported_version: None,
        }
    }

    /// A loader constructed with an explicit version
    /// (`IOMapOTBM(MapVersion)`, `VirtualIOMap(MapVersion)`).
    pub fn with_version(version: MapVersion) -> Self {
        Self {
            version,
            warnings: Vec::new(),
            error: String::new(),
            otmm_classification: None,
            otbm_classification: None,
            save_with_otb_magic_number: false,
            allow_unsupported_version: None,
        }
    }

    /// `IOMap::warning`: appends to the warnings list.
    pub fn warning(&mut self, message: impl Into<String>) {
        self.warnings.push(message.into());
    }

    /// `IOMap::error`: overwrites the error string; only the last
    /// error is kept.
    pub fn set_error(&mut self, message: impl Into<String>) {
        self.error = message.into();
    }

    /// `getWarnings`.
    pub fn warnings(&self) -> &[String] {
        &self.warnings
    }

    /// `getError`.
    pub fn error(&self) -> &str {
        &self.error
    }

    /// `queryUser`: a yes/no prompt. Headless, the caller supplies
    /// the answer (the GUI shows its popup).
    pub fn query_user(&self, ask: &dyn Fn(&str, &str) -> bool, title: &str, text: &str) -> bool {
        ask(title, text)
    }

    /// Give the OTMM loader/writer the loaded item database's
    /// classification (`g_items` in the original); `None` (the
    /// default, no database) preserves OTMM data verbatim.
    pub fn set_otmm_classification(&mut self, classification: Option<OtmmItemClassification>) {
        self.otmm_classification = classification;
    }

    /// Give the OTBM/OTGZ loader/writer the loaded item
    /// database's classification (`g_items` in the original).
    pub fn set_otbm_classification(
        &mut self,
        classification: Option<rme_core::OtbmItemClassification>,
    ) {
        self.otbm_classification = classification;
    }

    pub fn set_save_with_otb_magic_number(&mut self, enabled: bool) {
        self.save_with_otb_magic_number = enabled;
    }

    /// Record the answer to the "Map error" Yes/No prompt shown
    /// for an OTBM version past `MAP_OTBM_LAST_VERSION` before
    /// [`IoMap::load_map`] (the GUI asks; headless callers leave
    /// it unset and load with the warning).
    pub fn set_allow_unsupported_version(&mut self, allow: Option<bool>) {
        self.allow_unsupported_version = allow;
    }

    /// `IOMapOTBM::getVersionInfo` probe for a path's bytes:
    /// OTGZ (exact lowercase extension, as the original checks)
    /// probes the archived map, everything else the file itself.
    pub fn version_info(path: &Path, bytes: &[u8]) -> Option<u32> {
        if path.extension().is_some_and(|ext| ext == "otgz") {
            crate::otgz_otbm_version(bytes).ok()
        } else {
            Map::otbm_version_info(bytes)
        }
    }

    /// `loadMap` dispatched by extension. OTGZ carries houses/spawns
    /// XML inside the archive and legacy OTMM inline; OTBM reads the
    /// external XML next to it when `load_external` is set (the
    /// editor's open/import; headless semantic checks skip it).
    /// On success `version` adopts the loaded map's OTBM version and
    /// `warnings` its load warnings, as `Map::open` copies them from
    /// the loader; on failure `error` holds the message.
    pub fn load_map(
        &mut self,
        path: &Path,
        bytes: &[u8],
        load_external: bool,
    ) -> Result<Map, String> {
        let result = match MapFormat::from_path(path) {
            MapFormat::Otmm => Map::load_otmm_bytes_with(
                bytes,
                &OtmmLoadOptions {
                    classification: self.otmm_classification.clone(),
                    ..OtmmLoadOptions::default()
                },
            )
            .map_err(|error| {
                // The client minimap shares the .otmm extension and
                // signature, but its fifth byte is a data offset
                // where a map has the root node start.
                if bytes.len() > 4 && &bytes[..4] == b"OTMM" && bytes[4] != rme_otbm::NODE_START {
                    format!("{error} (this is a client-minimap .otmm, not a map)")
                } else {
                    error.to_string()
                }
            }),
            MapFormat::Otgz => crate::load_otgz_with(
                bytes,
                self.otbm_classification.as_ref(),
                self.allow_unsupported_version,
            )
            .map_err(|error| error.to_string()),
            MapFormat::Otbm => Map::load_bytes_with(
                bytes,
                &rme_core::LoadOptions {
                    classification: self.otbm_classification.clone(),
                    allow_unsupported_version: self.allow_unsupported_version,
                    ..Default::default()
                },
            )
            .map(|mut map| {
                if load_external {
                    crate::external::load_external_files(&mut map, path);
                }
                map
            })
            .map_err(|error| error.to_string()),
        };
        match result {
            Ok(mut map) => {
                self.version = MapVersion::new(MapVersionId::from_raw(
                    i32::try_from(map.otbm_version).unwrap_or(-1),
                ));
                self.warnings = map.warnings.clone();
                // `Map::open` tail: unchanged, filename is the
                // full path, name is the file name with extension.
                map.clear_changes();
                map.filename = path.to_string_lossy().into_owned();
                map.name = path
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_default();
                Ok(map)
            }
            Err(message) => {
                self.set_error(message.clone());
                Err(message)
            }
        }
    }

    /// `saveMap` dispatched by extension, returning the file bytes.
    /// OTBM external XML is written separately by the caller
    /// (`external::save_external_files`), as in the original save
    /// protocol; OTGZ packs it into the archive and OTMM inlines it.
    pub fn save_map_bytes(&mut self, map: &Map, path: &Path) -> Result<Vec<u8>, String> {
        let result = match MapFormat::from_path(path) {
            MapFormat::Otmm => Ok(map.save_otmm_bytes_with(self.otmm_classification.as_ref())),
            MapFormat::Otgz => {
                crate::save_otgz_with_classification(map, None, self.otbm_classification.as_ref())
                    .map_err(|error| error.to_string())
            }
            MapFormat::Otbm => Ok(match &self.otbm_classification {
                Some(class) => map.save_bytes_with(&rme_core::SaveOptions {
                    classification: Some(class.clone()),
                    save_with_otb_magic_number: self.save_with_otb_magic_number,
                }),
                None => map.save_bytes(),
            }),
        };
        if let Err(message) = &result {
            self.set_error(message.clone());
        }
        result
    }
}

/// `VirtualIOMap`: carries a version only; load/save always fail.
#[derive(Debug, Clone)]
pub struct VirtualIoMap {
    pub io: IoMap,
}

impl VirtualIoMap {
    pub fn new(version: MapVersion) -> Self {
        Self {
            io: IoMap::with_version(version),
        }
    }

    pub fn version(&self) -> MapVersion {
        self.io.version
    }

    pub fn load_map(&mut self, _path: &Path, _bytes: &[u8]) -> bool {
        false
    }

    pub fn save_map(&mut self, _map: &Map, _path: &Path) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn version_and_import_type_contract() {
        // MapVersion defaults to OTBM 5, IOMap forces OTBM 1.
        assert_eq!(MapVersion::default().otbm, MapVersionId::Otbm5);
        assert_eq!(IoMap::new().version.otbm, MapVersionId::Otbm1);
        assert_eq!(
            IoMap::with_version(MapVersion::default()).version.otbm,
            MapVersionId::Otbm5
        );
        assert_eq!(MapVersionId::Unknown.raw(), -1);
        assert_eq!(MapVersionId::LAST, MapVersionId::Otbm6);
        assert_eq!(MapVersionId::from_raw(5), MapVersionId::Otbm6);
        assert_eq!(MapVersionId::from_raw(6), MapVersionId::Unknown);
        assert_eq!(MapVersionId::from_raw(-1), MapVersionId::Unknown);
        // ImportType declaration order.
        assert_eq!(ImportType::Dont.raw(), 0);
        assert_eq!(ImportType::Merge.raw(), 1);
        assert_eq!(ImportType::SmartMerge.raw(), 2);
        assert_eq!(ImportType::Insert.raw(), 3);
        assert_eq!(ImportType::default(), ImportType::Dont);
    }

    #[test]
    fn warnings_append_and_error_overwrites() {
        let mut io = IoMap::new();
        io.warning("first");
        io.warning("second");
        io.set_error("old");
        io.set_error("new");
        assert_eq!(io.warnings(), ["first", "second"]);
        assert_eq!(io.error(), "new");
        assert!(io.query_user(
            &|title, text| title == "Map error" && !text.is_empty(),
            "Map error",
            "?"
        ));
        assert!(!io.query_user(&|_, _| false, "Map error", "?"));
    }

    #[test]
    fn dispatch_by_extension_and_virtual_io() {
        assert_eq!(
            MapFormat::from_path(&PathBuf::from("a.OTMM")),
            MapFormat::Otmm
        );
        assert_eq!(
            MapFormat::from_path(&PathBuf::from("a.otgz")),
            MapFormat::Otgz
        );
        assert_eq!(
            MapFormat::from_path(&PathBuf::from("a.otbm")),
            MapFormat::Otbm
        );
        // Unknown extension falls through to the OTBM loader.
        assert_eq!(
            MapFormat::from_path(&PathBuf::from("a.bin")),
            MapFormat::Otbm
        );

        // Roundtrip a default map through the OTBM dispatch; version
        // and warnings are adopted from the loaded map.
        let map = Map::default();
        let mut io = IoMap::new();
        let bytes = io.save_map_bytes(&map, &PathBuf::from("a.otbm")).unwrap();
        let loaded = io
            .load_map(&PathBuf::from("a.otbm"), &bytes, false)
            .unwrap();
        assert_eq!(loaded.otbm_version, map.otbm_version);
        assert_eq!(
            io.version.otbm,
            MapVersionId::from_raw(map.otbm_version as i32)
        );
        assert_eq!(io.warnings(), loaded.warnings.as_slice());

        // A client-minimap .otmm gets the hint and lands in `error`.
        let mut minimap = b"OTMM".to_vec();
        minimap.push(0);
        let err = io
            .load_map(&PathBuf::from("a.otmm"), &minimap, false)
            .unwrap_err();
        assert!(err.contains("client-minimap"), "{err}");
        assert_eq!(io.error(), err);

        // Unsupported OTBM version: No fails with the original
        // error in `error`, Yes (and headless unset) loads warned.
        let future = Map {
            otbm_version: 6,
            ..Map::default()
        };
        let future_bytes = future.save_bytes();
        let mut io = IoMap::new();
        io.set_allow_unsupported_version(Some(false));
        let err = io
            .load_map(&PathBuf::from("a.otbm"), &future_bytes, false)
            .unwrap_err();
        assert_eq!(err, "Unsupported OTBM version, could not load map");
        assert_eq!(io.error(), err);
        io.set_allow_unsupported_version(Some(true));
        let loaded = io
            .load_map(&PathBuf::from("a.otbm"), &future_bytes, false)
            .unwrap();
        assert!(loaded
            .warnings
            .iter()
            .any(|w| w == "Unsupported or damaged map version"));
        // The archived OTBM in an OTGZ answers the same prompt.
        let archive = crate::save_otgz(&future).unwrap();
        io.set_allow_unsupported_version(Some(false));
        assert!(io
            .load_map(&PathBuf::from("a.otgz"), &archive, false)
            .is_err());
        io.set_allow_unsupported_version(None);
        assert!(io
            .load_map(&PathBuf::from("a.otgz"), &archive, false)
            .is_ok());

        // VirtualIOMap only carries its version.
        let mut virtual_io = VirtualIoMap::new(MapVersion::new(MapVersionId::Otbm4));
        assert_eq!(virtual_io.version().otbm, MapVersionId::Otbm4);
        assert!(!virtual_io.load_map(&PathBuf::from("a.otbm"), &bytes));
        assert!(!virtual_io.save_map(&map, &PathBuf::from("a.otbm")));
    }
}
