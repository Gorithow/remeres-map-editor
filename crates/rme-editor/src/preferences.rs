//! `PreferencesWindow` (`preferences.cpp`): the headless seeding
//! and Apply semantics behind the five notebook pages
//! (General/Editor/Graphics/Interface/Directories).
//!
//! The original controls are seeded from `g_settings` at
//! construction and `Apply()` writes every control back, so an
//! untouched Apply still normalises the settings it owns: the
//! General checkboxes seed from `getInteger(...) == 1` (a stored
//! 2 shows unchecked and is written back as 0), the other pages'
//! checkboxes seed from `getBoolean` (any nonzero), the spins
//! clamp to their ranges, the icon-background choice maps every
//! value but 88/255 to black, the screenshot-format choice maps
//! every string but the exact lowercase `png`/`jpg`/`tga`/`bmp`
//! to PNG, the cursor colour pickers hold bytes (alpha is seeded
//! but never written back — those two `setInteger` calls are
//! commented out), and the scroll/zoom sliders quantise the
//! speeds to tenths with a minimum of 0.1 (slider range
//! `1..=max(value, 100)`). The palette-style choices are the
//! exception: an unknown setting selects nothing and Apply
//! writes nothing for it. The texture-management pane and the
//! Defaults button exist only as commented-out / declared-but-
//! undefined code, so neither is reproduced.
//!
//! Creature Lua directories go through
//! `applyCreatureLuaDirectory`: an unchanged path is a no-op, a
//! missing directory warns and keeps the old setting, a changed
//! directory is loaded into the database first when a client is
//! loaded (a failed load also keeps the old setting), and any
//! applied change away from a non-empty previous directory asks
//! for a restart because the old definitions stay merged.

use rme_core::{ConfigKey, Settings};

/// General-page checkboxes, seeded with `getInteger(key) == 1`.
pub const GENERAL_CHECKBOXES: [ConfigKey; 6] = [
    ConfigKey::WelcomeDialog,
    ConfigKey::AlwaysMakeBackup,
    ConfigKey::UseUpdater,
    ConfigKey::OnlyOneInstance,
    ConfigKey::ShowTilesetEditor,
    ConfigKey::UseOldItemPropertiesWindow,
];

/// Editor/Graphics/Interface checkboxes, seeded with
/// `getBoolean(key)`.
pub const BOOLEAN_CHECKBOXES: [ConfigKey; 25] = [
    // Editor
    ConfigKey::GroupActions,
    ConfigKey::WarnForDuplicateId,
    ConfigKey::HouseBrushRemoveItems,
    ConfigKey::AutoAssignDoorId,
    ConfigKey::DoodadBrushEraseLike,
    ConfigKey::EraserLeaveUnique,
    ConfigKey::EraserKeepZones,
    ConfigKey::EraserKeepMapFlags,
    ConfigKey::AutoCreateSpawnMonster,
    ConfigKey::AutoCreateSpawnNpc,
    ConfigKey::RawLikeSimone,
    ConfigKey::MergeMove,
    ConfigKey::MergePaste,
    // Graphics
    ConfigKey::HideItemsWhenZoomed,
    ConfigKey::ShowPerformanceStats,
    ConfigKey::UseGuiSelectionShadow,
    // Interface
    ConfigKey::UseLargeTerrainToolbar,
    ConfigKey::UseLargeDoodadSizebar,
    ConfigKey::UseLargeItemSizebar,
    ConfigKey::UseLargeHouseSizebar,
    ConfigKey::UseLargeRawSizebar,
    ConfigKey::UseLargeContainerIcons,
    ConfigKey::UseLargeChooseItemIcons,
    ConfigKey::SwitchMousebuttons,
    ConfigKey::DoubleclickProperties,
];

/// General-page spins with their `wxSpinCtrl` ranges.
pub const SPINS: [(ConfigKey, i32, i32); 5] = [
    (ConfigKey::UndoSize, 0, 0x1000_0000),
    (ConfigKey::UndoMemSize, 0, 4096),
    (ConfigKey::WorkerThreads, 1, 64),
    (ConfigKey::ReplaceSize, 0, 100_000),
    (ConfigKey::DeleteBackupDays, 0, 365),
];

/// Cursor colour channels written by Apply (alpha excluded).
pub const CURSOR_CHANNELS: [ConfigKey; 6] = [
    ConfigKey::CursorRed,
    ConfigKey::CursorGreen,
    ConfigKey::CursorBlue,
    ConfigKey::CursorAltRed,
    ConfigKey::CursorAltGreen,
    ConfigKey::CursorAltBlue,
];

/// The restart notice shown after a creature directory change
/// away from a previously configured directory.
pub const CREATURE_RESTART_NOTICE: &str =
    "Restart the editor to remove definitions from the previous Lua directories.";

/// Icon-background choice value: 255 white, 88 gray, anything
/// else black (and Apply writes the mapped value back).
pub fn icon_background_value(stored: i32) -> i32 {
    match stored {
        255 => 255,
        88 => 88,
        _ => 0,
    }
}

/// Screenshot-format choice value: only the exact lowercase
/// strings select their format; anything else selects PNG.
pub fn screenshot_format_value(stored: &str) -> &'static str {
    match stored {
        "jpg" => "jpg",
        "tga" => "tga",
        "bmp" => "bmp",
        _ => "png",
    }
}

/// Slider position for a speed: `int(abs(speed) * 10)` for
/// scroll, `int(speed * 10)` for zoom, clamped to the slider
/// minimum of 1 (the maximum grows to fit, `max(value, 100)`,
/// so there is no upper clamp).
pub fn speed_slider_value(speed: f32, absolute: bool) -> i32 {
    let scaled = if absolute { speed.abs() } else { speed } * 10.0;
    (scaled as i32).max(1)
}

/// The scroll speed Apply writes: slider tenths, negated when
/// "Use inversed scroll" is checked (itself seeded from
/// `SCROLL_SPEED < 0`).
pub fn scroll_speed_value(inversed: bool, slider: i32) -> f32 {
    let sign = if inversed { -1.0 } else { 1.0 };
    sign * slider as f32 / 10.0
}

/// Normalise every setting the window owns to what its control
/// would hold, in place. Used both to seed the draft (so the
/// pages display the original's seeded values) and on Apply
/// (so untouched controls write back exactly like the
/// original). Settings the window does not own — including the
/// commented-out texture settings and the cursor alphas — are
/// left alone, as are out-of-range copy-format selections
/// (`wxRadioBox::SetSelection` with an invalid index is a
/// debug assert / no-op in the original).
pub fn normalize_preferences(settings: &mut Settings) {
    for key in GENERAL_CHECKBOXES {
        let value = settings.get_integer(key) == 1;
        settings.set_boolean(key, value);
    }
    for key in BOOLEAN_CHECKBOXES {
        let value = settings.get_boolean(key);
        settings.set_boolean(key, value);
    }
    for (key, min, max) in SPINS {
        let value = settings.get_integer(key).clamp(min, max);
        settings.set_integer(key, value);
    }
    let background = icon_background_value(settings.get_integer(ConfigKey::IconBackground));
    settings.set_integer(ConfigKey::IconBackground, background);
    let format = screenshot_format_value(settings.get_string(ConfigKey::ScreenshotFormat));
    settings.set_string(ConfigKey::ScreenshotFormat, format);
    for key in CURSOR_CHANNELS {
        // `wxColor` channels are bytes; the stored integers
        // wrap through `unsigned char` on the way in.
        let value = settings.get_integer(key) as u8;
        settings.set_integer(key, i32::from(value));
    }
    let scroll = settings.get_float(ConfigKey::ScrollSpeed);
    let slider = speed_slider_value(scroll, true);
    settings.set_float(
        ConfigKey::ScrollSpeed,
        scroll_speed_value(scroll < 0.0, slider),
    );
    let zoom_slider = speed_slider_value(settings.get_float(ConfigKey::ZoomSpeed), false);
    settings.set_float(ConfigKey::ZoomSpeed, zoom_slider as f32 / 10.0);
}

/// The draft the window edits: a copy of the live settings with
/// the owned controls seeded as the original seeds them.
/// Cancelling drops it; the live settings are untouched.
pub fn preferences_draft(settings: &Settings) -> Settings {
    let mut draft = settings.clone();
    normalize_preferences(&mut draft);
    draft
}

/// `palette_update_needed`: the tileset-editor checkbox (seeded
/// `== 1`) differs from the live setting read as a boolean, so
/// a stored 2 counts as a change even untouched.
pub fn palette_update_needed(previous: &Settings, committed: &Settings) -> bool {
    previous.get_boolean(ConfigKey::ShowTilesetEditor)
        != committed.get_boolean(ConfigKey::ShowTilesetEditor)
}

/// What Apply must do with one creature Lua directory before
/// any loading happens (`applyCreatureLuaDirectory`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CreatureDirectoryPlan {
    /// Same path as configured: nothing happens, even if the
    /// directory no longer exists.
    Unchanged,
    /// Changed to a non-empty path that does not exist: warn
    /// with this message and keep the previous setting.
    Missing(String),
    /// Changed to an existing directory while a client is
    /// loaded: load it into the database first; only a
    /// successful load applies the new setting.
    Load,
    /// Changed to an empty path, or no client is loaded: the
    /// new setting applies without loading.
    ApplyWithoutLoad,
}

pub fn creature_directory_plan(
    name: &str,
    previous: &str,
    new: &str,
    new_exists: bool,
    client_loaded: bool,
) -> CreatureDirectoryPlan {
    if new == previous {
        return CreatureDirectoryPlan::Unchanged;
    }
    if !new.is_empty() {
        if !new_exists {
            return CreatureDirectoryPlan::Missing(format!(
                "{name} Lua directory does not exist: {new}"
            ));
        }
        if client_loaded {
            return CreatureDirectoryPlan::Load;
        }
    }
    CreatureDirectoryPlan::ApplyWithoutLoad
}

/// The resolved outcome of one creature directory change.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CreatureDirectoryChange {
    pub applied: bool,
    pub needs_restart: bool,
    pub warnings: Vec<String>,
}

/// A creature-directory load attempt: warnings on success,
/// or the error plus warnings on failure.
pub type CreatureLoadOutcome = Result<Vec<String>, (String, Vec<String>)>;

/// Resolve a plan once the caller has attempted the load the
/// plan asked for. `load` is `Some(Ok(warnings))` /
/// `Some(Err((error, warnings)))` for a `Load` plan (the error
/// is reported before the load warnings, as in the original)
/// and `None` otherwise. An applied change needs a restart
/// when the previous directory was non-empty, because its
/// definitions remain merged in the database.
pub fn resolve_creature_directory(
    plan: CreatureDirectoryPlan,
    previous: &str,
    load: Option<CreatureLoadOutcome>,
) -> CreatureDirectoryChange {
    let applied = |warnings| CreatureDirectoryChange {
        applied: true,
        needs_restart: !previous.is_empty(),
        warnings,
    };
    match plan {
        CreatureDirectoryPlan::Unchanged => CreatureDirectoryChange::default(),
        CreatureDirectoryPlan::Missing(warning) => CreatureDirectoryChange {
            warnings: vec![warning],
            ..Default::default()
        },
        CreatureDirectoryPlan::ApplyWithoutLoad => applied(Vec::new()),
        CreatureDirectoryPlan::Load => match load {
            Some(Ok(warnings)) => applied(warnings),
            Some(Err((error, mut warnings))) => {
                let mut all = vec![error];
                all.append(&mut warnings);
                CreatureDirectoryChange {
                    warnings: all,
                    ..Default::default()
                }
            }
            // The caller did not attempt the load the plan
            // required; treat it as not applied rather than
            // silently recording an unloaded directory.
            None => CreatureDirectoryChange::default(),
        },
    }
}

/// The palette/view follow-up of Apply: a tileset-editor toggle
/// reloads the map window instead of rebuilding the palettes,
/// unless a creature directory also applied; any applied
/// creature change refreshes the view. (`must_restart` in the
/// original is never set, so its notice is dead code; the
/// creature restart notice is separate.)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PreferencesApplyOutcome {
    pub rebuild_palettes: bool,
    pub refresh_view: bool,
}

pub fn preferences_apply_outcome(
    palette_update_needed: bool,
    creature_applied: bool,
) -> PreferencesApplyOutcome {
    PreferencesApplyOutcome {
        rebuild_palettes: !palette_update_needed || creature_applied,
        refresh_view: creature_applied,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings_with(pairs: &str) -> Settings {
        Settings::from_config_str(pairs)
    }

    #[test]
    fn draft_seeding_and_apply_normalisation_match_the_controls() {
        // General checkboxes seed == 1, the rest getBoolean;
        // spins clamp; icon background and screenshot format
        // fall back to black/PNG; cursor channels wrap to
        // bytes while alpha is untouched; speeds quantise to
        // slider tenths with a 0.1 floor.
        let settings = settings_with(
            "USE_UPDATER=2\n[Window]\nWELCOME_DIALOG=2\n[Editor]\nGROUP_ACTIONS=2\n\
             UNDO_SIZE=-5\nWORKER_THREADS=0\nREPLACE_SIZE=999999\n\
             SCROLL_SPEED=-1.25\nZOOM_SPEED=0\n\
             [Graphics]\nICON_BACKGROUND=42\nSCREENSHOT_FORMAT=PNG\n\
             CURSOR_RED=300\nCURSOR_GREEN=-1\nCURSOR_ALPHA=7\n",
        );
        let draft = preferences_draft(&settings);
        assert!(
            !draft.get_boolean(ConfigKey::WelcomeDialog),
            "2 seeds unchecked"
        );
        assert!(!draft.get_boolean(ConfigKey::UseUpdater));
        assert!(
            draft.get_boolean(ConfigKey::GroupActions),
            "getBoolean seeds checked"
        );
        assert_eq!(draft.get_integer(ConfigKey::UndoSize), 0);
        assert_eq!(draft.get_integer(ConfigKey::WorkerThreads), 1);
        assert_eq!(draft.get_integer(ConfigKey::ReplaceSize), 100_000);
        assert_eq!(draft.get_integer(ConfigKey::IconBackground), 0);
        assert_eq!(draft.get_string(ConfigKey::ScreenshotFormat), "png");
        assert_eq!(draft.get_integer(ConfigKey::CursorRed), 44);
        assert_eq!(draft.get_integer(ConfigKey::CursorGreen), 255);
        assert_eq!(
            draft.get_integer(ConfigKey::CursorAlpha),
            7,
            "alpha never written"
        );
        assert_eq!(draft.get_float(ConfigKey::ScrollSpeed), -1.2);
        assert_eq!(draft.get_float(ConfigKey::ZoomSpeed), 0.1);
        // The live settings keep their stored values until Apply.
        assert_eq!(settings.get_integer(ConfigKey::WelcomeDialog), 2);

        // Known values survive; a large speed keeps its slider
        // maximum grown instead of clamping to 100.
        let settings = settings_with(
            "[Graphics]\nICON_BACKGROUND=88\nSCREENSHOT_FORMAT=tga\n\
             [Editor]\nSCROLL_SPEED=15.05\nZOOM_SPEED=-2\n",
        );
        let draft = preferences_draft(&settings);
        assert_eq!(draft.get_integer(ConfigKey::IconBackground), 88);
        assert_eq!(draft.get_string(ConfigKey::ScreenshotFormat), "tga");
        assert_eq!(draft.get_float(ConfigKey::ScrollSpeed), 15.0);
        assert_eq!(draft.get_float(ConfigKey::ZoomSpeed), 0.1);
        assert_eq!(speed_slider_value(15.05, true), 150);
        assert_eq!(speed_slider_value(0.0, true), 1);
    }

    #[test]
    fn creature_directory_changes_follow_apply_creature_lua_directory() {
        // Unchanged is a no-op even when the directory is gone.
        let plan = creature_directory_plan("Monsters", "/gone", "/gone", false, true);
        assert_eq!(plan, CreatureDirectoryPlan::Unchanged);
        assert_eq!(
            resolve_creature_directory(plan, "/gone", None),
            CreatureDirectoryChange::default()
        );

        // Missing directory: exact warning, setting kept.
        let plan = creature_directory_plan("NPCs", "", "/nope", false, true);
        let change = resolve_creature_directory(plan, "", None);
        assert!(!change.applied);
        assert_eq!(
            change.warnings,
            ["NPCs Lua directory does not exist: /nope"]
        );

        // Existing directory with a client loaded must load;
        // failure keeps the old setting and reports the error
        // before the load warnings.
        let plan = creature_directory_plan("Monsters", "/old", "/new", true, true);
        assert_eq!(plan, CreatureDirectoryPlan::Load);
        let change = resolve_creature_directory(
            plan.clone(),
            "/old",
            Some(Err(("boom".to_owned(), vec!["warn".to_owned()]))),
        );
        assert!(!change.applied);
        assert_eq!(change.warnings, ["boom", "warn"]);
        let change = resolve_creature_directory(plan, "/old", Some(Ok(vec!["warn".to_owned()])));
        assert!(change.applied);
        assert!(change.needs_restart, "previous directory was set");
        assert_eq!(change.warnings, ["warn"]);

        // No client loaded, or clearing the path: applies
        // without loading; restart only from a non-empty
        // previous directory.
        let plan = creature_directory_plan("Monsters", "", "/new", true, false);
        let change = resolve_creature_directory(plan, "", None);
        assert!(change.applied && !change.needs_restart);
        let plan = creature_directory_plan("Monsters", "/old", "", false, true);
        let change = resolve_creature_directory(plan, "/old", None);
        assert!(change.applied && change.needs_restart);
    }

    #[test]
    fn palette_update_and_apply_outcome_match_apply() {
        // Stored 2: getBoolean true vs checkbox (== 1) false,
        // so even an untouched Apply counts as a toggle.
        let previous = settings_with("[Editor]\nSHOW_TILESET_EDITOR=2\n");
        let committed = preferences_draft(&previous);
        assert!(palette_update_needed(&previous, &committed));
        let previous = settings_with("[Editor]\nSHOW_TILESET_EDITOR=1\n");
        let committed = preferences_draft(&previous);
        assert!(!palette_update_needed(&previous, &committed));

        assert_eq!(
            preferences_apply_outcome(false, false),
            PreferencesApplyOutcome {
                rebuild_palettes: true,
                refresh_view: false
            }
        );
        assert_eq!(
            preferences_apply_outcome(true, false),
            PreferencesApplyOutcome {
                rebuild_palettes: false,
                refresh_view: false
            }
        );
        assert_eq!(
            preferences_apply_outcome(true, true),
            PreferencesApplyOutcome {
                rebuild_palettes: true,
                refresh_view: true
            }
        );
    }
}
