//! Application settings: the original `Settings` / `Config::Key`
//! (`settings.h`/`settings.cpp`) without wxWidgets.
//!
//! Every `Config::Key` keeps its original name, config section and
//! default (the `Settings::IO` table); keys the original never
//! persists (e.g. `SHOW_AS_MINIMAP`, `ERASER_KEEP_ZONES`) have no
//! section/default and read as 0/empty until set, exactly like the
//! C++ `DynamicValue` store. Typed access mirrors the original: a
//! getter of the wrong type returns 0/empty, a setter of the wrong
//! type is ignored unless the slot is still unset.
//!
//! Persistence is the wxFileConfig text format the original writes
//! to `rme.cfg` (`[Section]` + `KEY=value`), so a config written by
//! the C++ editor loads here and vice versa. Entries this build does
//! not know are preserved verbatim across a load/save roundtrip.
//! wxFileConfig semantics are mirrored where they are observable:
//! section/key names are case-insensitive (`wxCONFIG_CASE_SENSITIVE`
//! is 0), quoted values keep their leading spaces, a comment may
//! follow a `[Section]` line, `!KEY=value` entries are immutable
//! (writes keep the loaded raw value), duplicate entries are
//! last-one-wins, and string values get environment-variable
//! expansion on read (wxConfigBase does it by default). Entries are
//! written in the original `Settings::IO` order. Recent files
//! follow `wxFileHistory` (the menubar's history): `file1`..=`file9`
//! in the root section, most recent first.
//!
//! The Windows branch of `Settings::load` is modelled headlessly:
//! a local `rme.cfg` wins (in-directory installation), otherwise
//! the original constructs `wxConfig("Canary Map Editor",
//! "OpenTibiaBR", "", "", wxCONFIG_USE_GLOBAL_FILE)`, i.e. the
//! read-only `HKLM\Software\OpenTibiaBR\Canary Map Editor` registry
//! hive (see [`Settings::backend_for`], [`Settings::registry_entries`]
//! and [`Settings::from_registry_entries`]). The actual registry
//! I/O is not executed here (no Windows target in the sandbox and
//! `unsafe` is forbidden workspace-wide); on non-Windows the file
//! locations are used (see [`Settings::config_path`]).

use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(usize)]
pub enum ConfigKey {
    None,
    VersionId,
    UseCustomDataDirectory,
    DataDirectory,
    UseSqliteMaterials,
    MergeMove,
    TextureManagement,
    TextureCleanPulse,
    TextureCleanThreshold,
    TextureLongevity,
    HardRefreshRate,
    SoftwareCleanThreshold,
    SoftwareCleanSize,
    TransparentFloors,
    TransparentItems,
    ShowIngameBox,
    ShowLights,
    ShowLightStrength,
    ShowGrid,
    ShowExtra,
    ShowAllFloors,
    ShowMonsters,
    ShowSpawnsMonster,
    ShowNpcs,
    ShowSpawnsNpc,
    ShowHouses,
    ShowShade,
    ShowSpecialTiles,
    HighlightItems,
    ShowItems,
    ShowBlocking,
    ShowTooltips,
    ShowPerformanceStats,
    ShowPreview,
    ShowWallHooks,
    ShowPickupables,
    ShowMoveables,
    ShowAvoidables,
    ShowAsMinimap,
    ShowOnlyTileflags,
    ShowOnlyModifiedTiles,
    HideItemsWhenZoomed,
    GroupActions,
    ScrollSpeed,
    ZoomSpeed,
    UndoSize,
    UndoMemSize,
    MergePaste,
    SelectionType,
    CompensatedSelect,
    BorderIsGround,
    BorderizePaste,
    BorderizeDrag,
    BorderizeDragThreshold,
    BorderizePasteThreshold,
    IconBackground,
    AlwaysMakeBackup,
    UseAutomagic,
    HouseBrushRemoveItems,
    AutoAssignDoorId,
    EraserLeaveUnique,
    EraserKeepZones,
    EraserKeepMapFlags,
    DoodadBrushEraseLike,
    WarnForDuplicateId,
    UseUpdater,
    UseOtbm4ForAllMaps,
    UseOtgz,
    SaveWithOtbMagicNumber,
    ReplaceSize,
    DeleteBackupDays,
    UseOldItemPropertiesWindow,
    UseLargeContainerIcons,
    UseLargeChooseItemIcons,
    UseLargeTerrainToolbar,
    UseLargeDoodadSizebar,
    UseLargeItemSizebar,
    UseLargeHouseSizebar,
    UseLargeRawSizebar,
    UseGuiSelectionShadow,
    PaletteTerrainStyle,
    PaletteDoodadStyle,
    PaletteItemStyle,
    PaletteRawStyle,
    AssetsDataDirs,
    DefaultClientVersion,
    CursorRed,
    CursorGreen,
    CursorBlue,
    CursorAlpha,
    CursorAltRed,
    CursorAltGreen,
    CursorAltBlue,
    CursorAltAlpha,
    ScreenshotDirectory,
    ScreenshotFormat,
    MaxSpawnMonsterRadius,
    CurrentSpawnMonsterRadius,
    AutoCreateSpawnMonster,
    DefaultSpawnMonsterTime,
    SpawnMonsterDensity,
    MonsterDefaultWeight,
    MaxSpawnNpcRadius,
    CurrentSpawnNpcRadius,
    AutoCreateSpawnNpc,
    DefaultSpawnNpcTime,
    SwitchMousebuttons,
    DoubleclickProperties,
    ListboxEatsAllEvents,
    RawLikeSimone,
    WorkerThreads,
    CopyPositionFormat,
    CopyAreaFormat,
    GotoWebsiteOnBoot,
    IndirectoryInstallation,
    AutocheckForUpdates,
    OnlyOneInstance,
    ShowTilesetEditor,
    PaletteLayout,
    MinimapVisible,
    MinimapLayout,
    MinimapUpdateDelay,
    MinimapViewBox,
    MinimapExportDir,
    TilesetExportDir,
    ActionsHistoryVisible,
    ActionsHistoryLayout,
    WindowHeight,
    WindowWidth,
    WindowMaximized,
    WelcomeDialog,
    NumericalHotkeys,
    RecentFiles,
    RecentEditedMapPath,
    RecentEditedMapPosition,
    FindTileType,
    FindItemMode,
    JumpToItemMode,
    ShowToolbarStandard,
    ShowToolbarBrushes,
    ShowToolbarPosition,
    ShowToolbarSizes,
    ShowToolbarIndicators,
    ToolbarStandardLayout,
    ToolbarBrushesLayout,
    ToolbarPositionLayout,
    ToolbarSizesLayout,
    ToolbarIndicatorsLayout,
    MonstersLuaDirectory,
    NpcsLuaDirectory,
    Last,
}

impl ConfigKey {
    pub const ALL: &'static [ConfigKey] = &[
        ConfigKey::None,
        ConfigKey::VersionId,
        ConfigKey::UseCustomDataDirectory,
        ConfigKey::DataDirectory,
        ConfigKey::UseSqliteMaterials,
        ConfigKey::MergeMove,
        ConfigKey::TextureManagement,
        ConfigKey::TextureCleanPulse,
        ConfigKey::TextureCleanThreshold,
        ConfigKey::TextureLongevity,
        ConfigKey::HardRefreshRate,
        ConfigKey::SoftwareCleanThreshold,
        ConfigKey::SoftwareCleanSize,
        ConfigKey::TransparentFloors,
        ConfigKey::TransparentItems,
        ConfigKey::ShowIngameBox,
        ConfigKey::ShowLights,
        ConfigKey::ShowLightStrength,
        ConfigKey::ShowGrid,
        ConfigKey::ShowExtra,
        ConfigKey::ShowAllFloors,
        ConfigKey::ShowMonsters,
        ConfigKey::ShowSpawnsMonster,
        ConfigKey::ShowNpcs,
        ConfigKey::ShowSpawnsNpc,
        ConfigKey::ShowHouses,
        ConfigKey::ShowShade,
        ConfigKey::ShowSpecialTiles,
        ConfigKey::HighlightItems,
        ConfigKey::ShowItems,
        ConfigKey::ShowBlocking,
        ConfigKey::ShowTooltips,
        ConfigKey::ShowPerformanceStats,
        ConfigKey::ShowPreview,
        ConfigKey::ShowWallHooks,
        ConfigKey::ShowPickupables,
        ConfigKey::ShowMoveables,
        ConfigKey::ShowAvoidables,
        ConfigKey::ShowAsMinimap,
        ConfigKey::ShowOnlyTileflags,
        ConfigKey::ShowOnlyModifiedTiles,
        ConfigKey::HideItemsWhenZoomed,
        ConfigKey::GroupActions,
        ConfigKey::ScrollSpeed,
        ConfigKey::ZoomSpeed,
        ConfigKey::UndoSize,
        ConfigKey::UndoMemSize,
        ConfigKey::MergePaste,
        ConfigKey::SelectionType,
        ConfigKey::CompensatedSelect,
        ConfigKey::BorderIsGround,
        ConfigKey::BorderizePaste,
        ConfigKey::BorderizeDrag,
        ConfigKey::BorderizeDragThreshold,
        ConfigKey::BorderizePasteThreshold,
        ConfigKey::IconBackground,
        ConfigKey::AlwaysMakeBackup,
        ConfigKey::UseAutomagic,
        ConfigKey::HouseBrushRemoveItems,
        ConfigKey::AutoAssignDoorId,
        ConfigKey::EraserLeaveUnique,
        ConfigKey::EraserKeepZones,
        ConfigKey::EraserKeepMapFlags,
        ConfigKey::DoodadBrushEraseLike,
        ConfigKey::WarnForDuplicateId,
        ConfigKey::UseUpdater,
        ConfigKey::UseOtbm4ForAllMaps,
        ConfigKey::UseOtgz,
        ConfigKey::SaveWithOtbMagicNumber,
        ConfigKey::ReplaceSize,
        ConfigKey::DeleteBackupDays,
        ConfigKey::UseOldItemPropertiesWindow,
        ConfigKey::UseLargeContainerIcons,
        ConfigKey::UseLargeChooseItemIcons,
        ConfigKey::UseLargeTerrainToolbar,
        ConfigKey::UseLargeDoodadSizebar,
        ConfigKey::UseLargeItemSizebar,
        ConfigKey::UseLargeHouseSizebar,
        ConfigKey::UseLargeRawSizebar,
        ConfigKey::UseGuiSelectionShadow,
        ConfigKey::PaletteTerrainStyle,
        ConfigKey::PaletteDoodadStyle,
        ConfigKey::PaletteItemStyle,
        ConfigKey::PaletteRawStyle,
        ConfigKey::AssetsDataDirs,
        ConfigKey::DefaultClientVersion,
        ConfigKey::CursorRed,
        ConfigKey::CursorGreen,
        ConfigKey::CursorBlue,
        ConfigKey::CursorAlpha,
        ConfigKey::CursorAltRed,
        ConfigKey::CursorAltGreen,
        ConfigKey::CursorAltBlue,
        ConfigKey::CursorAltAlpha,
        ConfigKey::ScreenshotDirectory,
        ConfigKey::ScreenshotFormat,
        ConfigKey::MaxSpawnMonsterRadius,
        ConfigKey::CurrentSpawnMonsterRadius,
        ConfigKey::AutoCreateSpawnMonster,
        ConfigKey::DefaultSpawnMonsterTime,
        ConfigKey::SpawnMonsterDensity,
        ConfigKey::MonsterDefaultWeight,
        ConfigKey::MaxSpawnNpcRadius,
        ConfigKey::CurrentSpawnNpcRadius,
        ConfigKey::AutoCreateSpawnNpc,
        ConfigKey::DefaultSpawnNpcTime,
        ConfigKey::SwitchMousebuttons,
        ConfigKey::DoubleclickProperties,
        ConfigKey::ListboxEatsAllEvents,
        ConfigKey::RawLikeSimone,
        ConfigKey::WorkerThreads,
        ConfigKey::CopyPositionFormat,
        ConfigKey::CopyAreaFormat,
        ConfigKey::GotoWebsiteOnBoot,
        ConfigKey::IndirectoryInstallation,
        ConfigKey::AutocheckForUpdates,
        ConfigKey::OnlyOneInstance,
        ConfigKey::ShowTilesetEditor,
        ConfigKey::PaletteLayout,
        ConfigKey::MinimapVisible,
        ConfigKey::MinimapLayout,
        ConfigKey::MinimapUpdateDelay,
        ConfigKey::MinimapViewBox,
        ConfigKey::MinimapExportDir,
        ConfigKey::TilesetExportDir,
        ConfigKey::ActionsHistoryVisible,
        ConfigKey::ActionsHistoryLayout,
        ConfigKey::WindowHeight,
        ConfigKey::WindowWidth,
        ConfigKey::WindowMaximized,
        ConfigKey::WelcomeDialog,
        ConfigKey::NumericalHotkeys,
        ConfigKey::RecentFiles,
        ConfigKey::RecentEditedMapPath,
        ConfigKey::RecentEditedMapPosition,
        ConfigKey::FindTileType,
        ConfigKey::FindItemMode,
        ConfigKey::JumpToItemMode,
        ConfigKey::ShowToolbarStandard,
        ConfigKey::ShowToolbarBrushes,
        ConfigKey::ShowToolbarPosition,
        ConfigKey::ShowToolbarSizes,
        ConfigKey::ShowToolbarIndicators,
        ConfigKey::ToolbarStandardLayout,
        ConfigKey::ToolbarBrushesLayout,
        ConfigKey::ToolbarPositionLayout,
        ConfigKey::ToolbarSizesLayout,
        ConfigKey::ToolbarIndicatorsLayout,
        ConfigKey::MonstersLuaDirectory,
        ConfigKey::NpcsLuaDirectory,
        ConfigKey::Last,
    ];
}

struct KeySpec {
    name: &'static str,
    section: Option<&'static str>,
    default: Option<DefaultValue>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum DefaultValue {
    Int(i32),
    Float(f32),
    Str(&'static str),
}

const SPECS: &[KeySpec] = &[
    KeySpec { name: "NONE", section: None, default: None }, // None
    KeySpec { name: "VERSION_ID", section: Some("Version"), default: Some(DefaultValue::Int(0)) }, // VersionId
    KeySpec { name: "USE_CUSTOM_DATA_DIRECTORY", section: Some("Version"), default: Some(DefaultValue::Int(0)) }, // UseCustomDataDirectory
    KeySpec { name: "DATA_DIRECTORY", section: Some("Version"), default: Some(DefaultValue::Str("")) }, // DataDirectory
    KeySpec { name: "USE_SQLITE_MATERIALS", section: Some("Version"), default: Some(DefaultValue::Int(1)) }, // UseSqliteMaterials
    KeySpec { name: "MERGE_MOVE", section: Some("Editor"), default: Some(DefaultValue::Int(0)) }, // MergeMove
    KeySpec { name: "TEXTURE_MANAGEMENT", section: Some("Graphics"), default: Some(DefaultValue::Int(1)) }, // TextureManagement
    KeySpec { name: "TEXTURE_CLEAN_PULSE", section: Some("Graphics"), default: Some(DefaultValue::Int(15)) }, // TextureCleanPulse
    KeySpec { name: "TEXTURE_CLEAN_THRESHOLD", section: Some("Graphics"), default: Some(DefaultValue::Int(2500)) }, // TextureCleanThreshold
    KeySpec { name: "TEXTURE_LONGEVITY", section: Some("Graphics"), default: Some(DefaultValue::Int(20)) }, // TextureLongevity
    KeySpec { name: "HARD_REFRESH_RATE", section: Some("Graphics"), default: Some(DefaultValue::Int(200)) }, // HardRefreshRate
    KeySpec { name: "SOFTWARE_CLEAN_THRESHOLD", section: Some("Graphics"), default: Some(DefaultValue::Int(1800)) }, // SoftwareCleanThreshold
    KeySpec { name: "SOFTWARE_CLEAN_SIZE", section: Some("Graphics"), default: Some(DefaultValue::Int(500)) }, // SoftwareCleanSize
    KeySpec { name: "TRANSPARENT_FLOORS", section: Some("View"), default: Some(DefaultValue::Int(0)) }, // TransparentFloors
    KeySpec { name: "TRANSPARENT_ITEMS", section: Some("View"), default: Some(DefaultValue::Int(0)) }, // TransparentItems
    KeySpec { name: "SHOW_INGAME_BOX", section: Some("View"), default: Some(DefaultValue::Int(0)) }, // ShowIngameBox
    KeySpec { name: "SHOW_LIGHTS", section: Some("View"), default: Some(DefaultValue::Int(1)) }, // ShowLights
    KeySpec { name: "SHOW_LIGHT_STRENGTH", section: Some("View"), default: Some(DefaultValue::Int(1)) }, // ShowLightStrength
    KeySpec { name: "SHOW_GRID", section: Some("View"), default: Some(DefaultValue::Int(0)) }, // ShowGrid
    KeySpec { name: "SHOW_EXTRA", section: Some("View"), default: Some(DefaultValue::Int(1)) }, // ShowExtra
    KeySpec { name: "SHOW_ALL_FLOORS", section: Some("View"), default: Some(DefaultValue::Int(1)) }, // ShowAllFloors
    KeySpec { name: "SHOW_MONSTERS", section: Some("View"), default: Some(DefaultValue::Int(1)) }, // ShowMonsters
    KeySpec { name: "SHOW_SPAWNS_MONSTER", section: Some("View"), default: Some(DefaultValue::Int(1)) }, // ShowSpawnsMonster
    KeySpec { name: "SHOW_NPCS", section: Some("View"), default: Some(DefaultValue::Int(1)) }, // ShowNpcs
    KeySpec { name: "SHOW_SPAWNS_NPC", section: Some("View"), default: Some(DefaultValue::Int(1)) }, // ShowSpawnsNpc
    KeySpec { name: "SHOW_HOUSES", section: Some("View"), default: Some(DefaultValue::Int(1)) }, // ShowHouses
    KeySpec { name: "SHOW_SHADE", section: Some("View"), default: Some(DefaultValue::Int(1)) }, // ShowShade
    KeySpec { name: "SHOW_SPECIAL_TILES", section: Some("View"), default: Some(DefaultValue::Int(1)) }, // ShowSpecialTiles
    KeySpec { name: "HIGHLIGHT_ITEMS", section: Some("View"), default: Some(DefaultValue::Int(0)) }, // HighlightItems
    KeySpec { name: "SHOW_ITEMS", section: Some("View"), default: Some(DefaultValue::Int(1)) }, // ShowItems
    KeySpec { name: "SHOW_BLOCKING", section: Some("View"), default: Some(DefaultValue::Int(0)) }, // ShowBlocking
    KeySpec { name: "SHOW_TOOLTIPS", section: Some("View"), default: Some(DefaultValue::Int(1)) }, // ShowTooltips
    KeySpec { name: "SHOW_PERFORMANCE_STATS", section: Some("View"), default: Some(DefaultValue::Int(0)) }, // ShowPerformanceStats
    KeySpec { name: "SHOW_PREVIEW", section: Some("View"), default: Some(DefaultValue::Int(0)) }, // ShowPreview
    KeySpec { name: "SHOW_WALL_HOOKS", section: Some("View"), default: Some(DefaultValue::Int(0)) }, // ShowWallHooks
    KeySpec { name: "SHOW_PICKUPABLES", section: Some("View"), default: Some(DefaultValue::Int(0)) }, // ShowPickupables
    KeySpec { name: "SHOW_MOVEABLES", section: Some("View"), default: Some(DefaultValue::Int(0)) }, // ShowMoveables
    KeySpec { name: "SHOW_AVOIDABLES", section: None, default: None }, // ShowAvoidables
    KeySpec { name: "SHOW_AS_MINIMAP", section: None, default: None }, // ShowAsMinimap
    KeySpec { name: "SHOW_ONLY_TILEFLAGS", section: Some("View"), default: Some(DefaultValue::Int(0)) }, // ShowOnlyTileflags
    KeySpec { name: "SHOW_ONLY_MODIFIED_TILES", section: Some("View"), default: Some(DefaultValue::Int(0)) }, // ShowOnlyModifiedTiles
    KeySpec { name: "HIDE_ITEMS_WHEN_ZOOMED", section: Some("Graphics"), default: Some(DefaultValue::Int(1)) }, // HideItemsWhenZoomed
    KeySpec { name: "GROUP_ACTIONS", section: Some("Editor"), default: Some(DefaultValue::Int(1)) }, // GroupActions
    KeySpec { name: "SCROLL_SPEED", section: Some("Editor"), default: Some(DefaultValue::Float(3.5)) }, // ScrollSpeed
    KeySpec { name: "ZOOM_SPEED", section: Some("Editor"), default: Some(DefaultValue::Float(1.4)) }, // ZoomSpeed
    KeySpec { name: "UNDO_SIZE", section: Some("Editor"), default: Some(DefaultValue::Int(400)) }, // UndoSize
    KeySpec { name: "UNDO_MEM_SIZE", section: Some("Editor"), default: Some(DefaultValue::Int(40)) }, // UndoMemSize
    KeySpec { name: "MERGE_PASTE", section: Some("Editor"), default: Some(DefaultValue::Int(0)) }, // MergePaste
    KeySpec { name: "SELECTION_TYPE", section: Some("Editor"), default: Some(DefaultValue::Int(0)) }, // SelectionType
    KeySpec { name: "COMPENSATED_SELECT", section: Some("Editor"), default: Some(DefaultValue::Int(1)) }, // CompensatedSelect
    KeySpec { name: "BORDER_IS_GROUND", section: Some("Editor"), default: Some(DefaultValue::Int(1)) }, // BorderIsGround
    KeySpec { name: "BORDERIZE_PASTE", section: Some("Editor"), default: Some(DefaultValue::Int(1)) }, // BorderizePaste
    KeySpec { name: "BORDERIZE_DRAG", section: Some("Editor"), default: Some(DefaultValue::Int(1)) }, // BorderizeDrag
    KeySpec { name: "BORDERIZE_DRAG_THRESHOLD", section: Some("Editor"), default: Some(DefaultValue::Int(6000)) }, // BorderizeDragThreshold
    KeySpec { name: "BORDERIZE_PASTE_THRESHOLD", section: Some("Editor"), default: Some(DefaultValue::Int(10000)) }, // BorderizePasteThreshold
    KeySpec { name: "ICON_BACKGROUND", section: Some("Graphics"), default: Some(DefaultValue::Int(0)) }, // IconBackground
    KeySpec { name: "ALWAYS_MAKE_BACKUP", section: Some("Editor"), default: Some(DefaultValue::Int(0)) }, // AlwaysMakeBackup
    KeySpec { name: "USE_AUTOMAGIC", section: Some("Editor"), default: Some(DefaultValue::Int(1)) }, // UseAutomagic
    KeySpec { name: "HOUSE_BRUSH_REMOVE_ITEMS", section: Some("Editor"), default: Some(DefaultValue::Int(0)) }, // HouseBrushRemoveItems
    KeySpec { name: "AUTO_ASSIGN_DOORID", section: Some("Editor"), default: Some(DefaultValue::Int(1)) }, // AutoAssignDoorId
    KeySpec { name: "ERASER_LEAVE_UNIQUE", section: Some("Editor"), default: Some(DefaultValue::Int(1)) }, // EraserLeaveUnique
    KeySpec { name: "ERASER_KEEP_ZONES", section: None, default: None }, // EraserKeepZones
    KeySpec { name: "ERASER_KEEP_MAP_FLAGS", section: None, default: None }, // EraserKeepMapFlags
    KeySpec { name: "DOODAD_BRUSH_ERASE_LIKE", section: Some("Editor"), default: Some(DefaultValue::Int(0)) }, // DoodadBrushEraseLike
    KeySpec { name: "WARN_FOR_DUPLICATE_ID", section: Some("Editor"), default: Some(DefaultValue::Int(1)) }, // WarnForDuplicateId
    KeySpec { name: "USE_UPDATER", section: Some(""), default: Some(DefaultValue::Int(1)) }, // UseUpdater
    KeySpec { name: "USE_OTBM_4_FOR_ALL_MAPS", section: Some("Editor"), default: Some(DefaultValue::Int(0)) }, // UseOtbm4ForAllMaps
    KeySpec { name: "USE_OTGZ", section: Some("Editor"), default: Some(DefaultValue::Int(1)) }, // UseOtgz
    KeySpec { name: "SAVE_WITH_OTB_MAGIC_NUMBER", section: Some("Editor"), default: Some(DefaultValue::Int(0)) }, // SaveWithOtbMagicNumber
    KeySpec { name: "REPLACE_SIZE", section: Some("Editor"), default: Some(DefaultValue::Int(500)) }, // ReplaceSize
    KeySpec { name: "DELETE_BACKUP_DAYS", section: Some("Editor"), default: Some(DefaultValue::Int(0)) }, // DeleteBackupDays
    KeySpec { name: "USE_OLD_ITEM_PROPERTIES_WINDOW", section: Some("Window"), default: Some(DefaultValue::Int(1)) }, // UseOldItemPropertiesWindow
    KeySpec { name: "USE_LARGE_CONTAINER_ICONS", section: Some("UI"), default: Some(DefaultValue::Int(1)) }, // UseLargeContainerIcons
    KeySpec { name: "USE_LARGE_CHOOSE_ITEM_ICONS", section: Some("UI"), default: Some(DefaultValue::Int(1)) }, // UseLargeChooseItemIcons
    KeySpec { name: "USE_LARGE_TERRAIN_TOOLBAR", section: Some("UI"), default: Some(DefaultValue::Int(1)) }, // UseLargeTerrainToolbar
    KeySpec { name: "USE_LARGE_DOODAD_SIZEBAR", section: Some("UI"), default: Some(DefaultValue::Int(1)) }, // UseLargeDoodadSizebar
    KeySpec { name: "USE_LARGE_ITEM_SIZEBAR", section: Some("UI"), default: Some(DefaultValue::Int(1)) }, // UseLargeItemSizebar
    KeySpec { name: "USE_LARGE_HOUSE_SIZEBAR", section: Some("UI"), default: Some(DefaultValue::Int(1)) }, // UseLargeHouseSizebar
    KeySpec { name: "USE_LARGE_RAW_SIZEBAR", section: Some("UI"), default: Some(DefaultValue::Int(1)) }, // UseLargeRawSizebar
    KeySpec { name: "USE_GUI_SELECTION_SHADOW", section: Some("UI"), default: Some(DefaultValue::Int(0)) }, // UseGuiSelectionShadow
    KeySpec { name: "PALETTE_TERRAIN_STYLE", section: Some("UI"), default: Some(DefaultValue::Str("large icons")) }, // PaletteTerrainStyle
    KeySpec { name: "PALETTE_DOODAD_STYLE", section: Some("UI"), default: Some(DefaultValue::Str("large icons")) }, // PaletteDoodadStyle
    KeySpec { name: "PALETTE_ITEM_STYLE", section: Some("UI"), default: Some(DefaultValue::Str("listbox")) }, // PaletteItemStyle
    KeySpec { name: "PALETTE_RAW_STYLE", section: Some("UI"), default: Some(DefaultValue::Str("listbox")) }, // PaletteRawStyle
    KeySpec { name: "ASSETS_DATA_DIRS", section: Some("Version"), default: Some(DefaultValue::Str("")) }, // AssetsDataDirs
    KeySpec { name: "DEFAULT_CLIENT_VERSION", section: Some("Editor"), default: Some(DefaultValue::Int(0)) }, // DefaultClientVersion
    KeySpec { name: "CURSOR_RED", section: Some("Graphics"), default: Some(DefaultValue::Int(0)) }, // CursorRed
    KeySpec { name: "CURSOR_GREEN", section: Some("Graphics"), default: Some(DefaultValue::Int(166)) }, // CursorGreen
    KeySpec { name: "CURSOR_BLUE", section: Some("Graphics"), default: Some(DefaultValue::Int(0)) }, // CursorBlue
    KeySpec { name: "CURSOR_ALPHA", section: Some("Graphics"), default: Some(DefaultValue::Int(128)) }, // CursorAlpha
    KeySpec { name: "CURSOR_ALT_RED", section: Some("Graphics"), default: Some(DefaultValue::Int(0)) }, // CursorAltRed
    KeySpec { name: "CURSOR_ALT_GREEN", section: Some("Graphics"), default: Some(DefaultValue::Int(166)) }, // CursorAltGreen
    KeySpec { name: "CURSOR_ALT_BLUE", section: Some("Graphics"), default: Some(DefaultValue::Int(0)) }, // CursorAltBlue
    KeySpec { name: "CURSOR_ALT_ALPHA", section: Some("Graphics"), default: Some(DefaultValue::Int(128)) }, // CursorAltAlpha
    KeySpec { name: "SCREENSHOT_DIRECTORY", section: Some("Graphics"), default: Some(DefaultValue::Str("")) }, // ScreenshotDirectory
    KeySpec { name: "SCREENSHOT_FORMAT", section: Some("Graphics"), default: Some(DefaultValue::Str("png")) }, // ScreenshotFormat
    KeySpec { name: "MAX_SPAWN_MONSTER_RADIUS", section: Some("Editor"), default: Some(DefaultValue::Int(30)) }, // MaxSpawnMonsterRadius
    KeySpec { name: "CURRENT_SPAWN_MONSTER_RADIUS", section: Some("Editor"), default: Some(DefaultValue::Int(1)) }, // CurrentSpawnMonsterRadius
    KeySpec { name: "AUTO_CREATE_SPAWN_MONSTER", section: Some("Editor"), default: Some(DefaultValue::Int(1)) }, // AutoCreateSpawnMonster
    KeySpec { name: "DEFAULT_SPAWN_MONSTER_TIME", section: Some("Editor"), default: Some(DefaultValue::Int(60)) }, // DefaultSpawnMonsterTime
    KeySpec { name: "SPAWN_MONSTER_DENSITY", section: Some("Editor"), default: Some(DefaultValue::Int(10)) }, // SpawnMonsterDensity
    KeySpec { name: "MONSTER_DEFAULT_WEIGHT", section: Some("Editor"), default: Some(DefaultValue::Int(100)) }, // MonsterDefaultWeight
    KeySpec { name: "MAX_SPAWN_NPC_RADIUS", section: Some("Editor"), default: Some(DefaultValue::Int(30)) }, // MaxSpawnNpcRadius
    KeySpec { name: "CURRENT_SPAWN_NPC_RADIUS", section: Some("Editor"), default: Some(DefaultValue::Int(1)) }, // CurrentSpawnNpcRadius
    KeySpec { name: "AUTO_CREATE_SPAWN_NPC", section: Some("Editor"), default: Some(DefaultValue::Int(1)) }, // AutoCreateSpawnNpc
    KeySpec { name: "DEFAULT_SPAWN_NPC_TIME", section: Some("Editor"), default: Some(DefaultValue::Int(60)) }, // DefaultSpawnNpcTime
    KeySpec { name: "SWITCH_MOUSEBUTTONS", section: Some("Editor"), default: Some(DefaultValue::Int(0)) }, // SwitchMousebuttons
    KeySpec { name: "DOUBLECLICK_PROPERTIES", section: Some("Editor"), default: Some(DefaultValue::Int(1)) }, // DoubleclickProperties
    KeySpec { name: "LISTBOX_EATS_ALL_EVENTS", section: Some("Editor"), default: Some(DefaultValue::Int(1)) }, // ListboxEatsAllEvents
    KeySpec { name: "RAW_LIKE_SIMONE", section: Some("Editor"), default: Some(DefaultValue::Int(1)) }, // RawLikeSimone
    KeySpec { name: "WORKER_THREADS", section: Some("Editor"), default: Some(DefaultValue::Int(1)) }, // WorkerThreads
    KeySpec { name: "COPY_POSITION_FORMAT", section: Some("Editor"), default: Some(DefaultValue::Int(0)) }, // CopyPositionFormat
    KeySpec { name: "COPY_AREA_FORMAT", section: Some("Editor"), default: Some(DefaultValue::Int(0)) }, // CopyAreaFormat
    KeySpec { name: "GOTO_WEBSITE_ON_BOOT", section: Some(""), default: Some(DefaultValue::Int(0)) }, // GotoWebsiteOnBoot
    KeySpec { name: "INDIRECTORY_INSTALLATION", section: None, default: None }, // IndirectoryInstallation
    KeySpec { name: "AUTOCHECK_FOR_UPDATES", section: None, default: None }, // AutocheckForUpdates
    KeySpec { name: "ONLY_ONE_INSTANCE", section: Some("Editor"), default: Some(DefaultValue::Int(1)) }, // OnlyOneInstance
    KeySpec { name: "SHOW_TILESET_EDITOR", section: Some("Editor"), default: Some(DefaultValue::Int(0)) }, // ShowTilesetEditor
    KeySpec { name: "PALETTE_LAYOUT", section: Some("Window"), default: Some(DefaultValue::Str("name=02c30f6048629894000011bc00000002;caption=Palette;state=2099148;dir=4;layer=0;row=0;pos=0;prop=100000;bestw=245;besth=100;minw=-1;minh=-1;maxw=-1;maxh=-1;floatx=-1;floaty=-1;floatw=-1;floath=-1")) }, // PaletteLayout
    KeySpec { name: "MINIMAP_VISIBLE", section: Some("Window"), default: Some(DefaultValue::Int(0)) }, // MinimapVisible
    KeySpec { name: "MINIMAP_LAYOUT", section: Some("Window"), default: Some(DefaultValue::Str("name=066e2bc8486298990000259a00000003;caption=Minimap;state=2099151;dir=4;layer=0;row=0;pos=0;prop=100000;bestw=170;besth=130;minw=-1;minh=-1;maxw=-1;maxh=-1;floatx=-1;floaty=-1;floatw=221;floath=164")) }, // MinimapLayout
    KeySpec { name: "MINIMAP_UPDATE_DELAY", section: Some("Graphics"), default: Some(DefaultValue::Int(333)) }, // MinimapUpdateDelay
    KeySpec { name: "MINIMAP_VIEW_BOX", section: Some("Graphics"), default: Some(DefaultValue::Int(1)) }, // MinimapViewBox
    KeySpec { name: "MINIMAP_EXPORT_DIR", section: Some("Graphics"), default: Some(DefaultValue::Str("")) }, // MinimapExportDir
    KeySpec { name: "TILESET_EXPORT_DIR", section: Some("Graphics"), default: Some(DefaultValue::Str("")) }, // TilesetExportDir
    KeySpec { name: "ACTIONS_HISTORY_VISIBLE", section: Some("Window"), default: Some(DefaultValue::Int(0)) }, // ActionsHistoryVisible
    KeySpec { name: "ACTIONS_HISTORY_LAYOUT", section: Some("Window"), default: Some(DefaultValue::Str("name=945c6eb52a414f1B817e8befd4479412;caption=Actions;state=2099151;dir=2;layer=0;row=0;pos=0;prop=100000;bestw=170;besth=130;minw=-1;minh=-1;maxw=-1;maxh=-1;floatx=-1;floaty=-1;floatw=221;floath=164")) }, // ActionsHistoryLayout
    KeySpec { name: "WINDOW_HEIGHT", section: Some("Window"), default: Some(DefaultValue::Int(500)) }, // WindowHeight
    KeySpec { name: "WINDOW_WIDTH", section: Some("Window"), default: Some(DefaultValue::Int(700)) }, // WindowWidth
    KeySpec { name: "WINDOW_MAXIMIZED", section: Some("Window"), default: Some(DefaultValue::Int(0)) }, // WindowMaximized
    KeySpec { name: "WELCOME_DIALOG", section: Some("Window"), default: Some(DefaultValue::Int(1)) }, // WelcomeDialog
    KeySpec { name: "NUMERICAL_HOTKEYS", section: Some("Hotkeys"), default: Some(DefaultValue::Str("none:{}\nnone:{}\nnone:{}\nnone:{}\nnone:{}\nnone:{}\nnone:{}\nnone:{}\nnone:{}\nnone:{}\n")) }, // NumericalHotkeys
    KeySpec { name: "RECENT_FILES", section: Some("Editor"), default: Some(DefaultValue::Str("")) }, // RecentFiles
    KeySpec { name: "RECENT_EDITED_MAP_PATH", section: Some(""), default: Some(DefaultValue::Str("")) }, // RecentEditedMapPath
    KeySpec { name: "RECENT_EDITED_MAP_POSITION", section: Some(""), default: Some(DefaultValue::Str("")) }, // RecentEditedMapPosition
    KeySpec { name: "FIND_TILE_TYPE", section: Some(""), default: Some(DefaultValue::Int(0)) }, // FindTileType
    KeySpec { name: "FIND_ITEM_MODE", section: Some(""), default: Some(DefaultValue::Int(0)) }, // FindItemMode
    KeySpec { name: "JUMP_TO_ITEM_MODE", section: Some(""), default: Some(DefaultValue::Int(0)) }, // JumpToItemMode
    KeySpec { name: "SHOW_TOOLBAR_STANDARD", section: Some("Hotkeys"), default: Some(DefaultValue::Int(1)) }, // ShowToolbarStandard
    KeySpec { name: "SHOW_TOOLBAR_BRUSHES", section: Some("Hotkeys"), default: Some(DefaultValue::Int(0)) }, // ShowToolbarBrushes
    KeySpec { name: "SHOW_TOOLBAR_POSITION", section: Some("Hotkeys"), default: Some(DefaultValue::Int(0)) }, // ShowToolbarPosition
    KeySpec { name: "SHOW_TOOLBAR_SIZES", section: Some("Hotkeys"), default: Some(DefaultValue::Int(0)) }, // ShowToolbarSizes
    KeySpec { name: "SHOW_TOOLBAR_INDICATORS", section: Some("Hotkeys"), default: Some(DefaultValue::Int(0)) }, // ShowToolbarIndicators
    KeySpec { name: "TOOLBAR_STANDARD_LAYOUT", section: Some("Hotkeys"), default: Some(DefaultValue::Str("")) }, // ToolbarStandardLayout
    KeySpec { name: "TOOLBAR_BRUSHES_LAYOUT", section: Some("Hotkeys"), default: Some(DefaultValue::Str("")) }, // ToolbarBrushesLayout
    KeySpec { name: "TOOLBAR_POSITION_LAYOUT", section: Some("Hotkeys"), default: Some(DefaultValue::Str("")) }, // ToolbarPositionLayout
    KeySpec { name: "TOOLBAR_SIZES_LAYOUT", section: Some("Hotkeys"), default: Some(DefaultValue::Str("")) }, // ToolbarSizesLayout
    KeySpec { name: "TOOLBAR_INDICATORS_LAYOUT", section: Some("Hotkeys"), default: Some(DefaultValue::Str("")) }, // ToolbarIndicatorsLayout
    KeySpec { name: "MONSTERS_LUA_DIRECTORY", section: Some("Creatures"), default: Some(DefaultValue::Str("")) }, // MonstersLuaDirectory
    KeySpec { name: "NPCS_LUA_DIRECTORY", section: Some("Creatures"), default: Some(DefaultValue::Str("")) }, // NpcsLuaDirectory
    KeySpec { name: "LAST", section: None, default: None }, // Last
];

/// `wxFileHistory`'s default capacity (the menubar constructs it
/// with no explicit limit).
pub const MAX_RECENT_FILES: usize = 9;

/// Registry hive of the Windows no-local-file branch:
/// `wxConfig("Canary Map Editor", "OpenTibiaBR", "", "",
/// wxCONFIG_USE_GLOBAL_FILE)` — global means HKLM, read-only.
pub const WINDOWS_REGISTRY_ROOT: &str =
    r"HKEY_LOCAL_MACHINE\Software\OpenTibiaBR\Canary Map Editor";

/// Which config backend `Settings::load` selects.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfigBackend {
    /// `./rme.cfg` exists: in-directory installation.
    LocalFile,
    /// `<user config dir>/.rme/rme.cfg` (non-Windows fallback).
    UserFile,
    /// Read-only HKLM hive (Windows fallback).
    WindowsRegistry,
}

/// One wxRegConfig value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RegistryValue {
    Dword(u32),
    Sz(String),
}

/// One wxRegConfig entry under [`WINDOWS_REGISTRY_ROOT`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegistryEntry {
    pub subkey: String,
    pub name: String,
    pub value: RegistryValue,
}

/// Persisted keys in the order `Settings::IO` visits them (View,
/// Version, Editor, Graphics, UI, Window, Hotkeys, Creatures, root);
/// a fresh `rme.cfg` written by the original has this layout.
const IO_ORDER: &[&str] = &[
    "TRANSPARENT_FLOORS",
    "TRANSPARENT_ITEMS",
    "SHOW_ALL_FLOORS",
    "SHOW_INGAME_BOX",
    "SHOW_LIGHTS",
    "SHOW_LIGHT_STRENGTH",
    "SHOW_GRID",
    "SHOW_EXTRA",
    "SHOW_SHADE",
    "SHOW_SPECIAL_TILES",
    "SHOW_SPAWNS_MONSTER",
    "SHOW_ITEMS",
    "HIGHLIGHT_ITEMS",
    "SHOW_MONSTERS",
    "SHOW_NPCS",
    "SHOW_SPAWNS_NPC",
    "SHOW_HOUSES",
    "SHOW_BLOCKING",
    "SHOW_TOOLTIPS",
    "SHOW_PERFORMANCE_STATS",
    "SHOW_ONLY_TILEFLAGS",
    "SHOW_ONLY_MODIFIED_TILES",
    "SHOW_PREVIEW",
    "SHOW_WALL_HOOKS",
    "SHOW_PICKUPABLES",
    "SHOW_MOVEABLES",
    "VERSION_ID",
    "USE_CUSTOM_DATA_DIRECTORY",
    "DATA_DIRECTORY",
    "USE_SQLITE_MATERIALS",
    "ASSETS_DATA_DIRS",
    "RECENT_FILES",
    "WORKER_THREADS",
    "MERGE_MOVE",
    "MERGE_PASTE",
    "UNDO_SIZE",
    "UNDO_MEM_SIZE",
    "GROUP_ACTIONS",
    "SELECTION_TYPE",
    "COMPENSATED_SELECT",
    "SCROLL_SPEED",
    "ZOOM_SPEED",
    "SWITCH_MOUSEBUTTONS",
    "DOUBLECLICK_PROPERTIES",
    "LISTBOX_EATS_ALL_EVENTS",
    "BORDER_IS_GROUND",
    "BORDERIZE_PASTE",
    "BORDERIZE_DRAG",
    "BORDERIZE_DRAG_THRESHOLD",
    "BORDERIZE_PASTE_THRESHOLD",
    "ALWAYS_MAKE_BACKUP",
    "USE_AUTOMAGIC",
    "HOUSE_BRUSH_REMOVE_ITEMS",
    "AUTO_ASSIGN_DOORID",
    "ERASER_LEAVE_UNIQUE",
    "DOODAD_BRUSH_ERASE_LIKE",
    "WARN_FOR_DUPLICATE_ID",
    "AUTO_CREATE_SPAWN_MONSTER",
    "DEFAULT_SPAWN_MONSTER_TIME",
    "SPAWN_MONSTER_DENSITY",
    "MONSTER_DEFAULT_WEIGHT",
    "MAX_SPAWN_MONSTER_RADIUS",
    "CURRENT_SPAWN_MONSTER_RADIUS",
    "AUTO_CREATE_SPAWN_NPC",
    "DEFAULT_SPAWN_NPC_TIME",
    "MAX_SPAWN_NPC_RADIUS",
    "CURRENT_SPAWN_NPC_RADIUS",
    "DEFAULT_CLIENT_VERSION",
    "RAW_LIKE_SIMONE",
    "ONLY_ONE_INSTANCE",
    "SHOW_TILESET_EDITOR",
    "USE_OTBM_4_FOR_ALL_MAPS",
    "USE_OTGZ",
    "SAVE_WITH_OTB_MAGIC_NUMBER",
    "REPLACE_SIZE",
    "DELETE_BACKUP_DAYS",
    "COPY_POSITION_FORMAT",
    "COPY_AREA_FORMAT",
    "TEXTURE_MANAGEMENT",
    "TEXTURE_CLEAN_PULSE",
    "TEXTURE_LONGEVITY",
    "TEXTURE_CLEAN_THRESHOLD",
    "SOFTWARE_CLEAN_THRESHOLD",
    "SOFTWARE_CLEAN_SIZE",
    "ICON_BACKGROUND",
    "HARD_REFRESH_RATE",
    "HIDE_ITEMS_WHEN_ZOOMED",
    "SCREENSHOT_DIRECTORY",
    "SCREENSHOT_FORMAT",
    "MINIMAP_UPDATE_DELAY",
    "MINIMAP_VIEW_BOX",
    "MINIMAP_EXPORT_DIR",
    "TILESET_EXPORT_DIR",
    "CURSOR_RED",
    "CURSOR_GREEN",
    "CURSOR_BLUE",
    "CURSOR_ALPHA",
    "CURSOR_ALT_RED",
    "CURSOR_ALT_GREEN",
    "CURSOR_ALT_BLUE",
    "CURSOR_ALT_ALPHA",
    "USE_LARGE_CONTAINER_ICONS",
    "USE_LARGE_CHOOSE_ITEM_ICONS",
    "USE_LARGE_TERRAIN_TOOLBAR",
    "USE_LARGE_DOODAD_SIZEBAR",
    "USE_LARGE_ITEM_SIZEBAR",
    "USE_LARGE_HOUSE_SIZEBAR",
    "USE_LARGE_RAW_SIZEBAR",
    "USE_GUI_SELECTION_SHADOW",
    "PALETTE_TERRAIN_STYLE",
    "PALETTE_DOODAD_STYLE",
    "PALETTE_ITEM_STYLE",
    "PALETTE_RAW_STYLE",
    "PALETTE_LAYOUT",
    "MINIMAP_VISIBLE",
    "MINIMAP_LAYOUT",
    "ACTIONS_HISTORY_VISIBLE",
    "ACTIONS_HISTORY_LAYOUT",
    "WINDOW_HEIGHT",
    "WINDOW_WIDTH",
    "WINDOW_MAXIMIZED",
    "WELCOME_DIALOG",
    "USE_OLD_ITEM_PROPERTIES_WINDOW",
    "NUMERICAL_HOTKEYS",
    "SHOW_TOOLBAR_STANDARD",
    "SHOW_TOOLBAR_BRUSHES",
    "SHOW_TOOLBAR_POSITION",
    "SHOW_TOOLBAR_SIZES",
    "SHOW_TOOLBAR_INDICATORS",
    "TOOLBAR_STANDARD_LAYOUT",
    "TOOLBAR_BRUSHES_LAYOUT",
    "TOOLBAR_POSITION_LAYOUT",
    "TOOLBAR_SIZES_LAYOUT",
    "TOOLBAR_INDICATORS_LAYOUT",
    "MONSTERS_LUA_DIRECTORY",
    "NPCS_LUA_DIRECTORY",
    "GOTO_WEBSITE_ON_BOOT",
    "USE_UPDATER",
    "RECENT_EDITED_MAP_PATH",
    "RECENT_EDITED_MAP_POSITION",
    "FIND_ITEM_MODE",
    "FIND_TILE_TYPE",
    "JUMP_TO_ITEM_MODE",
];

/// Sections in `Settings::IO` order (root first when writing).
const IO_SECTIONS: &[&str] = &[
    "View",
    "Version",
    "Editor",
    "Graphics",
    "UI",
    "Window",
    "Hotkeys",
    "Creatures",
];

#[derive(Debug, Clone, PartialEq)]
enum Value {
    Int(i32),
    Float(f32),
    Str(String),
}

impl From<DefaultValue> for Value {
    fn from(default: DefaultValue) -> Self {
        match default {
            DefaultValue::Int(value) => Value::Int(value),
            DefaultValue::Float(value) => Value::Float(value),
            DefaultValue::Str(value) => Value::Str(value.to_owned()),
        }
    }
}

impl ConfigKey {
    /// The original enumerator / config entry name (`UNDO_SIZE`).
    pub fn name(self) -> &'static str {
        SPECS[self as usize].name
    }

    /// The wxConfig section the original persists this key under,
    /// `None` for keys it never writes.
    pub fn section(self) -> Option<&'static str> {
        SPECS[self as usize].section
    }

    /// Case-insensitive, like wxConfig entry names
    /// (`wxCONFIG_CASE_SENSITIVE` is 0).
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .copied()
            .find(|key| key.name().eq_ignore_ascii_case(name))
    }
}

/// The settings store (`g_settings` in the original; here an owned
/// value the app holds, so tests and headless runs stay isolated).
#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    values: Vec<Option<Value>>,
    /// Config entries this build does not know, `(section, key, raw
    /// value)` in file order, preserved across save.
    unknown: Vec<(String, String, String)>,
    /// Immutable (`!KEY=value`) known/recent entries loaded from the
    /// config, `(section, key, raw value)`; wxFileConfig refuses to
    /// overwrite them, so saving writes the raw value back even if
    /// the in-memory setting changed.
    immutable: Vec<(String, String, String)>,
    recent_files: Vec<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self::new()
    }
}

impl Settings {
    /// Defaults only (`Settings::setDefaults`).
    pub fn new() -> Self {
        Self {
            values: SPECS
                .iter()
                .map(|spec| spec.default.map(Value::from))
                .collect(),
            unknown: Vec::new(),
            immutable: Vec::new(),
            recent_files: Vec::new(),
        }
    }

    pub fn get_boolean(&self, key: ConfigKey) -> bool {
        self.get_integer(key) != 0
    }

    pub fn get_integer(&self, key: ConfigKey) -> i32 {
        match self.values.get(key as usize) {
            Some(Some(Value::Int(value))) => *value,
            _ => 0,
        }
    }

    pub fn get_float(&self, key: ConfigKey) -> f32 {
        match self.values.get(key as usize) {
            Some(Some(Value::Float(value))) => *value,
            _ => 0.0,
        }
    }

    pub fn get_string(&self, key: ConfigKey) -> &str {
        match self.values.get(key as usize) {
            Some(Some(Value::Str(value))) => value,
            _ => "",
        }
    }

    /// Wrong-type setters are ignored, as in the original; an unset
    /// slot adopts the setter's type.
    pub fn set_integer(&mut self, key: ConfigKey, new_value: i32) {
        if let Some(slot) = self.values.get_mut(key as usize) {
            match slot {
                Some(Value::Int(value)) => *value = new_value,
                None => *slot = Some(Value::Int(new_value)),
                _ => {}
            }
        }
    }

    pub fn set_float(&mut self, key: ConfigKey, new_value: f32) {
        if let Some(slot) = self.values.get_mut(key as usize) {
            match slot {
                Some(Value::Float(value)) => *value = new_value,
                None => *slot = Some(Value::Float(new_value)),
                _ => {}
            }
        }
    }

    pub fn set_string(&mut self, key: ConfigKey, new_value: impl Into<String>) {
        if let Some(slot) = self.values.get_mut(key as usize) {
            match slot {
                Some(Value::Str(value)) => *value = new_value.into(),
                None => *slot = Some(Value::Str(new_value.into())),
                _ => {}
            }
        }
    }

    pub fn set_boolean(&mut self, key: ConfigKey, new_value: bool) {
        self.set_integer(key, i32::from(new_value));
    }

    /// `Settings::setDefaults` (`IO(DEFAULT)`): reapplies the IO
    /// table's defaults through the typed setters, so slots the
    /// table never touches (e.g. `SHOW_AVOIDABLES`) keep their
    /// current value and a slot that adopted another type ignores
    /// its default, exactly like the original. Recent files and
    /// preserved unknown entries are untouched.
    pub fn set_defaults(&mut self) {
        for name in IO_ORDER {
            let Some(key) = ConfigKey::from_name(name) else {
                continue;
            };
            match SPECS[key as usize].default {
                Some(DefaultValue::Int(value)) => self.set_integer(key, value),
                Some(DefaultValue::Float(value)) => self.set_float(key, value),
                Some(DefaultValue::Str(value)) => self.set_string(key, value),
                None => {}
            }
        }
    }

    /// `DynamicValue::str()`: int via `i2s`, float via `f2s`
    /// (a default `std::stringstream`, i.e. `%g` with six
    /// significant digits), string verbatim, unset empty.
    pub fn value_string(&self, key: ConfigKey) -> String {
        match self.values.get(key as usize) {
            Some(Some(Value::Int(value))) => value.to_string(),
            Some(Some(Value::Float(value))) => format_g(f64::from(*value)),
            Some(Some(Value::Str(value))) => value.clone(),
            _ => String::new(),
        }
    }

    /// Recent map files, most recent first (`wxFileHistory`).
    pub fn recent_files(&self) -> &[String] {
        &self.recent_files
    }

    /// `wxFileHistory::AddFileToHistory`: moves an existing entry to
    /// the front, caps the list at [`MAX_RECENT_FILES`].
    pub fn add_recent_file(&mut self, path: impl Into<String>) {
        let path = path.into();
        if path.is_empty() {
            return;
        }
        self.recent_files.retain(|existing| existing != &path);
        self.recent_files.insert(0, path);
        self.recent_files.truncate(MAX_RECENT_FILES);
    }

    pub fn clear_recent_files(&mut self) {
        self.recent_files.clear();
    }

    /// Unknown entries preserved from the loaded config.
    pub fn unknown_entries(&self) -> &[(String, String, String)] {
        &self.unknown
    }

    /// Parses wxFileConfig text over the defaults (`Settings::load`,
    /// `IO(LOAD)`, `wxFileHistory::Load`). Malformed numbers keep
    /// their default, as `wxConfig::Read(key, default)` does, and
    /// unknown sections/keys are kept for the next save. Section
    /// and key names match case-insensitively, duplicates are
    /// last-one-wins, `!KEY` entries are immutable, quoted values
    /// keep leading spaces and string values expand `$VAR` /
    /// `${VAR}` environment references like wxConfigBase.
    pub fn from_config_str(text: &str) -> Self {
        Self::from_config_str_with_env(text, &|name| std::env::var(name).ok())
    }

    fn from_config_str_with_env(text: &str, env: &dyn Fn(&str) -> Option<String>) -> Self {
        let mut settings = Self::new();
        let mut section = String::new();
        let mut recent: Vec<(usize, String)> = Vec::new();
        for raw_line in text.lines() {
            let line = raw_line.trim();
            if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
                continue;
            }
            if let Some(rest) = line.strip_prefix('[') {
                // A comment may follow the closing bracket.
                if let Some(end) = rest.find(']') {
                    section = rest[..end].trim().trim_start_matches('/').trim().to_owned();
                    continue;
                }
            }
            let Some((key, raw_value)) = line.split_once('=') else {
                continue;
            };
            let key = key.trim();
            let (immutable, key) = match key.strip_prefix('!') {
                Some(rest) => (true, rest.trim()),
                None => (false, key),
            };
            let raw_value = raw_value.trim();
            let value = parse_config_value(raw_value);
            if section.is_empty() {
                if let Some(index) = recent_file_index(key) {
                    recent.retain(|(existing, _)| *existing != index);
                    if !value.is_empty() {
                        recent.push((index, expand_env_vars(&value, env)));
                    }
                    if immutable {
                        settings.record_immutable("", &format!("file{index}"), raw_value);
                    }
                    continue;
                }
            }
            match ConfigKey::from_name(key) {
                // A known key only counts in its own section; the
                // same name elsewhere is an unknown entry.
                Some(config_key)
                    if config_key
                        .section()
                        .is_some_and(|own| own.eq_ignore_ascii_case(&section)) =>
                {
                    match SPECS[config_key as usize].default {
                        Some(DefaultValue::Int(_)) => {
                            if let Ok(parsed) = value.trim().parse::<i32>() {
                                settings.set_integer(config_key, parsed);
                            }
                        }
                        Some(DefaultValue::Float(_)) => {
                            if let Ok(parsed) = value.trim().parse::<f32>() {
                                settings.set_float(config_key, parsed);
                            }
                        }
                        Some(DefaultValue::Str(_)) => {
                            settings.set_string(config_key, expand_env_vars(&value, env));
                        }
                        None => {}
                    }
                    if immutable {
                        settings.record_immutable(
                            config_key.section().unwrap_or_default(),
                            config_key.name(),
                            raw_value,
                        );
                    }
                }
                _ => {
                    // Duplicate unknown entries: last one wins, in
                    // the first occurrence's position, like the
                    // wxFileConfig entry list.
                    let stored_key = if immutable {
                        format!("!{key}")
                    } else {
                        key.to_owned()
                    };
                    if let Some(existing) = settings.unknown.iter_mut().find(|(s, k, _)| {
                        s.eq_ignore_ascii_case(&section)
                            && k.trim_start_matches('!').eq_ignore_ascii_case(key)
                    }) {
                        existing.1 = stored_key;
                        existing.2 = raw_value.to_owned();
                    } else {
                        settings
                            .unknown
                            .push((section.clone(), stored_key, raw_value.to_owned()));
                    }
                }
            }
        }
        recent.sort_by_key(|(index, _)| *index);
        for (_, path) in recent {
            if !settings.recent_files.contains(&path) {
                settings.recent_files.push(path);
            }
        }
        settings.recent_files.truncate(MAX_RECENT_FILES);
        settings
    }

    fn record_immutable(&mut self, section: &str, key: &str, raw_value: &str) {
        if let Some(existing) = self
            .immutable
            .iter_mut()
            .find(|(s, k, _)| s == section && k == key)
        {
            existing.2 = raw_value.to_owned();
        } else {
            self.immutable
                .push((section.to_owned(), key.to_owned(), raw_value.to_owned()));
        }
    }

    fn immutable_raw(&self, section: &str, key: &str) -> Option<&str> {
        self.immutable
            .iter()
            .find(|(s, k, _)| s == section && k == key)
            .map(|(_, _, raw)| raw.as_str())
    }

    /// Serializes as wxFileConfig text (`IO(SAVE)` +
    /// `wxFileHistory::Save`): root entries first, then sections in
    /// the original `IO` order with keys in `IO` order, unknown
    /// entries kept in their section, immutable entries written
    /// back with their loaded raw value.
    pub fn to_config_string(&self) -> String {
        let mut out = String::new();
        for (index, path) in self.recent_files.iter().enumerate() {
            let key = format!("file{}", index + 1);
            if let Some(raw) = self.immutable_raw("", &key) {
                out.push_str(&format!("!{key}={raw}\n"));
            } else {
                out.push_str(&format!("{key}={}\n", escape_value(path)));
            }
        }
        self.write_section(&mut out, "");
        let mut sections: Vec<&str> = IO_SECTIONS.to_vec();
        for (section, _, _) in &self.unknown {
            if !section.is_empty()
                && !sections
                    .iter()
                    .any(|known| known.eq_ignore_ascii_case(section))
            {
                sections.push(section);
            }
        }
        for section in sections {
            out.push_str(&format!("\n[{section}]\n"));
            self.write_section(&mut out, section);
        }
        out
    }

    fn write_section(&self, out: &mut String, section: &str) {
        for name in IO_ORDER {
            let Some(key) = ConfigKey::from_name(name) else {
                continue;
            };
            if key.section() != Some(section) {
                continue;
            }
            if let Some(raw) = self.immutable_raw(section, key.name()) {
                out.push_str(&format!("!{}={raw}\n", key.name()));
                continue;
            }
            let value = match self.values.get(key as usize) {
                Some(Some(Value::Int(value))) => value.to_string(),
                Some(Some(Value::Float(value))) => format_float(*value),
                Some(Some(Value::Str(value))) => escape_value(value),
                _ => continue,
            };
            out.push_str(&format!("{}={value}\n", key.name()));
        }
        for (entry_section, key, raw_value) in &self.unknown {
            if entry_section.eq_ignore_ascii_case(section) {
                out.push_str(&format!("{key}={raw_value}\n"));
            }
        }
    }

    /// Which config backend `Settings::load` picks: a local
    /// `rme.cfg` always wins (in-directory installation); without
    /// one Windows falls back to the read-only HKLM registry hive
    /// (`wxCONFIG_USE_GLOBAL_FILE` only) and other platforms to
    /// the user config file.
    pub fn backend_for(windows: bool, local_file_exists: bool) -> ConfigBackend {
        if local_file_exists {
            ConfigBackend::LocalFile
        } else if windows {
            ConfigBackend::WindowsRegistry
        } else {
            ConfigBackend::UserFile
        }
    }

    /// The settings as wxRegConfig entries under
    /// [`WINDOWS_REGISTRY_ROOT`]: section = subkey (root entries
    /// have an empty subkey), ints as `REG_DWORD`, floats and
    /// strings as `REG_SZ` (wxRegConfig writes doubles as
    /// strings), recent files as root `file1`.. entries. The
    /// original's global-only hive is read-only, so on Windows
    /// without a local `rme.cfg` these writes silently fail there;
    /// the mapping is modelled and tested headlessly.
    pub fn registry_entries(&self) -> Vec<RegistryEntry> {
        let mut entries = Vec::new();
        for (index, path) in self.recent_files.iter().enumerate() {
            entries.push(RegistryEntry {
                subkey: String::new(),
                name: format!("file{}", index + 1),
                value: RegistryValue::Sz(path.clone()),
            });
        }
        for name in IO_ORDER {
            let Some(key) = ConfigKey::from_name(name) else {
                continue;
            };
            let value = match self.values.get(key as usize) {
                Some(Some(Value::Int(value))) => RegistryValue::Dword(*value as u32),
                Some(Some(Value::Float(value))) => RegistryValue::Sz(format_float(*value)),
                Some(Some(Value::Str(value))) => RegistryValue::Sz(value.clone()),
                _ => continue,
            };
            entries.push(RegistryEntry {
                subkey: key.section().unwrap_or_default().to_owned(),
                name: key.name().to_owned(),
                value,
            });
        }
        entries
    }

    /// Reads settings back from wxRegConfig entries (the Windows
    /// no-local-file branch of `Settings::load`): names match
    /// case-insensitively like registry value names, a `REG_SZ`
    /// holding a number reads as that number and vice versa, and
    /// missing entries keep their defaults.
    pub fn from_registry_entries(entries: &[RegistryEntry]) -> Self {
        let mut settings = Self::new();
        let mut recent: Vec<(usize, String)> = Vec::new();
        for entry in entries {
            if entry.subkey.is_empty() {
                if let Some(index) = recent_file_index(&entry.name) {
                    if let RegistryValue::Sz(path) = &entry.value {
                        if !path.is_empty() {
                            recent.retain(|(existing, _)| *existing != index);
                            recent.push((index, path.clone()));
                        }
                    }
                    continue;
                }
            }
            let Some(key) = ConfigKey::from_name(&entry.name) else {
                continue;
            };
            if !key
                .section()
                .is_some_and(|own| own.eq_ignore_ascii_case(&entry.subkey))
            {
                continue;
            }
            match (SPECS[key as usize].default, &entry.value) {
                (Some(DefaultValue::Int(_)), RegistryValue::Dword(value)) => {
                    settings.set_integer(key, *value as i32);
                }
                (Some(DefaultValue::Int(_)), RegistryValue::Sz(text)) => {
                    if let Ok(parsed) = text.trim().parse::<i32>() {
                        settings.set_integer(key, parsed);
                    }
                }
                (Some(DefaultValue::Float(_)), RegistryValue::Sz(text)) => {
                    if let Ok(parsed) = text.trim().parse::<f32>() {
                        settings.set_float(key, parsed);
                    }
                }
                (Some(DefaultValue::Str(_)), RegistryValue::Sz(text)) => {
                    settings.set_string(key, text.clone());
                }
                (Some(DefaultValue::Str(_)), RegistryValue::Dword(value)) => {
                    settings.set_string(key, (*value as i32).to_string());
                }
                _ => {}
            }
        }
        recent.sort_by_key(|(index, _)| *index);
        for (_, path) in recent {
            if !settings.recent_files.contains(&path) {
                settings.recent_files.push(path);
            }
        }
        settings.recent_files.truncate(MAX_RECENT_FILES);
        // The registry branch is not an in-directory installation.
        settings.set_integer(ConfigKey::IndirectoryInstallation, 0);
        settings
    }

    /// Where the original keeps `rme.cfg`: `./rme.cfg` when it
    /// exists (in-directory installation), else
    /// `<user config dir>/.rme/rme.cfg`. Returns the path and
    /// whether it is the in-directory file.
    pub fn config_path() -> (PathBuf, bool) {
        let local = PathBuf::from("rme.cfg");
        if local.exists() {
            return (local, true);
        }
        (user_config_dir().join(".rme").join("rme.cfg"), false)
    }

    /// Loads from [`Settings::config_path`]; a missing or unreadable
    /// file yields defaults (the original feeds wxFileConfig an
    /// empty stream in that case). Also records
    /// `INDIRECTORY_INSTALLATION` like the original.
    pub fn load() -> Self {
        let (path, in_directory) = Self::config_path();
        let mut settings = std::fs::read_to_string(&path)
            .map(|text| Self::from_config_str(&text))
            .unwrap_or_default();
        settings.set_integer(ConfigKey::IndirectoryInstallation, i32::from(in_directory));
        settings
    }

    /// Saves to [`Settings::config_path`], creating the `.rme`
    /// directory when needed (`Settings::save`).
    pub fn save(&self) -> std::io::Result<PathBuf> {
        let (path, _) = Self::config_path();
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        std::fs::write(&path, self.to_config_string())?;
        Ok(path)
    }
}

fn user_config_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("XDG_CONFIG_HOME").filter(|dir| !dir.is_empty()) {
        return PathBuf::from(dir);
    }
    if let Some(home) = std::env::var_os("HOME").filter(|dir| !dir.is_empty()) {
        return PathBuf::from(home).join(".config");
    }
    if let Some(appdata) = std::env::var_os("APPDATA").filter(|dir| !dir.is_empty()) {
        return PathBuf::from(appdata);
    }
    PathBuf::from(".")
}

/// wxFileConfig escapes backslashes and control characters in
/// string values; mirror that so multi-line values (the numerical
/// hotkeys) survive.
fn escape_value(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            _ => out.push(ch),
        }
    }
    out
}

fn unescape_value(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            out.push(ch);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('t') => out.push('\t'),
            Some('\\') => out.push('\\'),
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
            None => out.push('\\'),
        }
    }
    out
}

/// `file1`..=`file9` (case-insensitive, like wxConfig names).
fn recent_file_index(key: &str) -> Option<usize> {
    let digits = key
        .get(..4)
        .filter(|prefix| prefix.eq_ignore_ascii_case("file"))
        .map(|_| &key[4..])?;
    digits
        .parse::<usize>()
        .ok()
        .filter(|index| (1..=MAX_RECENT_FILES).contains(index))
}

/// A wxFileConfig value: double-quoted values keep their inner
/// spaces verbatim (escapes still apply), unquoted values are
/// unescaped as before.
fn parse_config_value(raw: &str) -> String {
    if let Some(quoted) = raw
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'))
        .filter(|_| raw.len() >= 2)
    {
        unescape_value(quoted)
    } else {
        unescape_value(raw)
    }
}

/// wxConfigBase environment expansion (on by default): `$VAR` and
/// `${VAR}` are replaced from the environment, `\$` is a literal
/// dollar sign and an unknown variable is left as written.
fn expand_env_vars(value: &str, env: &dyn Fn(&str) -> Option<String>) -> String {
    if !value.contains('$') {
        return value.to_owned();
    }
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\\' && chars.peek() == Some(&'$') {
            chars.next();
            out.push('$');
            continue;
        }
        if ch != '$' {
            out.push(ch);
            continue;
        }
        let braced = chars.peek() == Some(&'{');
        if braced {
            chars.next();
        }
        let mut name = String::new();
        while let Some(&next) = chars.peek() {
            if next.is_ascii_alphanumeric() || next == '_' {
                name.push(next);
                chars.next();
            } else {
                break;
            }
        }
        if braced {
            if chars.peek() == Some(&'}') {
                chars.next();
            } else {
                out.push_str("${");
                out.push_str(&name);
                continue;
            }
        }
        if name.is_empty() {
            out.push('$');
            if braced {
                out.push_str("{}");
            }
            continue;
        }
        match env(&name) {
            Some(replacement) => out.push_str(&replacement),
            None if braced => {
                out.push_str("${");
                out.push_str(&name);
                out.push('}');
            }
            None => {
                out.push('$');
                out.push_str(&name);
            }
        }
    }
    out
}

/// C `printf("%g")` / default `std::stringstream` formatting: six
/// significant digits, trailing zeros dropped, exponent form
/// outside `[1e-4, 1e6)`.
fn format_g(value: f64) -> String {
    if value == 0.0 {
        return if value.is_sign_negative() {
            "-0".to_owned()
        } else {
            "0".to_owned()
        };
    }
    if !value.is_finite() {
        return value.to_string();
    }
    let exponent = value.abs().log10().floor() as i32;
    if (-4..6).contains(&exponent) {
        let decimals = (5 - exponent).max(0) as usize;
        let text = format!("{value:.decimals$}");
        trim_trailing_zeros(&text)
    } else {
        let text = format!("{value:.5e}");
        let (mantissa, exp) = text.split_once('e').unwrap_or((&text, "0"));
        let exp: i32 = exp.parse().unwrap_or(0);
        format!(
            "{}e{}{:02}",
            trim_trailing_zeros(mantissa),
            if exp < 0 { "-" } else { "+" },
            exp.abs()
        )
    }
}

fn trim_trailing_zeros(text: &str) -> String {
    if text.contains('.') {
        text.trim_end_matches('0').trim_end_matches('.').to_owned()
    } else {
        text.to_owned()
    }
}

fn format_float(value: f32) -> String {
    // wxConfigBase writes doubles with %g; the value reads back
    // through the Float branch either way.
    format_g(f64::from(value))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_the_original_io_table() {
        let settings = Settings::new();
        assert_eq!(settings.get_integer(ConfigKey::UndoSize), 400);
        assert_eq!(settings.get_integer(ConfigKey::UndoMemSize), 40);
        assert!(settings.get_boolean(ConfigKey::GroupActions));
        assert!(settings.get_boolean(ConfigKey::WelcomeDialog));
        assert!(settings.get_boolean(ConfigKey::UseAutomagic));
        assert_eq!(settings.get_integer(ConfigKey::ActionsHistoryVisible), 0);
        assert_eq!(settings.get_float(ConfigKey::ScrollSpeed), 3.5);
        assert_eq!(settings.get_float(ConfigKey::ZoomSpeed), 1.4);
        assert_eq!(settings.get_string(ConfigKey::ScreenshotFormat), "png");
        assert_eq!(
            settings.get_string(ConfigKey::PaletteTerrainStyle),
            "large icons"
        );
        assert!(settings
            .get_string(ConfigKey::NumericalHotkeys)
            .starts_with("none:{}\n"));
        // Never persisted by the original: unset, reads as 0.
        assert_eq!(settings.get_integer(ConfigKey::ShowAsMinimap), 0);
        assert_eq!(ConfigKey::ShowAsMinimap.section(), None);
        // Every key has a unique name and the table is complete.
        assert_eq!(ConfigKey::ALL.len(), SPECS.len());
        for (index, key) in ConfigKey::ALL.iter().enumerate() {
            assert_eq!(*key as usize, index);
            assert_eq!(ConfigKey::from_name(key.name()), Some(*key));
        }
    }

    #[test]
    fn typed_access_mirrors_dynamic_value_semantics() {
        let mut settings = Settings::new();
        // Wrong-type setter on a typed slot is ignored.
        settings.set_string(ConfigKey::UndoSize, "lots");
        assert_eq!(settings.get_integer(ConfigKey::UndoSize), 400);
        assert_eq!(settings.get_string(ConfigKey::UndoSize), "");
        settings.set_float(ConfigKey::UndoSize, 1.5);
        assert_eq!(settings.get_float(ConfigKey::UndoSize), 0.0);
        // An unset slot adopts the first setter's type.
        settings.set_integer(ConfigKey::EraserKeepZones, 1);
        assert!(settings.get_boolean(ConfigKey::EraserKeepZones));
        settings.set_string(ConfigKey::EraserKeepZones, "no");
        assert!(settings.get_boolean(ConfigKey::EraserKeepZones));
    }

    #[test]
    fn config_roundtrip_preserves_values_unknowns_and_recent() {
        let text = "\
file1=/maps/canary.otbm
file2=C:\\\\maps\\\\old.otbm
FUTURE_ROOT=keepme
GOTO_WEBSITE_ON_BOOT=1

[Editor]
UNDO_SIZE=25
GROUP_ACTIONS=0
SCROLL_SPEED=2.25
RECENT_FILES=legacy
BOGUS_KEY=zzz

[Window]
WELCOME_DIALOG=0
ACTIONS_HISTORY_VISIBLE=1

[Future]
THING=1
";
        let settings = Settings::from_config_str(text);
        assert_eq!(settings.get_integer(ConfigKey::UndoSize), 25);
        assert!(!settings.get_boolean(ConfigKey::GroupActions));
        assert_eq!(settings.get_float(ConfigKey::ScrollSpeed), 2.25);
        assert!(!settings.get_boolean(ConfigKey::WelcomeDialog));
        assert!(settings.get_boolean(ConfigKey::ActionsHistoryVisible));
        assert!(settings.get_boolean(ConfigKey::GotoWebsiteOnBoot));
        assert_eq!(
            settings.recent_files(),
            ["/maps/canary.otbm", "C:\\maps\\old.otbm"]
        );
        assert_eq!(settings.unknown_entries().len(), 3);

        let saved = settings.to_config_string();
        let reloaded = Settings::from_config_str(&saved);
        assert_eq!(reloaded, settings);
        assert!(saved.contains("FUTURE_ROOT=keepme"));
        assert!(saved.contains("[Future]\nTHING=1"));
        assert!(saved.contains("NUMERICAL_HOTKEYS=none:{}\\n"));
        // Defaults the file never mentioned are written back, like
        // IO(SAVE) writing the whole table.
        assert!(saved.contains("UNDO_MEM_SIZE=40"));
    }

    #[test]
    fn malformed_and_misplaced_entries_keep_defaults() {
        let settings = Settings::from_config_str(
            "[Editor]\nUNDO_SIZE=banana\n[View]\nUNDO_SIZE=7\nWELCOME_DIALOG=0\n",
        );
        assert_eq!(settings.get_integer(ConfigKey::UndoSize), 400);
        assert!(settings.get_boolean(ConfigKey::WelcomeDialog));
        // The misplaced keys are preserved as unknown entries.
        assert_eq!(settings.unknown_entries().len(), 2);
    }

    #[test]
    fn recent_files_dedupe_front_and_cap() {
        let mut settings = Settings::new();
        for index in 0..12 {
            settings.add_recent_file(format!("/maps/{index}.otbm"));
        }
        assert_eq!(settings.recent_files().len(), MAX_RECENT_FILES);
        assert_eq!(settings.recent_files()[0], "/maps/11.otbm");
        settings.add_recent_file("/maps/5.otbm");
        assert_eq!(settings.recent_files()[0], "/maps/5.otbm");
        assert_eq!(
            settings
                .recent_files()
                .iter()
                .filter(|path| path.as_str() == "/maps/5.otbm")
                .count(),
            1
        );
        settings.add_recent_file("");
        assert_eq!(settings.recent_files()[0], "/maps/5.otbm");
    }

    #[test]
    fn wxfileconfig_semantics_and_registry_branch() {
        // The IO table lists every persisted key exactly once.
        assert_eq!(IO_ORDER.len(), 143);
        for name in IO_ORDER {
            let key = ConfigKey::from_name(name).unwrap();
            assert!(key.section().is_some(), "{name}");
        }
        // Case-insensitive sections/keys, comment after a group,
        // quoted value, duplicates last-one-wins, immutable entry,
        // environment expansion with \$ escaping.
        let text = "\
FILE1=/maps/first.otbm
file1=/maps/last.otbm
[editor] # the editor section
undo_size=25
UNDO_SIZE=30
!GROUP_ACTIONS=0
[Graphics]
SCREENSHOT_FORMAT=\" png \"
SCREENSHOT_DIRECTORY=$RME_TEST_DIR/shots
MINIMAP_EXPORT_DIR=\\$HOME/not-expanded
[Future]
THING=1
thing=2
";
        let env = |name: &str| (name == "RME_TEST_DIR").then(|| "/data".to_owned());
        let mut settings = Settings::from_config_str_with_env(text, &env);
        assert_eq!(settings.recent_files(), ["/maps/last.otbm"]);
        assert_eq!(settings.get_integer(ConfigKey::UndoSize), 30);
        assert!(!settings.get_boolean(ConfigKey::GroupActions));
        // Quoted values keep their inner spaces.
        assert_eq!(settings.get_string(ConfigKey::ScreenshotFormat), " png ");
        assert_eq!(
            settings.get_string(ConfigKey::ScreenshotDirectory),
            "/data/shots"
        );
        assert_eq!(
            settings.get_string(ConfigKey::MinimapExportDir),
            "$HOME/not-expanded"
        );
        assert_eq!(settings.unknown_entries().len(), 1);
        // Immutable GROUP_ACTIONS keeps its loaded raw value on
        // save even after the in-memory setting flips.
        settings.set_boolean(ConfigKey::GroupActions, true);
        let saved = settings.to_config_string();
        assert!(saved.contains("!GROUP_ACTIONS=0"), "{saved}");
        assert!(saved.contains("thing=2"), "{saved}");
        assert!(!saved.contains("THING=1"), "{saved}");
        // Sections are written in Settings::IO order.
        let view = saved.find("[View]").unwrap();
        let editor = saved.find("[Editor]").unwrap();
        let graphics = saved.find("[Graphics]").unwrap();
        assert!(view < editor && editor < graphics, "{saved}");
        let reloaded = Settings::from_config_str_with_env(&saved, &env);
        assert_eq!(reloaded.get_integer(ConfigKey::UndoSize), 30);
        assert!(!reloaded.get_boolean(ConfigKey::GroupActions));

        // setDefaults reapplies the IO table but leaves
        // non-persisted slots alone; DynamicValue::str via f2s/i2s.
        settings.set_integer(ConfigKey::UndoSize, 7);
        settings.set_integer(ConfigKey::ShowAvoidables, 1);
        settings.set_defaults();
        assert_eq!(settings.get_integer(ConfigKey::UndoSize), 400);
        assert!(settings.get_boolean(ConfigKey::ShowAvoidables));
        assert_eq!(settings.value_string(ConfigKey::UndoSize), "400");
        assert_eq!(settings.value_string(ConfigKey::ScrollSpeed), "3.5");
        assert_eq!(settings.value_string(ConfigKey::ScreenshotFormat), "png");
        assert_eq!(settings.value_string(ConfigKey::ShowAsMinimap), "");

        // Windows branch: local file wins, otherwise the read-only
        // HKLM hive; entries roundtrip through the registry model.
        assert_eq!(Settings::backend_for(true, true), ConfigBackend::LocalFile);
        assert_eq!(
            Settings::backend_for(true, false),
            ConfigBackend::WindowsRegistry
        );
        assert_eq!(Settings::backend_for(false, false), ConfigBackend::UserFile);
        assert!(WINDOWS_REGISTRY_ROOT.starts_with(r"HKEY_LOCAL_MACHINE\Software\"));
        let mut original = Settings::new();
        original.set_integer(ConfigKey::UndoSize, 42);
        original.set_float(ConfigKey::ZoomSpeed, 2.5);
        original.set_string(ConfigKey::ScreenshotFormat, "bmp");
        original.add_recent_file("/maps/canary.otbm");
        let entries = original.registry_entries();
        assert!(entries.contains(&RegistryEntry {
            subkey: "Editor".to_owned(),
            name: "UNDO_SIZE".to_owned(),
            value: RegistryValue::Dword(42),
        }));
        assert!(entries.contains(&RegistryEntry {
            subkey: "Graphics".to_owned(),
            name: "SCREENSHOT_FORMAT".to_owned(),
            value: RegistryValue::Sz("bmp".to_owned()),
        }));
        let restored = Settings::from_registry_entries(&entries);
        assert_eq!(restored.get_integer(ConfigKey::UndoSize), 42);
        assert_eq!(restored.get_float(ConfigKey::ZoomSpeed), 2.5);
        assert_eq!(restored.get_string(ConfigKey::ScreenshotFormat), "bmp");
        assert_eq!(restored.recent_files(), ["/maps/canary.otbm"]);
        assert_eq!(restored.get_integer(ConfigKey::IndirectoryInstallation), 0);
    }
}
