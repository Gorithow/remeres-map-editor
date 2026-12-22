# Plan for rewriting RME in Rust

Reference point: `opentibiabr/remeres-map-editor` @
`a9e336f9b933f7a9c4d52ffa31b14616cb0da8b8` (2026-12-11).

## Scale of the original

Measured in the checkout:

- 108,528 lines of C/C++ in `source/` (138 `.cpp` files, 150 `.h`);
- 126 XML files, 101 PNG, 47 XPM, 14 Lua scripts, 4 protobuf schemas;
- dependencies including wxWidgets, OpenGL/glad, Lua + sol2, protobuf, pugixml,
  SQLite, liblzma, Asio, cpr, spdlog, fmt, nlohmann-json.

Approximate breakdown of the C++ code:

| Area | Lines |
| --- | ---: |
| GUI, windows, palettes | 28,162 |
| Brushes and materials | 16,121 |
| Rendering and sprites | 16,068 |
| Map and editor model | 14,441 |
| Map I/O and formats | 10,689 |
| Lua | 7,899 |
| Map templates | 7,013 |
| Live/network | 3,098 |
| Other | 5,037 |

Conclusion: full parity is a multi-stage project. A one-off
"translate everything" would produce code that cannot be verified.
Each stage below should end with something runnable and testable.

## Target architecture

```text
crates/
  rme-otbm       OTBM/OTBI/OTMM node tree, lossless roundtrip
  rme-core       Position, Tile, Item, Map, Town, House, Spawn, Waypoint
  rme-data       items.xml/OTB, appearances.dat/.spr, materials/tilesets XML
  rme-editor     selection, actions, undo/redo, copy/paste, brush engine
  rme-render     sprite atlas, tile drawing, minimap (wgpu)
  rme-app        egui/eframe GUI: windows, palettes, menu, preferences
  rme-lua        script API compatible with the current Lua, if it is to stay
  rme-live       live collaboration protocol
  rme-cli        inspect/verify/convert/export without GUI
```

The model (`rme-core`, `rme-editor`) does not depend on the GUI or the renderer. This
is the opposite of the current layout, in which the logic is intertwined with wxWidgets,
and a prerequisite for sensible tests.

## Stages

### 0. Format foundations -- started

- [x] OTBM node tree: parse/serialize, escaping, wildcard identifier.
- [x] CLI `inspect`/`verify`/`roundtrip`.
- [x] Roundtrip on a real map `canary.otbm` (19.7 MB) -- result
      identical byte for byte.
- [ ] Tests on maps of the remaining OTBM versions (samples needed).
- [x] Semantic reading of tile/item/house/town/waypoint into `rme-core`.
- [x] Semantic saving with comparison: load -> save -> load yields the same map
      (verified on `canary.otbm` + external files).
- [x] houses/spawns/zones XML (parse + serialize + roundtrip).
- [x] OTMM (block export + PNG/BMP images, automap colors from the client,
      load-bar progress following the original's percentage sequences; `iominimap`
      closed in chunk 184, residual differences in PARITY).
- [x] OTGZ: tar.gz archive `world/{monsters,houses,npcs}.xml` +
      `world/map.otbm` (load/save/getVersionInfo like the original's
      `OTGZ_SUPPORT` paths; zones outside the archive, as in the original),
      CLI `convert` OTBM<->OTGZ, GUI open/save.
- [x] `IOMap` contract (`iomap.h`): headless in `rme-data::iomap`
      (default version OTBM5 vs. a constructor forcing OTBM1,
      `ImportType` 0-3, warnings appended / error overwritten,
      `queryUser` as a callback, `VirtualIOMap` with version only)
      + shared load/save dispatch by extension
      (otmm/otgz, the rest OTBM like `Map::open`) wired into
      the GUI and CLI.
- [x] Old OTMM map format (`iomap_otmm`, dead and not compiling
      in the original): load/save/getVersionInfo in `rme-core::otmm`, the writer
      emits the reader's layout, the loader also accepts the writer's layout
      (tile flags before ground id, houses u16), CLI `convert`
      OTBM/OTGZ<->OTMM, GUI open/save/import (drops of zones/waypoints/
      excess descriptions reported in the status, identifier
      and default XML names when saving to OTBM/OTGZ, minimap
      .otmm rejected with a hint; classification from the item database
      (`OtmmItemClassification` from `ItemDatabase`, via `IoMap`
      and the GUI): meta-items not saved, ground with border-equivalent
      skipped at a border piece and restored on load,
      complex/subtype ground as a child node returning to ground,
      depot/door/teleport attributes and container children gated
      by item kind; without a database everything preserved verbatim).
- [x] Classified OTBM load/save (`iomap_otbm` audit 224-225):
      with an item database, load like the original (OTBM1 subtype byte,
      rejection of id 0/without a sprite, ground/border routing,
      subclass gating, attribute-map quirks), canonical
      `saveMap` saving (OTBM5 version floor when encoding
      according to the map version, editor stamp, basenames of external
      files, `SAVE_WITH_OTB_MAGIC_NUMBER`, COUNT/CHARGES synthesis,
      OTBM4/6 attribute-map vs. legacy), `getVersionInfo` probe;
      without a database, conservative verbatim load/save. Residuals
      in PARITY.
- [x] Streaming partial OTBM load (chunk 230): classified
      load via `NodeStream` (`BinaryNode` load/advance) --
      a syntax error/premature end returns a partial map, bytes
      after the map-data node unread, `MAP_DATA` as the first
      child of the root, header resync after an unknown attribute +
      one description (last wins), signed version comparison
      >OTBM6.
- [x] >OTBM6 version prompt (chunk 232): Yes/No "Map
      error" dialog in the GUI when opening and importing a map (also OTBM
      in OTGZ), No ends the load with the original's error before reading
      width/height, headless without an answer loads with a warning.
- [x] Empty child after premature end (chunk 234): stale
      `last_was_start` materializes one empty child at
      each nesting level, so load loops warn
      with their own wording (map/tile/town/waypoint/item,
      container), and loops with `continue` before `getChild()`
      stay silent as in the original.
- [x] Subtype provenance (chunk 237): an item loaded without
      count/charges has subtype field 0 (`Create_OTBM` count 0),
      a fresh one from the editor has the type default (`Create(id)`: 1 / liquid /
      charges), subclasses 0 in both cases; synthesis of
      COUNT/CHARGES/the OTBM1 byte and `subtype_of`/`count_of`
      (also Lua getters) read this provenance, `deep_copy`
      preserves the loaded 0.

Exit criterion: a real map passes roundtrip without losing nodes,
and after the semantic stage also without losing meaning.

### 1. Client data

- [x] `items.otb` + `items.xml`, client versions from `data/clients.xml`;
      item database (`ItemDatabase`): classification from OTB/appearances,
      `items.xml` overlay, meta-items, raw tileset ranges and "Others"
      (`items` module closed by the 2026-12-21 audit, chunk 212).
- [~] `appearances.dat` (protobuf), `catalog-content.json` and sprite
      sheets LZMA/BMP (decoding + extraction + UV + egui textures
      in the GUI) and animations (`Animator`: sync/async/counted/ping-pong phases,
      sprite selection by frame, 250 ms repaint; random start
      and phase times on a bit-exact port of `std::mt19937` +
      `uniform_random` from `common.cpp`, shared by the animator,
      `rme-editor::common` and Lua algo/geo); legacy `.dat`/`.spr`
      is dead code in this fork (`CLIENT_VERSION 1100`, path
      `#if CLIENT_VERSION < 1100`), so it is not a parity gap;
      OTML (parser/emitter + extraction of `.otfi` DatSpr fields) ported
      headless in `rme-data::otml` with the original's quirks, `otml`
      closed by audit (value<string> only strips quotes,
      byte-exact parse/save roundtrip);
      `sprite_appearances` closed (loaded/data/upload state
      per sheet, catalog append/eager-load, ICON_BACKGROUND
      icons, PNG exports of a sprite and a sheet);
      `client_assets` closed (order and errors of
      loadAppearanceProtobuf 1:1, load/save `ASSETS_DATA_DIRS`,
      client auto-load at startup, picker in Preferences);
      `graphics` closed by the 2026-12-21 audit (chunk 216: sprite
      selection and wrap by `numsprites`, frame groups, hangable hook,
      draw offset, outfit template/fallback, editor sprites;
      residuals in PARITY).
- [x] Materials/tilesets/brushes/borders XML: recursive includes,
      definitions of brushes/borders/tilesets with merging of redefinitions by name,
      full ground brush semantics (borders/friend/enemy/optional/specific)
      and wall brushes (pieces per alignment, doors/windows, railing, redirect);
      carpet/table/doodad painting semantics (alternate/composite). The SQLite brush store (`brush_database`) ported headless
      in `rme-data` (schema v1-v6, repositories, audit, transactions
      with savepoints; rusqlite bundled; closing audit chunk 223:
      `sqlite3_column_*` type coercion, upfront prepare, NUL/relative
      paths -- residuals in PARITY) and the GUI inspector
      (`sqlite_materials_inspector` closed: formatting of the audit
      report/brush/tileset details 1:1, Summary/Brushes/
      Tilesets tabs, Reload preserving tab/type, fresh dialog
      and read-only connection on each opening on the tracked
      main database path, menu gate loaded+USE_SQLITE+
      no bootstrap, splitter 280/180) and the bootstrap import of materials XML into SQLite
      (`rme-data::sqlite_bootstrap`: initialize/shouldSkip/bootstrap
      in a single transaction -- global borders, ground/wall/doodad/
      carpet/table from the brushs.xml include tree, tilesets, single-brush
      validation import; the GUI builds the database in a background thread when loading
      materials according to `USE_SQLITE_MATERIALS`, skips a complete import,
      status/popup like the original; verified on the real data/:
      2148 brushes, 235 border sets, 100 tilesets, 0 warnings).
- [~] Creature/NPC/monster definitions: type databases from the datapack
      (Lua/XML/.npc, OT import, missing types, saveToXML, detection
      of directories from the map path) + name picker in the GUI with look icons
      (template colorization + addons) and grouping of creature
      palette tilesets (`createOtherTileset`/`createNpcTileset`:
      All + datapack folder groups + preserved Monsters
      tileset XML, synthetic NPCs with unassigned types,
      monster search by regex on Enter, ticked list
      for Place Spawn with Untick all); `palette_monster` closed:
      headless panel/listbox + Place Monster/Spawn toggles
      in the GUI with panel selection separate from the current brush;
      datapack directories
      detected from the map path and adopted into the Lua directory
      settings when those are empty or stale); creature
      model (`monster`/`npc`) closed: `saved`/
      `selected` flags with the original's accessors, `DirID2Name`/
      `DirName2ID`, spawn saving with a claim of the first
      covering square in scan order, `selected`
      mirrored from entity selection every GUI frame, creature `z`
      unified as an absolute floor; spawn model
      (`spawn_monster`/`spawn_npc`) closed: `SpawnArea`
      with default size 3, `getSize`/`setSize` accessors
      (assert 0..100 debug only), `selected` flag mirrored
      from entity selection, `operator==` by size only
      and a registry of centers in `std::set` order;
      `lua_parser` closed (scraping of create-call/local-string/
      outfit with quirks: only spaces/tabs before `(`, `.outfit`
      searched before `:outfit(`, no check of the character before
      the field key, 32-bit int wrap on value overflow
      rejected by the `>= 0` check); NPC database (`npcs`)
      closed: exact-case XML root/attributes with a lowercased
      `look`, partial mutation of a missing NPC via a base-less Lua
      outfit, `.npc` file sscanf quirks, self-closing empty
      saveToXML root; monster database (`monsters`) closed:
      exact-case look `item` attribute, `as_int` only ASCII
      whitespace, unicode-lowercase of the datapack folder, an empty
      name always imports as new, import registration
      in the Monsters group, tab/newline escaping in saveToXML.

### 2. Headless model and editing

- [x] Sparse map storage (`BTreeMap<Position, Tile>`).
      The original's hex-tree (`map_region`/`map_allocator`/`con_vector`)
      closed headless in `rme-core::map_region` with quirks
      (live visibility offset by the client id value,
      tilecount wrap after removing an uncounted tile
      via clearTile, tree traversal order, coordinate
      aliasing modulo 65536); the map backing store is still
      BTreeMap (z/y/x order instead of the tree). Map model (`map`/`basemap`) closed:
      editor state (name/filename/error/has_changed/unnamed/
      unique_ids, equality ignores it; `IoMap::load_map` adopts
      filename/name and clears changes like `Map::open`, external
      file name setters clear `unnamed`), `doChange`/
      `clearChanges`, dimension clamp 64-65000,
      `cleanInvalidTiles`/`cleanDeletedZones`/`getZonePosition`,
      expanding-square spawn lists (the duplicated monster side
      scan preserved, overshoot bounded instead of a hang),
      unique id registry via `setTile`/`swapTile`/`clear`
      (without `remove`, old ids remain), `foreach_*`/`remove_if`/`RemoveItem*` templates and
      Remove/Count/EditMonsterSpawnTime and the dead
      8-bit BMP `exportMinimap` (R,G,B,0 palette, file size
      from map height).
- [x] Complex items: container, teleport, door, depot, attributes (model + OTBM).
      Item model (`item`/`complexitem`) closed: editor-only
      `selected`/`frame` flags (`deep_copy` preserves selection, resets frame
      recursively; equality ignores both, so the undo snapshot
      diff is exact), selection mirrored from `Selection` every GUI frame
      (whole-tile like `Tile::select`, without descending into containers),
      `animate` from the animator frame, `ItemProperty` + `has_property`
      on `ItemType` (`HASHEIGHT`/`PROTECTIONZONE` always false, uid
      blocks `MOVEABLE`), weight of both `getWeight` overloads (container
      only its own) + count/subtype/canHold/fullName, liquid
      name/id tables in `rme-core` (corrected "Candyfluid" spelling,
      unknown name -> `LIQUID_NONE`), door/depot (depot read
      truncated to u8)/teleport/container accessors and text/desc/aid/uid
      overriding like the attribute map.
- [x] Tile model (`tile`) closed: statflags
      (selected/unique/blocking/op-border/table/carpet/modified)
      + minimap color cache in `rme-core`, `Tile::update`/
      `updateStateForItem`/`finalizeLoadedState` with quirks
      (only MODIFIED survives reset, ground contributes no
      table/carpet/op-border, the last non-zero color wins,
      void blocking) driven by classification from `ItemDatabase`
      (`isWall`/`isTable`/`isCarpet` flagged in `apply_materials`
      like the brush loaders), wired into map/materials/
      item loading in the GUI and selection sync; deepCopy/merge/select/pop/
      cleanBorders (leading run only) and house/zone accessors.
- [x] Map registries (`town`/`waypoints`/`zones`/`waypoint_brush`):
      `Towns` (duplicate id rejected, `getEmptyID` = max+1 with reuse
      after removing the highest), `Waypoints` (lower-case keys,
      `addWaypoint` replaces a duplicate and creates an empty tile at the position,
      lookup by name/position), `Zones` (name and id unique,
      `generateID` smallest free, id 0 registrable) headless
      in `rme-core` and wired into the OTBM/zones.xml loader, palettes
      and import; `WaypointBrush` headless with case-insensitive lookup
      of editor branches.
- [x] Actions and undo/redo history, selection (tile + entities: plain/Ctrl-click
      top entity; selection sessions as undo batches
      `ACTION_SELECT`/`ACTION_UNSELECT` with selection snapshots),
      copybuffer (also entity level) closed (order of
      `Tile::addItem` in copy/cut/paste/move, house/flags according to
      the selection ground in copy/cut and the storage ground in move);
      `action` closed
      (resetTimer zeroing the timestamp on mouse release,
      `Map::hasChanged`/`Editor::hasChanges` semantics instead of
      comparing the history index, stale `memory_size` after
      `clear()`, merged revert as a non-empty batch).
- [~] Brushes: raw/flood fill, eraser with faithful draw/undraw semantics, zone brush closed (canDraw/draw only on ground/undraw without ground), `brush` closed (Brushes registry/unserializeBrush+Border, terrain friend/enemy resolved at load, flag/door with auto-assign and a decoration/optional-border quirk with rejection of an empty tile), `brush_enums` closed (TileAlignment/WallTileAlignment neighbor bits wired into ground/wall masks, discriminants tested against the header)
      (leave-unique/keep-zones/keep-map-flags, automagic cleanBorders
      + wallize/tableize/carpetize/borderize of the surroundings), ground brush
      with autoborders
      (doBorders, optional border, blocking by walls;
      `ground_brush` closed -- specific cases dead as in the original's
      loader, unknown border/to/optional rejected with has_* flags)
      and wall brush (doWalls full/half, decorations, door brush, shift,
      railing/redirect; `wall_brush` closed -- classification by stamps
      in load order, id truncation, an unknown door type classifies,
      auto-assign only ITEM_TYPE_DOOR) done headless and verified
      on real materials + a canary.otbm sample, and carpet brush closed
      (doCarpets, "tiny" border pieces, total_chance reset in
      the local form and load abort on its conflict, id
      truncation to uint16), table brush closed (doTables, signed
      chance, id/lookid truncation to uint16, load abort on a piece
      conflict, neighbor mask at the x/y=0 edge) and doodad brush
      closed (alternate single/composite, preview scatter according to
      thickness, paint/undraw incl. raw-claimed items, pugixml
      semantics at load) and flag/zone/house (+auto door id, door/not-moveable
      classification from the item database in the GUI), house-exit,
      waypoint and spawn/monster/npc brushes headless (actions with snapshots
      of map lists under undo); monster/npc/spawn-monster/
      spawn-npc/house-exit/raw brush types closed headless (names with a fallback
      for a missing type, look id, canDrag/canSmear/oneSizeFitsAll
      from the headers, a null type never draws, yet NPC undraw still
      removes; spawn created before monster dedupe, the name roll
      in scatter consumed also on canDraw refusal). Ground/wall/carpet/table/doodad brushes wired
      into the GUI (palette with tilesets and search, brush size,
      automagic, right button = undraw, Alt = replace/shift, doodad:
      variation/shape/erase settings + re-border batch);
      flag/house/house-exit/zone/waypoint/spawn/monster/npc brushes
      wired into the GUI (special brushes panel: selection and adding
      of houses/zones/waypoints from map lists, creature name typed or
      from existing spawns, density/spawn time/weight, markers
      of spawns/creatures/waypoints/exits on the canvas; house/zone/waypoint
      palettes finished: town selection + No Town,
      Add/Edit (`EditHouseDialog` with validation and a duplicate
      name warning)/Remove/Go to houses, house palette
      closed (headless `HousePalette`: towns in id order
      + No Town at the end, list stably sorted
      case-insensitively by description, Add appends without sort, Edit
      sorts with selection following the house, Remove selects
      the next/previous row without resetting the Select Exit toggle,
      town/house selection returns to House tiles, OnUpdate preserves
      the town index with a `<=` quirk, stale exit brush, 300 ms
      timer refreshes only other palettes, duplicate warning
      once per house), zone palette closed
      (list descending by name, OTBM 3+ gate, inline label
      editing: an empty rename removes without clearing tiles, a duplicate
      is vetoed and leaves hotkeys disabled like cancel, rename
      regenerates the id, Add reuses an unnamed row, Remove
      with `cleanDeletedZones`, right-click also centers on the origin
      of an unpainted zone, 300 ms refresh timer with OnUpdate
      cleanup, XML import/export with positions and pugixml semantics;
      headless `ZonePalette`),
      waypoint rename/remove with case-insensitive uniqueness, list descending by lower-case, OTBM 3+ gate, a new waypoint without a position placed by brush, inline label editing in the GUI (double-click/Add, hotkeys disabled while typing and after Esc cancel, 300 ms refresh timer, click also centers on an origin without a position; headless `WaypointPalette` with label-editing quirks); the house registry has a `max_house_id` counter like the original's `Houses` -- `getEmptyID` does not reuse the id of a removed highest house, loaders/import/undo register via `addHouse`; `House::size()` computed from the house's tiles (walls outside sqm, unless a table or door on top) feeds `size` in houses.xml (a write-only attribute, with no field in the model), map statistics and Cyclopedia's `size_sqm`, and `hasDoorID`/`getDoorIDPositions` have the original's pending tile semantics).

### 3. Renderer and GUI

- [~] Map canvas: pan/zoom, floors, selection, sprites from the client
      (border/bottom/common/top layers, elevation, pattern/subtype);
      sprite animations work; grid, drawing multiple floors
      with shade and SE offset, ingame box, tooltips and brush
      footprint preview done; canvas context menu
      (`MapPopupMenu::Update` headless in `rme-editor::map_popup`
      with quirks: `topMonster` never assigned, `topItem` fallback
      to ground, different spawn/ground labels in branches,
      plain-door gate, unconditional separators) wired to
      the right button (properties click: selection mode, top entity per
      `SHOW_*`, selected tile preserved, Shift+right boundbox of a single
      tile, `SWITCH_MOUSEBUTTONS` swaps the camera/
      properties buttons, right drag never undraws)
      with all handlers (cut/copy/copy position/paste/
      delete, copy id/name, rotate, teleport goto/copy destination,
      switch door, select monster/spawn/npc/raw/wall/carpet/
      table/doodad/door/ground/house brushes, move to tileset, replace
      building walls, properties, browse field) and canvas mouse
      (`OnWheel`: zoom divisor per `ZOOM_SPEED`/640
      anchored on the cursor with clamp 0.125-25, Ctrl+wheel
      floor, Alt+wheel brush size — the accumulator condition
      is always true, so every event steps by sign,
      Ctrl wins over Alt; menu zoom divisor step 0.1;
      camera button — middle, right with
      `SWITCH_MOUSEBUTTONS`, Alt+left in every mode — pan
      per `SCROLL_SPEED`, a click within 3 px scrolls twice
      the cursor offset as in the original, Ctrl+camera zoom 100%
      anchored; Ctrl+Alt+left selects the RAW brush of the top item
      skipping metaitems; Alt-paint branches only when
      Alt is held during the drag, as in the original — ground
      only-empty without replace_brush capture, wall isolated
      by buffer map); press/move/release semantics from raw
      events (audit 227): press stamps/selects/pastes
      immediately (the second press of a double-click is suppressed), move
      stamps only the entered tile without interpolation,
      properties press selects immediately with the popup always
      on release, modal popup (a press outside closes it
      and is consumed), plain `g` does not toggle ghost;
      status bar
      with four fields (`UpdatePositionStatus`/`UpdateZoomStatus`
      headless in `rme-editor::status_bar`: tile description with priority
      monster spawns > monsters > NPC spawns > NPCs > top item per
      `SHOW_*`, uid/aid only when non-zero, weight of pickupable
      stackablexsubtype with two decimal places, cursor position,
      zoom % with divisor truncation; `Dragging dx,dy,dz`
      and `Selection w:h` in the message field, selection counter
      `One tile selected.`/`N tiles selected.` with an empty selection
      leaving the previous message; the read from (-1,-1)
      after the rejected ternary in the original is not reproduced);
      canvas key and mouse input state (headless
      `CanvasKeyState`/`CanvasDragState` in
      `rme-editor::application`): `OnKeyUp` in the original is
      wired to `EVT_KEY_DOWN`, so `keyCode` (flood-fill arming set by `d`) survives releasing
      `d` and handled keys, and is cleared only by
      an unhandled key via `Skip()` (including plain `g`,
      skipped in the Linux menu dispatch; Ctrl before `d`
      never arms, plain `d` does not fire from the canvas
      of the doodad palette from the menubar); `OnLoseMouse` only
      refreshes, `OnGainMouse` drops dragging/boundbox/
      drawing when the left button is released and
      screendragging when the middle button is released (Alt+left pan /
      right pan after the switch is lost despite being held),
      `dragging_draw`/`replace_dragging` are never cleared;
      canvas refresh/timer/modes/reset (headless
      `CanvasRefreshState`/`AnimationTimerState`/
      `canvas_animation_timer`/position indicator geometry/
      `CanvasReset` in `rme-editor::application`): `QueueRefresh`
      marks the scene dirty only on request and hard-updates
      only strictly after `HARD_REFRESH_RATE` on the refresh watch
      (a soft refresh does not restart it), timer priority
      `OnPaint` indicator 16 ms > preview 250 ms at zoom divisor
      ≤ 2 > perf stats 500 ms without dirty > stop,
      `StartRefresh` with the same interval/flag is a no-op;
      goto shows a pulsing white-black position indicator
      for 5 s on its floor (1 s pulse, size 25..9),
      `EnterDrawingMode` drops drag/boundbox and ends paste,
      `EnterSelectionMode` cancels stroke/borderize/replace
      and `replace_brush` while paste survives; `Reset`
      is dead code in the original, ported only headless;
      canvas view/preview state (headless `CanvasViewState`/
      `CanvasPreviewState` in `rme-editor::application`):
      `SetZoom` clamp 0.125-25 before checking for change,
      `ChangeFloor` accepts every floor (ASSERT with `||`),
      `GetViewBox`/`ScreenToMap`/`GetScreenCenter` with quirks
      (negative screen without zoom, double scaling of the centre,
      SE shift only above ground), preview map/focus —
      tiles outside the focus dimmed to a tint base of 96
      on ground and all item layers (instead of
      the green lit highlight), preview on all
      drawn floors, compare disables only the preview map; virtual canvas
      hooks and preview subclasses headless
      (`DrawingOptionsState` SetDefault/SetIngame,
      `CanvasKind`/`configure_drawing_options`/
      `canvas_on_floor_changed`, `BuildingPreviewCanvasState`
      with fitTiles/showFloor/drag/wheel and
      `LuaMapPreviewCanvasState` with SetPosition/SyncView/
      GetMapX/Y in `rme-editor::application`): fit building
      walls counts all scanned floors with padding 4
      and pendingFit until layout, the panel draws ingame without
      creatures, Lua mapCanvas sync adopts the zoom divisor;
      perf stats overlay (`DrawPerformanceStats` headless
      `PerformanceStatsState`: 500 ms window from drawer construction,
      FPS/CPU/RAM format 1:1, /proc parsers with quirks
      of the first `)` and off-by-one utime/stime, Windows
      arithmetic as pure functions; the GUI draws yellow text
      14 px at (10,20) last, after tooltips, when
      `SHOW_PERFORMANCE_STATS`, building preview clears the flag
      via `SetIngame`); `tilestoborder` lists (square =
      dilation, circle = ring |dist−radius|<1.5 without
      interior, wall click = perimeter + frame, dragging_draw
      = frame/ring) wired to the ground/carpet/
      table/wall/eraser engines, and the doodad preview is the stamped
      layout with refill after stamping and on Ctrl+Space (chunk 228).
- [~] Ground/wall/carpet/table/doodad brush palette (tilesets,
      search), raw item palette (tileset/Others categories,
      search, Simone), special brushes panel (flag/house/zone/waypoint/
      spawn/monster/npc), minimap window (1 px/tile, view frame per
      `MINIMAP_VIEW_BOX`, click moves the canvas, delayed
      refresh per `MINIMAP_UPDATE_DELAY` with timer restart), bitmap-to-map panel (preview/crop/colours/preset),
      action history panel (Open Map row + typed actions
      `ActionIdentifier` with real `artprovider` mini-icons
      — all 46 `ART_*` ids with client gating and 44
      embedded XPM icons decoded to RGBA headless
      in `rme-editor::art_provider`, together with the editor sprite
      id space `sprites.h` from -1000, selection marker
      16/32 and `gl_compat` constants and all 54 PNGs
      from `pngfiles` embedded verbatim and decoded headless
      in `rme-editor::png_files` — the Brush Size and Tools buttons
      draw real brush/tool/door sprites), click undoes/redoes to the row;
      `actions_history_window` closed: Open Map icon, 24 px rows
      icon (+4,+4)/label (+28,+3), undone without dimming, the whole
      row clickable without focus, empty list without an editor, menu only
      shows the pane, closing with the caption button) and the About window
      (text/version/licence; hidden Tetris/Snake under t/s with the original's quirks),
      find/replace panel (type picker,
      replace rules; `replace_items_window` closed: headless
      dialog/list with AddItem/MarkAsComplete/gauge quirks,
      rows with sprites/arrow/total/flag, progress bar)
      and a separate "Search Results" window
      (`result_window`: a global panel created lazily at
      the first search, shown also with zero
      results, single-selection list 200x330 with an always visible
      scrollbar, labels `description (x,y,z)` without a space, Export/Clear
      buttons, click centres the canvas, closing hides it
      preserving the rows) and the browse tile + item properties panel
      (item list, up/down/delete, Select RAW for a single
      selection, Simple/Contents/Advanced,
      Simple controls per item type: door/depot/teleport/fluid
      with fallback to attributes without a database (teleport destination
      as three NumberTextCtrl with position paste only on the X field
      and synchronisation with the Advanced grid, as in the original),
      container slots per volume
      with a "Choose Item to add" picker, only-pickupables on empty
      slots and Add Item insert on full ones — also in the old properties
      dialog,
      duplicate door ids with renumbering); 32x32 sprite icons
      in the brush/item palettes, find picker and browse tile
      (brush look ids resolved by kind), creature look icons
      in the picker and creature sprites on the canvas (direction/addons/
      template colours, look item, fallback 197); common palette
      panels (`palette_common`): Brush Size (shape + 7 sizes),
      Tools (eraser/flags/optional-border/door — door one tile
      with canDraw gate, Alt = open state, wallize of neighbours;
      optional-border footprint + borderize),
      Brush Thickness (checkbox + slider lookup, feeds doodad
      paint; closing audit of `palette_common`: Tools only on
      terrain, Brush Size also on item/house/RAW with their
      USE_LARGE_*_SIZEBAR keys, fallback of an unknown size to
      button 0 in the GUI, even diameters rounded down,
      thickness switch-in reapplies the lookup from modifier 0.0
      and is reachable without materials); palette window
      (`palette_window` closed: 9 choicebook pages
      with full GetName labels — singular "Zone Palette",
      style/icon keys per page, order of effects of
      ReloadSettings/InvalidateContents/OnUpdate, order of
      OnSelectBrush attempts with the house brush always winning
      and primary before terrain, OnClose hide+veto; GUI: Item
      and RAW as separate pages with their own styles, switching
      page selects its brush preserving the house-exit/place-spawn
      toggle, New Palette selects the terrain
      brush), per-palette size memory headless + restore
      in the GUI on page switch (monster/NPC restore
      the spawn size spin, size changes on the page write to
      the spin with clamp 1..MAX_SPAWN_*_RADIUS), tileset/
      search state per palette (terrain shared across kinds,
      doodad separate; remembered tool/selection per tileset page
      with the stale-tool quirk, monster search preserves
      the field text on tileset change); brushlist list styles
      (`PALETTE_*_STYLE`: large/small icons as a `BrushIconBox` grid
      36/20 px with bevel/marker/tooltip,
      listbox as rows, textlistbox — the original's crash
      on LoadContents — falls back to listbox; headless
      `BrushListType`/`BrushPanelListState` in palette_common); small controls
      (`dat_debug_view`/`dcbutton`/`numbertextctrl`/`positionctrl`)
      headless in `rme-editor::controls` with the original's quirks
      (Debug .dat row label = index, max id excluded,
      digit filter with minus, clamp/revert to lastValue, position
      paste from the clipboard, Enable short-circuit, DCButton bevel
      with selection marker; `dcbutton` closed: press-on-mouse-down
      (EVT_LEFT_DOWN) also in the icon grid and container slots, small
      icon mode of Brush Size/Tools per USE_LARGE_* with the original
      rows and spacers, ReplaceItemsButton headless + in the replace
      panel; `numbertextctrl` closed: write-through
      Destination parses the pre-filter `evt.GetString()` as
      `wxString::ToInt` (-5 writes -5, 99999a writes nothing), Enter only
      clamps without writing the row, `GetIntValue` as `ToLong`) + GUI: modal Debug .dat window (centred, Escape, list navigation arrows/Page/Home/End, canvas hotkeys suspended) from the Debug
      menu dispatch, position fields in Go To, the Position toolbar, the temple of the Towns dialog and the teleport Destination of the old properties (map maxima, position paste from the clipboard; `positionctrl` closed: static-box frame with a label in three original places, toolbar without a frame as in the original),
      Brush Size buttons as DCButton; old properties window
      (`old_properties_window`) headless in `rme-editor::old_properties`
      (double-click priority spawn/monster/NPC/spawn-NPC/item per
      `SHOW_*`, container/writeable/splash/fluid/depot/door/
      teleport/plain panels + Others, aid/uid validation only on change
      skipping depot, confirmations of text length and teleport
      target, weight 0 = no change) + GUI dialog from canvas
      double-click (`DOUBLECLICK_PROPERTIES`) and Browse Field,
      choice of old/new window per `USE_OLD_ITEM_PROPERTIES_WINDOW`;
      closing audit of `old_properties_window`: field order
      per panel constructors, Properties popup on the selected
      entity (`OnProperties`, an unselected monster blocks it),
      splash subtype 0 -> Water, depot without towns only
      "No Town" and id truncation to uint8, container resets
      stackable/charged subtype to 1, void teleport tile
      as blocking, duplicate-door without a keep option
      and with refusal above 255 doors;
      `container_properties_window` closed: slot grid
      of both windows, Edit/Add/Remove popup, click (EVT_LEFT_DOWN
      despite the double-click name), choice of child edit window per
      the setting at edit time (not per parent) with return
      to the container after OK, insert-at-slot when adding;
      `properties_window` closed: Simple fields in constructor
      order (depot before door, destination before fluid,
      no subtype field), Advanced rows sorted by key,
      depot without towns only "No Town", splash subtype 0 shows
      Water, Simple write-through updates all duplicate
      rows, duplicate-door gated by `WARN_FOR_DUPLICATE_ID`
      and an existing house, validation of all doorid rows
      (the last one wins), refusal of renumber >255 before writing;
      small common headers (`gui_ids` all 139 ids, `const`,
      `definitions`, `enums`, `common`, `mt_rand`) headless
      in `rme-editor::common` — MT bit-exact against the original
      and wired to brush rolls in the GUI (seed from time);
      `object_pool` as a safe headless model
      in `rme-core::object_pool` (classes 32..1024 with RMEP header,
      owner-thread/remote freelist, fallback, statistics; the GUI binds
      the thread at LoadMap as in the original, but the pool does not feed Item/Tile/Floor
      allocation). `gl_renderer` ported headless in `rme-editor::gl_renderer` (command generation, merge/batch/flush with 64K/96K slicing and offset wrap, blend, ortho, shaders verbatim with dead `uStipple`, fallback font atlas metrics + TTF packing, FBO/blit, instance registry `invalidateTexture`; egui replaces the GL submission itself) — no module is `not started` anymore, closing partials remains.
      Closing audit of `gl_renderer`: stb_truetype font metrics
      from real TTF bytes (cmap/hmtx/glyf, bundled-invalid
      -> fallback without a system one, `rme-cli font-check`), re-init
      preserves the text cursor/colour and glyphs beyond a full atlas,
      ortho before init is lost, flush map-failure, FBO of size
      ≤0 incomplete, blit writes clear+blend-enable.
- [~] Opening/saving OTBM, OTGZ and legacy OTMM; new maps, settings
      (`rme.cfg` in wxFileConfig format, all original keys/defaults,
      recent files; `settings` closed: wxFileConfig semantics
      — case-insensitive names, quoted values,
      `!immutable`, duplicates last-one-wins, env expansion, writing
      in IO order — and a headless model of the Windows branch
      with read-only HKLM), welcome dialog closed (custom
      paint 800x480: logo `rme_icon.xpm` 48x48 + window icon, title
      with an apostrophe, Version 4.0.0 without BETA, flat face/hover
      buttons, recent items with ellipsize-start and hover only
      on the text, checkbox `==1`, Open only OTBM, closing closes
      the root; headless in `rme-editor::welcome_dialog`) and preferences
      (5 tabs, draft + OK/Cancel/Apply) and undo limits/grouping
      done; Border Options menu (automagic, borderize/
      randomize selection+map) and hotkeys from menubar.xml (file parser,
      registry of 148 actions, exact modifiers, existing actions
      wired; `main_menubar` closed: headless enablement
      `Update()` with hotkey and welcome gating, Floor/About menus,
      Generate/Close in File, Borderize/Randomize duplicates
      in Select, `MAP_CLEAN_HOUSE_ITEMS` confirm-no-op, parser
      root/warning quirks) and the View menu with all 23 `SHOW_*` toggles
      (menu/hotkeys/persistence/rendering, including the light
      drawer `SHOW_LIGHTS` with the exact multiplier buffer
      and exact GL multiply blend (`GL_DST_COLOR`) via
      an egui_glow paint callback — `light_drawer` closed
      (chunk 231; alpha fallback on shader error); `SHOW_AS_MINIMAP`/`SHOW_AVOIDABLES`
      in memory only as in the original) and ghost loose items / ghost
      higher floors / highlight items (menu/hotkeys/persistence/
      rendering) and Shift-drag boundbox selection (also Shift+properties button with popup after release, popup also on the middle button with SWITCH_MOUSEBUTTONS) and Shift-drag `dragging_draw` (rectangle/circle/wall perimeter/spawn radius), Ctrl-undraw of all brushes except house-exit/waypoint, canSmear gate, press-drag on an unselected tile and paste-drag, Paste popup as immediate DoPaste (audits 226-227; residuals in PARITY) with current/lower/visible
      modes + compensate, drag-move of the selection
      (drag shadow, MERGE_MOVE, borderize-drag with threshold)
      and Edit Cut/Copy/Paste
      (copybuffer: merge paste, automagic borderize/wallize
      of the neighbourhood in the same undo action, paste preview mode
      with click) and Delete of the selection (destroySelection with
      tableize/carpetize) and the Find menu (find monster with name
      filter, Find on Map/Selection: everything/unique/action/
      container/writeable/duplicated/walls-upon-walls, results
      export, Go To Position + previous position) and the Tools/Map/Select cleanup menus (remove items by id/corpses/unreachable/duplicated, empty spawns, clear invalid houses/modified state, map cleanup, remove/count monsters + spawn-time on the selection; history semantics as in the original) done;
      item/monster-level copying waits for item-level
      selection and File -> Import Map (merge with offset, house/spawn modes
      with swapped Insert/Merge labels as in the original, resize
      prompt, clearing selection/history; Generate Map and Import
      Minimap are empty handlers in the original) and the Map menu (Edit Towns with temple validation and
      a block on deleting a town with houses, Properties with OTBM
      version choice and downgrade confirmation, Statistics
      in the original text shape; Edit Items/Monsters are
      empty handlers in the original) and File -> Export Minimap
      (dialog: folder/name from settings and map name, OTMM/PNG/BMP
      format, image size, all/ground/specific/
      selected area, CheckValues validation) and Export Tilesets
      (XML in pugixml shape: order of names and doodad/items/raw/terrain
      categories, filtering of unknown
      brushes/items, raw-only Others skipped) and Edit ->
      Jump to Brush (J: name search over built-ins,
      materials, creatures and raw brushes, placeholders,
      refresh after 800 ms, OK with immediate search,
      arrow/Page navigation; door/optional-border selectable
      and painting) and Jump to Item (Ctrl+J: five
      picker modes, mode saved in `JUMP_TO_ITEM_MODE`
      only on OK, Tile Types without a list and without selection);
      `common_windows` closed by the 2026-12-21 audit (chunk 218:
      duplicate-door with live-client gate and a single undo action,
      multi-map guard and clearing before the downgrade prompt
      in Properties, Export Minimap enablement quirk, Towns
      ASCII/bytes/removal of the first town, import warnings;
      residuals in PARITY) and File ->
      Reload (F5: remembered client/items/materials sources +
      Lua creature directories from settings; without sources, Preferences on the
      Directories tab) and Exit (save query as
      `DoQuerySave`, also on window close), View -> Toolbars
      (five `MainToolBar` bars as a row in pane order
      Standard/Brushes/Sizes/Position/Indicators, 16 px icons
      from artprovider/pngfiles and short-help tooltips, separators
      in bars, Indicators only hooks/pickupables/moveables —
      the avoidables tool is never added in the original; Standard
      as text, because wx stock art is not in the repo,
      `SHOW_TOOLBAR_*` persisted, Standard enabled by default,
      Indicators without a submenu entry as in the original; the Position bar
      synchronised as `UpdateButtons` — fields only with a map
      (Go always active: `EnableTool(TOOLBAR_POSITION_GO)` does not
      find a tool for a button from `AddControl`), X/Y maxima
      = map size, X/Y/Z Coordinate tooltips, Tab X->Y->Z->Go
      with select-all; Save/Save As only for the host, not a live
      client; `main_toolbar` closed by audit: headless
      panes/GetPane/Show, `HideAll` hiding only non-toolbar
      panes (in the constructor, nothing), Load/SavePerspective
      (only shown bars write `TOOLBAR_*_LAYOUT`, hidden ones
      keep the old one), `UpdateButtons` enablement, brush toggle
      by current_brush identity surviving selection mode,
      click dispatch with editor guard for Brushes/Sizes), New View
      (duplicate-view tab sharing the editor, its own
      canvas/browse, inherited centre/floor),
      Enter Fullscreen (F11), Take Screenshot (F10: name shape
      and the no-slash directory quirk preserved, bmp/png/jpg/jpeg/tga
      formats with fallback to png), Window menu
      (Minimap/Actions History as panes, New Palette as
      additional palette windows with all nine choicebook pages
      and its own page per window, SQLite Inspector reported as
      unported), About -> Goto Website (F3) and File ->
      Import Monsters/NPC (multi-select XML, monsters.xml list
      or a single file, new/replaced report, "Monster
      loader errors" window also for NPC and original error wording;
      NPC never disabled in the original's UpdateMenubar) and the
      tileset editor (`SHOW_TILESET_EDITOR`: Add new
      Tileset/Add new Item buttons on brush/raw palettes, Add
      Tileset/Add Item dialogs, Move to Tileset from the canvas
      context menu and browse tile (OK commits a no-op
      `ACTION_CHANGE_PROPERTIES` batch as `OnSelectMoveTo`),
      `addToTileset` with type flags, `modified`/`needSave`
      and a tileset export query on exit).
- [x] Scrollbar clamp on fractional centre (chunk 238):
      every view operation via thumbs clamps to
      `0..=range-thumb_size` (thumb = canvas/range): scroll
      by wheel/numpad/camera/scrollbars, arrows, SetZoom
      recentre, goto at the edge does not centre the tile, numeric
      hotkey without floor compensation, FitToMap on load
      and re-clamp on canvas resize; building preview without
      clamp.
- [ ] Windows/Linux/macOS builds in CI.

Exit criterion: an existing map can be opened, ground
and walls painted, saved and the result opened in the original RME and on a server.

### 4. Feature parity

- [~] Lua scripting API and dialogs: crate `rme-lua` (mlua, vendored
      Lua 5.4) with an engine sandbox (os/io/package restrictions,
      dofile/loadfile only relative to the script directory, load
      text-only; `lua_engine` closed: `require('io')` does not
      bypass the sandbox, dofile returns the `executeFile` bool and does not
      abort the script on a helper error, file chunks as
      bytes in text-or-binary mode as `load_file`, original error
      wording), script metadata (header comments
      and manifest.lua, with the autorun scan bug; `lua_script` closed:
      non-UTF-8 headers/manifests parsed byte-wise, public
      parseMetadata/processMetadataTag with stale-fields semantics
      on re-parse), discovery + autorun
      headless and the Position/Color/json/noise API (json: its own
      decode parser with nlohmann semantics — parse_error->nil,
      out_of_range also on underflow/subnormals, -0 as
      integer, UTF-16/32 BOM, NUL terminating the input — and an exact
      port of nlohmann's Grisu2 on encode (bit-identical against
      compiled to_chars 3.11.3, also where Grisu2
      differs from ryu; `lua_api_json` closed), out-of-range float keys
      as i64::MIN as cvttsd2si, number decode via the %.14g
      spelling; noise on its own
      port of FastNoiseLite v1.1.1, bit-exact against the compiled
      original, `lua_api_noise` closed: sol2 optional/wrap int
      conversions, exact `std::lerp`, generateGrid
      ends at INT_MAX) and algo/geo (its own port of `std::mt19937` +
      libstdc++ distributions, seeded results bit-exact against g++);
      CLI `lua-check`/`lua-run` and the editor-dependent API
      (item/creature/tile/map/selection/app with an undo transaction,
      `lua_api_map` closed: description as the last OTBM tag,
      tile iterator in hex-tree `MapIterator` order on the live
      map, spawn iterator over the set of centres with nil for a centre
      without a tile, sol2 int conversions in getTile/getOrCreateTile,
      tile:applyBrush also for built-in door brushes,
      Lua entity selection (item/creature/spawn select and
      Selection:add(tile,item) with BORDER_IS_GROUND) in a single
      editor selection instead of private context sets,
      storage, events and overlays; `lua_api_app` closed:
      transaction only on `markTileForUndo` snapshots
      (unmarked mutations survive rollback, name ignored
      in favour of the Lua Script label), modal `app.alert`
      suspending the script thread with wx buttons and a result by
      wx id, `app.yield` to the next frame, clipboard/camera/
      copy/cut/paste and selectRaw/setBrush applied via the GUI,
      brushSize in radius, brushShape spawn=square,
      brushVariation only for doodad, keyboard from modifiers)
      on an explicit
      `LuaEditorContext` shared with the caller and
      `lua_api_brush` (`Brush` handle, `Brushes.get/getNames`,
      `app.brush/getBrush/setBrush`, `BrushShape`; catalogue
      from built-ins/materials/raw/creatures in `g_brushes` order)
      and `http` closed (get/post/postJson + streaming
      with a 4 MB cap, localhost block and the original's timeouts,
      ureq/rustls; audit 191: binary body/stream, sol2
      conversion semantics in arguments/headers/`luaToJson`
      with float truncation via `is<int>`, stream status
      published only at the end of the worker)
      and `Image` closed (constructors/fromFile/fromItemSprite/
      fromSprite, path allowlist with the GUI data directory,
      32x32 sprite on white with 64x32/32x64 crop and magenta on
      `ICON_BACKGROUND`, only PNG/JPEG/TGA by extension as in the
      original's handlers, resize/scale; the GUI installs the sprite
      store + appearances of the loaded client, so
      fromSprite/fromItemSprite resolve look ids as the
      original's `getSprite`/`sprite_space`)
      and the script window (Scripts menu + right Script
      Manager pane closed: created once, close hides the pane,
      refresh loses the selection on stale Run, reload from the menu silent
      and without a list refresh, On/Off list full row width
      with column autosize except Status/Description,
      Reload All/Open Folder/Run + Clear on the right, console
      verbatim with a single timestamp, output callback from
      the first showing — earlier output is lost as
      in the original — and live streaming; scripts run on
      the live map/selection/history/databases, autorun at
      startup and reload) and `Dialog`
      (`lua_dialog`: all widgets/containers/tabs, data/
      bounds/activeTab, modify/clear, callbacks and context
      menu with the original's quirks; egui window, modal
      `show()` suspends the script thread with a coroutine and resumes after
      closing, also via dofile/loadfile, dockable as a
      side panel; mapCanvas draws a real tile
      preview, item choice via the "Select Item" picker;
      `lua_dialog` closed by audit)
      and sol2 usertype tables with unbound member
      functions (`lua_api` closed: `Tile.select(tile)`,
      `Item.count(item, 5)`, static `Item.getName(id)`,
      types without a constructor uncallable)
      and map overlays (`lua_overlay_manager`/`map_overlay`
      closed: registry + show-toggle with dedupe by id/label,
      collect of rect/line/text/sprite commands sorted by
      (order,id), hover in registration order
      with tooltip/highlight, drawing on the canvas
      and a toggle in the View menu — the original registered overlays
      but never drew them or listed toggles,
      so the bundled house/spawn visualisers did not work there)
      and event dispatch (`emit`/`emitCancellable`, without
      call sites and event names in the original) and dynamic
      context menu items (`app.addContextMenu`, in the Scripts
      menu, because the canvas right button is undraw);
      `lua_script_manager` closed: discovery also skips
      dot-hidden entries (wxDir without wxDIR_HIDDEN), reload
      rescans even without initialisation (autorun fails per
      script, disable does not survive reload), execute-by-index
      reports invalid/disabled only via errorOut
      (getLastError stays stale), script directory
      set before the initialize error paths,
      getScriptsDirectory defaults to `<exe>/scripts`);
      `lua_api_algo` closed: sol2 conversions in arguments
      and options (int wrap via int64, `sol::optional`
      options/seed as absent on a wrong type), absurd
      kernel/minRoomSize saturates instead of overflow UB.
- [~] Live collaboration: headless packet protocol (crate `rme-live`:
      `NetworkMessage` framing, all client/server packet types,
      cursor, node/floor/tile encode-decode in the original's shape,
      name/password validation) and headless TCP server/client
      (`live_server`/`live_peer`/`live_client` on std::net + threads:
      login/ready, client-id bits, node requests with per-peer
      visibility, change lists with rebroadcast without the owner, chat/cursor/
      operations, events instead of a log tab) and editor/GUI wiring:
      Live Host/Join/Leave menu with the original's dialogs (the menu is
      commented out in menubar.xml, the handlers exist), log
      tab (`live_tab`: notebook page appended and selected
      on host/join, Time/User/Message grid + user grid
      colour/#/Name, "Live Log - ?" label from the non-virtual
      `getHostName`, disconnect leaves the tab read-only,
      Leave removes it, closing a connected one without veto as in the
      original), `DirtyList` in history
      (NetworkedActionQueue: owner, ACTION_SELECT silent,
      ACTION_UNSELECT reported as in the original, remote broadcast
      without queueing, one DirtyList per batch without merging
      owners, identical before/after reported, remote without
      client tiles; `live_action` closed) drained every frame — the host broadcasts
      dirty nodes, the client sends tiles and asks for view nodes;
      the live session binds to the active tab and blocks tab switching/closing
      (`live_server` closed: node broadcast also sends zero-mask
      halves to visible peers, the client list includes peers before
      ready and refreshes on create/ready/colour/removal,
      static peer id counter, start/connected/
      disconnected log rows exactly once; the original's removeClient(0)/clearVisible
      bugs not reproduced; `live_peer` closed: dispatch per frame,
      silent connected guard, wx UTF-8 conversion of name/password/chat,
      handleError branches and log-only send errors; `live_client`
      closed: sequential dispatch per frame with an unknown
      packet log, wx conversion of kick/chat/operation, percent int32,
      client handleError branches, requested/visible guard without
      per-frame re-requests, queries/edits/chat/cursor
      held until hello); peer cursors sent
      from canvas hover (colour from settings) and drawn as a `DrawLiveCursors`
      quad (cross-half hiding, half alpha above
      the viewed floor; `live_socket` closed: sendFloor only
      tile `size()>0`, an unparseable tile node leaves the recipient's
      tile, house_id 0 as an ordinary tile, an empty child rejects the
      tile).
- [x] Cyclopedia/static data export per the original's `docs/static-data.md`:
      generation of `staticdata`/`staticmapdata` (protobuf proto2, house
      name filter, dynamic framing preview with skip-walk and drawing
      order, decoding preserving unknown fields) and static
      export to a directory (merge with the CIP template: matching by
      name/normalisation/alias/position, id remap, template framing,
      `staticdata-<sha256>.dat` files, `bkps/export-*` snapshots,
      `catalog-content.json`, template candidates from the output directory/
      client assets/neighbour) and mapdata core (protobuf codec,
      floor/chunk planning, minimap and navigation raster,
      resampling, BMP V4 asset encoding + CIP LZMA with its own
      LZMA1 encoder) and satellite rendering (base palette
      from minimap colours, tiny-sprite sampling with edge-black
      transparency, S/E neighbour spill, magenta->ICON_BACKGROUND)
      and mapdata export to a directory (template
      area/NPC/subarea merge, subarea asset restore from bkps/template,
      previous/stale backups, staticmapdata copy from client
      assets, catalogue; CLI `mapdata-export`) done headless;
      and export GUI (File -> Client Assets: Export Static
      House Data with all/specific filter, Export Cyclopedia
      Minimap/Satellite, Restore Client Assets Backup with snapshot
      choice, confirmation and safety snapshot) done;
      audit 240 closed `iomap_otbm`: protobuf presence/unknown at
      every nesting level, proto2 parser semantics
      (wrong-wire -> unknown, duplicate submessage merge, varint
      truncation, groups), strings as bytes without UTF-8 validation.
- [~] Replace items + find item (type picker id/name/type/tile-type/
      properties, search on the map whole/selection with a limit
      and a results list with navigation, replace rules with totals and undo
      per rule) and replace building walls headless (room/house/building/connected
      scan, plan with openings/railing,
      preview/commit with undo, styles; `building_walls` closed
      by audit: classification from item-type stamps with an item database,
      only registered houses, tie-breaks, request defaults,
      no-op commit as an action) with a GUI panel (scope/floors/
      sources, style list with completeness filter, opening/
      railing actions, canvas preview with wall clicking, compare/fit;
      `replace_building_walls_window` closed by audit: a real
      canvas click toggles/adds walls with any tool, pan
      with any button 1:1, wheel always zoom, dialog keys
      OnCharHook with modal gating of hotkeys/popup/tools,
      shown-floor limited to scanned floors, corner+run/opening/railing
      icons, search without trim, restore of the main
      canvas view on close, panel disappears on tab
      change, entry only from a single selection and not in live);
      bitmap-to-map headless (`bitmap_to_map_converter` closed:
      colour detection with tolerance buckets,
      auto-suggest from minimap colours, RGB/hue matching, exact
      case-sensitive brush lookup, an empty brush creates/clears a tile,
      conversion with borderize as a single undo action, preset XML, rotate/flip/
      crop/scale; GUI panel: browse + PNG/BMP/JPG decoding,
      fit preview with pixel readout and drag crop,
      colour list with brush assignment, generate, presets;
      `bitmap_to_map_window` closed by audit: selection disappears on
      filter change and brush assignment as on list repopulation,
      spin clamp on preset load, auto-suggest tie-break by
      brush name, a click without drag exits crop, hover live until
      crop drag start, exact messages),
      automagic/borderize/randomize (selection with undo, map
      in-place without undo after confirmation, gravel flag derived
      on load as Tile::update) done.
- [x] Map conversion templates (`templates`/`templatemap*`): all
      four item id replacement maps (8.0->8.1: 734 STM entries, 8.54->8.54:
      847, classic: 3 STM + 78 MTM, 7.60->7.40: empty as in the original)
      transcribed assignment-by-assignment into `rme-data::templates`
      (verified by a multiset of numbers against C++) and the headless
      `Map::convert` engine in `rme-editor::convert` (MTM: sorting
      ground+border, pop of the largest id, removal of every item
      from the key; STM: ground aid/uid only onto ground replacements,
      insertions at the bottom in reverse order skipped by the item
      pass; progress callback instead of a load bar). In the original no
      GUI path calls this (the only call is commented out).
- [~] Updater, import of older formats (OTMM map done
      in stage 0; updater done: check at startup per
      `USE_UPDATER` with a consent dialog at -1 and Update Notice,
      single-instance forwarding of a map from the command line per
      `ONLY_ONE_INSTANCE`, dead `rme_net` protocol headless (closed: connect_default 127.0.0.1:31312, can_host before the event, silent close/drop) and the `net_connection` service lifecycle (NetworkMessage read/write on a single cursor, singleton start/stop/post with asio quirks; both closed) —
      in the original updater/process_com are Windows only, with us
      all platforms; `updater`/`process_com` closed,
      with periodic GUI wake-ups for delivered events).
      (Welcome dialog done in stage 3.)
- [~] Application skeleton (`application`/`main`/`editor_tabs`/
      `map_tab`/`threads` + trivial headers; `application`
      closed: OnInit/OnEventLoopEnter startup sequence
      with welcome gating, deferral behind the crash-recovery prompt
      and auto-new map, missing-creatures prompt + boxes,
      exit with a Disconnect/Shutdown question and tileset
      re-check, window size/title/status per the original;
      `main` closed:
      `_MSG` always-false, `newd` as `Box::new`, alias
      `FileName = PathBuf`, PCH include list and Windows
      SDK knobs without a Rust equivalent): startup decisions,
      save/close queries, crash-recovery `.saving.txt`
      (Editor Crashed dialog wired to GUI startup) and a headless tab
      model in `rme-editor::application`; the GUI has an editor tabbook (tab bar, per-editor map/history/creature databases shared by New View duplicate-view tabs with a separate canvas/browse view (zoom reset to 100%, previous centre = FitToMap centre; `map_tab` closed), New always a new tab, Open replaces only an unchanged Untitled with a unique reference, closing a duplicate without a query, exit asks once per editor and closes all its views, Tab/Shift+Tab also cycles through the live-log tab, live drag-reorder of map tabs + closing with the middle button, mode gem under the canvas with map scrollbars (arrow line 96 px, track page 480 px, thumb drag, wheel relay to the canvas; headless `rme-editor::map_window` with SetSize/UpdateScrollbars and previous_position quirks, `map_window` closed) + Space as SwitchMode preserving the previous brush and clearing the selection of all editors on entering drawing, tracking of current/previous brush through all brush selection paths (palettes/raw/special/creature/tools/toolbar/jump/palette menu) with brush selection ending selection mode and B/Shift+B as SelectPreviousBrush with toggle and numeric hotkeys 0-9 (Ctrl+digit assigns a brush by name or the view centre in selection, digit uses it, NUMERICAL_HOTKEYS format 1:1, Ctrl+0 remains Zoom Normal) and canvas keys z/x (z: rotation of the selection in selection mode, rotation of the raw brush to rotateTo in drawing, otherwise doodad variation down with wrap; x: always only variation up, the original's asymmetry; Ctrl+Z/X remain Undo/Cut) and the remaining canvas keys (`[`/`+` and `]`/`-` brush size along the 0/1/2/4/6/8/11 ladder without wrap, PageUp/numpad `+` and PageDown floor with rejection outside 0..15, arrows scroll tiles*zoom — 10 with Ctrl, 1 at 100%, otherwise 3, numpad `*`/`/` zoom by 0.3 divisor, Ctrl+click undraw of needBorders brushes, Ctrl+D+click flood fill of the ground brush in a 65x65 window without re-borderize) and DispatchMenuShortcut before the canvas switch (the hardcoded table wins over menubar.xml remaps and also works for disabled items, Alt ignored in its branches, FindMenuItemByHotkey fallback only Ctrl/Alt/F1-F24 to enabled bindings in menu order, plain/Shift-only custom bindings stay with the canvas, named keys DELETE/PGUP/arrows and F13-F24 from a custom menubar.xml) and canvas content scale (zoom divisor as authoritative f64 with exact SetZoom comparison, tile in points 32/(divisor*scale), scroll formulas with the original's mixed units: wheel multiplies the anchor by scale, numpad does not, GetScreenCenter scales twice) and canvas keyboard focus (canvas keys only with canvas focus or forwarding controls: BrushButton/icon grid/scrollbar; palette lists, minimap and other controls leave only frame accelerators with bindings as saved, plain D/G included; headless `KeyFocusOwner` + `frame_accelerator_shortcut`; menu/toolbar/status presses and menu/modal dialog input do not move the focus owner, as in wx, so canvas keys survive a menu and dialog without clicking the canvas; a modal dialog or menu popup over a floating window is also modal input, not a press in the pane underneath, and a press on a floating window's title bar only activates its frame; a text field keeps plain/Shift typing, named keys and Ctrl+A/C/V/X/Y/Z editing chords, and non-typographic Ctrl/Alt accelerators and function keys work from a main-window text field, whereas a field in a modal dialog, menu popup, floating panel or modal-replacing panel (Browse Field / Find-Replace / Bitmap to Map) fires no menubar binding — a separate top-level window without the frame accelerator table; `map_display` closed, module parity 100%); live-log remains last, without tab split). The `Editor::saveMap` save protocol
      ported headless in
      `rme-editor::editor_save` (temporary `~` backups of the map
      and external XML, `.saving.txt` marker without zones,
      restoration after an error, dated permanent backups
      in `backups/` per `ALWAYS_MAKE_BACKUP` with `save_as`
      and date format quirks, `deleteOldBackups` per
      `DELETE_BACKUP_DAYS`) and wired to GUI saving
      (OTBM/OTGZ/OTMM; date suffix in UTC).

## Decisions

1. Scope: **full parity** (Filip's decision, 2026-12-17) — including Lua,
   live collaboration and Cyclopedia export.
2. To be determined: priority client/OTBM versions, Lua API compatibility,
   location of the target GitHub repo.
